use actionlint_project_model::RepositoryFileScope;
use std::env;
use std::path::PathBuf;

use actionlint::{
    CheckEnvironment, CheckSettings, ConfigurationChoice, DownloadedDocumentCache,
    EnforcedLifecyclePolicyError, PolicyNetworkAccess, acquire_enforced_lifecycle_policies,
};
use actionlint_native_host_implementations::git_command_line::GitCommandLine;
use actionlint_native_host_implementations::github_remote_files_with_disk_cache::github_remote_files_with_policy;
use actionlint_native_host_implementations::native_file_system::NativeFileSystem;
use actionlint_native_host_implementations::user_cache_directory::user_cache_directory_of;
use actionlint_plugin_host::{PluginLimits, WasmtimeRuleProviderLoader};
use actionlint_project_model::host_ports::{
    HttpClient, NetworkAccess, RemoteFileCachePolicy, RemoteRepositoryFiles,
};
use actionlint_rule_analysis::finding_completion::{
    REMOTE_FINDING_VISIBILITY_NAMES, RemoteFindingVisibility,
};
use fujo::{Flag, Output, Required, flag, value};

use crate::downloaded_policy_document_disk_cache::DownloadedPolicyDocumentDiskCache;

pub const GIT_PROGRAM: &str = "git";

pub const HTTP_USER_AGENT: &str = concat!("actionlint/", env!("CARGO_PKG_VERSION"));

pub const CACHE_APPLICATION_DIRECTORY: &str = "actionlint";

fujo::flags! {
    pub struct ProjectInputFlags => ProjectInputValues {
        config: Flag<PathBuf>,
        no_config: Flag<bool, Required>,
        offline: Flag<bool, Required>,
        online: Flag<bool, Required>,
        cache_directory: Flag<PathBuf>,
        plugin: Flag<Vec<PathBuf>, Required>,
        remote_findings: Flag<String>,
        enforce_policy: Flag<Vec<PathBuf>, Required>,
    }
}

pub fn enforce_policy_flag() -> Flag<Vec<PathBuf>, Required> {
    flag::array("enforce-policy", value::path())
        .value_hint("path")
        .describe("Lifecycle policy file or HTTPS address to enforce on every input, with its extends chain. Repeat the flag for each policy")
}

pub fn project_input_flags() -> ProjectInputFlags {
    let config = flag::path("config").value_hint("path").describe(
        "Configuration file to apply to every input instead of .github/actionlint.{yaml,yml,json,jsonc,toml} in each project root",
    );
    let no_config = flag::boolean("no-config")
        .describe("Apply no configuration file")
        .conflicts_with(&config);
    let offline = flag::boolean("offline").describe(
        "Resolve remote actions and reusable workflows only from the cache, without network access. The flag overrides network.offline",
    );
    let online = flag::boolean("online")
        .describe("Allow network access for remote actions and reusable workflows. The flag overrides network.offline")
        .conflicts_with(&offline);
    let cache_directory = flag::path("cache-directory")
        .value_hint("path")
        .describe("Directory for cached remote action manifests and reusable workflows. The flag overrides network.cache-directory")
        .default_description("the actionlint directory in the platform cache directory");
    let plugin = flag::array("plugin", value::path()).value_hint("path").describe(
        "WebAssembly component file of a plugin to run in addition to the configured plugins. Repeat the flag for each plugin",
    );
    let remote_findings = flag::enumeration("remote-findings", REMOTE_FINDING_VISIBILITY_NAMES)
        .describe("Report findings in remote actions and reusable workflows: failing reports only the codes that fail the GitHub run, all reports every finding. The flag overrides lint.remote-findings");
    ProjectInputFlags {
        config,
        no_config,
        offline,
        online,
        cache_directory,
        plugin,
        remote_findings,
        enforce_policy: enforce_policy_flag(),
    }
}

const CONFIGURATION_VARIABLE: &str = "ACTIONLINT_CONFIG";

/// A flag wins over `ACTIONLINT_CONFIG`.
///
/// - [`config.md`, lines 19 and 20][configuration-variable]
///
/// [configuration-variable]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L19-L20
fn configuration_choice_with_variable(
    flag_choice: ConfigurationChoice,
    configuration_variable: Option<&str>,
) -> ConfigurationChoice {
    match (flag_choice, configuration_variable) {
        (ConfigurationChoice::DiscoverInProjectRoot, Some(path)) if !path.is_empty() => {
            ConfigurationChoice::UseFile(PathBuf::from(path))
        }
        (choice, _) => choice,
    }
}

pub fn configuration_choice_from_environment(
    flag_choice: ConfigurationChoice,
) -> ConfigurationChoice {
    configuration_choice_with_variable(
        flag_choice,
        env::var(CONFIGURATION_VARIABLE).ok().as_deref(),
    )
}

pub fn command_line_settings(values: &ProjectInputValues<'_>) -> CheckSettings {
    let flag_choice = match (values.config, *values.no_config) {
        (_, true) => ConfigurationChoice::NoConfiguration,
        (Some(path), false) => ConfigurationChoice::UseFile(path.clone()),
        (None, false) => ConfigurationChoice::DiscoverInProjectRoot,
    };
    let configuration = configuration_choice_from_environment(flag_choice);
    let network_access = match (*values.offline, *values.online) {
        (true, _) => Some(NetworkAccess::Offline),
        (false, true) => Some(NetworkAccess::Online),
        (false, false) => None,
    };
    CheckSettings {
        configuration,
        network_access,
        cache_directory: values.cache_directory.cloned(),
        plugin_components: values.plugin.clone(),
        remote_findings: values
            .remote_findings
            .and_then(|name| RemoteFindingVisibility::parse(name)),
        enforced_lifecycle_policy_files: values.enforce_policy.clone(),
        ..CheckSettings::default()
    }
}

/// Acquires the HTTPS addresses among the `--enforce-policy` addresses and their `extends`
/// chains before the check: online by download into the cache directory, and with `--offline`
/// from that cache. Each download the cache could not keep is a warning, which the Go
/// implementation writes as `warning: <message>`, or as a `warning` record with `--json`.
///
/// - [`network.go`, lines 24 to 32][report-warning]
///
/// [report-warning]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/cli/network.go#L24-L32
pub fn with_downloaded_enforced_policies(
    settings: CheckSettings,
    http_client: &dyn HttpClient,
    output: &Output,
) -> Result<CheckSettings, EnforcedLifecyclePolicyError> {
    let network_access = match settings.network_access {
        Some(NetworkAccess::Offline) => PolicyNetworkAccess::Offline,
        Some(NetworkAccess::Online) | None => PolicyNetworkAccess::Online(http_client),
    };
    let cache = settings
        .cache_directory
        .clone()
        .or_else(|| user_cache_directory_of(CACHE_APPLICATION_DIRECTORY))
        .map(|directory| DownloadedPolicyDocumentDiskCache::in_cache_directory(&directory));
    let acquired = acquire_enforced_lifecycle_policies(
        &NativeFileSystem,
        network_access,
        cache
            .as_ref()
            .map(|cache| -> &dyn DownloadedDocumentCache { cache }),
        &settings.enforced_lifecycle_policy_files,
    )?;
    for warning in &acquired.cache_warnings {
        if output.options().json {
            output.warn(serde_json::json!({ "warning": warning }));
        } else {
            output.warn(format!("warning: {warning}"));
        }
    }
    Ok(CheckSettings {
        downloaded_enforced_lifecycle_policies: acquired.documents,
        ..settings
    })
}

fn native_remote_files(
    policy: RemoteFileCachePolicy,
    cache_directory: &std::path::Path,
) -> Box<dyn RemoteRepositoryFiles> {
    Box::new(github_remote_files_with_policy(
        HTTP_USER_AGENT,
        policy,
        cache_directory,
        |name| env::var(name).ok(),
    ))
}

pub struct NativeCheckHost {
    file_system: NativeFileSystem,
    git: GitCommandLine,
    external_rule_provider_loader: WasmtimeRuleProviderLoader,
}

impl NativeCheckHost {
    pub fn new() -> Self {
        Self {
            file_system: NativeFileSystem,
            git: GitCommandLine::new(GIT_PROGRAM),
            external_rule_provider_loader: WasmtimeRuleProviderLoader::in_user_cache_directory(
                PluginLimits::default(),
                user_cache_directory_of(CACHE_APPLICATION_DIRECTORY),
            ),
        }
    }

    pub fn environment(&self) -> CheckEnvironment<'_> {
        CheckEnvironment {
            file_system: &self.file_system,
            git: &self.git,
            platform_cache_directory: user_cache_directory_of(CACHE_APPLICATION_DIRECTORY),
            remote_files: &native_remote_files,
            external_rule_provider_loader: &self.external_rule_provider_loader,
            repository_file_scope: RepositoryFileScope::WholeRepository,
        }
    }
}

#[cfg(test)]
mod tests {
    use actionlint_project_model::host_ports::{
        HttpFailure, HttpGetRequest, HttpResponse, HttpResponseBody,
    };

    use super::*;

    struct Flags {
        config: Option<PathBuf>,
        no_config: bool,
        offline: bool,
        online: bool,
        cache_directory: Option<PathBuf>,
        plugin: Vec<PathBuf>,
        remote_findings: Option<String>,
        enforce_policy: Vec<PathBuf>,
    }

    impl Flags {
        fn none() -> Self {
            Self {
                config: None,
                no_config: false,
                offline: false,
                online: false,
                cache_directory: None,
                plugin: Vec::new(),
                remote_findings: None,
                enforce_policy: Vec::new(),
            }
        }

        fn settings(&self) -> CheckSettings {
            command_line_settings(&ProjectInputValues {
                config: self.config.as_ref(),
                no_config: &self.no_config,
                offline: &self.offline,
                online: &self.online,
                cache_directory: self.cache_directory.as_ref(),
                plugin: &self.plugin,
                remote_findings: self.remote_findings.as_ref(),
                enforce_policy: &self.enforce_policy,
            })
        }
    }

    #[test]
    fn each_project_input_flag_sets_its_command_line_setting() {
        similar_asserts::assert_eq!(
            actual: Flags::none().settings(),
            expected: CheckSettings {
                configuration: configuration_choice_from_environment(
                    ConfigurationChoice::DiscoverInProjectRoot
                ),
                network_access: None,
                cache_directory: None,
                plugin_components: Vec::new(),
                remote_findings: None,
                ..CheckSettings::default()
            },
        );
        similar_asserts::assert_eq!(
            actual: Flags {
                config: Some(PathBuf::from("strict.yaml")),
                offline: true,
                cache_directory: Some(PathBuf::from("cache")),
                plugin: vec![PathBuf::from("first.wasm"), PathBuf::from("second.wasm")],
                remote_findings: Some("all".to_owned()),
                enforce_policy: vec![PathBuf::from("required.yml"), PathBuf::from("org.yml")],
                ..Flags::none()
            }
            .settings(),
            expected: CheckSettings {
                configuration: ConfigurationChoice::UseFile(PathBuf::from("strict.yaml")),
                network_access: Some(NetworkAccess::Offline),
                cache_directory: Some(PathBuf::from("cache")),
                plugin_components: vec![
                    PathBuf::from("first.wasm"),
                    PathBuf::from("second.wasm")
                ],
                remote_findings: Some(RemoteFindingVisibility::EveryFinding),
                enforced_lifecycle_policy_files: vec![
                    PathBuf::from("required.yml"),
                    PathBuf::from("org.yml")
                ],
                ..CheckSettings::default()
            },
        );
        let failing_and_online = Flags {
            no_config: true,
            online: true,
            remote_findings: Some("failing".to_owned()),
            ..Flags::none()
        }
        .settings();
        similar_asserts::assert_eq!(
            actual: (
                failing_and_online.configuration,
                failing_and_online.network_access,
                failing_and_online.remote_findings,
            ),
            expected: (
                ConfigurationChoice::NoConfiguration,
                Some(NetworkAccess::Online),
                Some(RemoteFindingVisibility::OnlyFindingsThatFailTheRun),
            ),
        );
    }

    /// `ACTIONLINT_CONFIG` acts like `--config` only without a flag.
    ///
    /// - [`config.md`, lines 19 and 20][configuration-variable]
    ///
    /// [configuration-variable]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L19-L20
    #[test]
    fn the_configuration_variable_replaces_discovery_only() {
        similar_asserts::assert_eq!(actual: CONFIGURATION_VARIABLE, expected: "ACTIONLINT_CONFIG");
        similar_asserts::assert_eq!(
            actual: configuration_choice_with_variable(
                ConfigurationChoice::DiscoverInProjectRoot,
                Some("ci/actionlint.toml")
            ),
            expected: ConfigurationChoice::UseFile(PathBuf::from("ci/actionlint.toml"))
        );
        similar_asserts::assert_eq!(
            actual: configuration_choice_with_variable(ConfigurationChoice::DiscoverInProjectRoot, Some("")),
            expected: ConfigurationChoice::DiscoverInProjectRoot
        );
        similar_asserts::assert_eq!(
            actual: configuration_choice_with_variable(ConfigurationChoice::DiscoverInProjectRoot, None),
            expected: ConfigurationChoice::DiscoverInProjectRoot
        );
        similar_asserts::assert_eq!(
            actual: configuration_choice_with_variable(
                ConfigurationChoice::UseFile(PathBuf::from("flag.toml")),
                Some("ci/actionlint.toml")
            ),
            expected: ConfigurationChoice::UseFile(PathBuf::from("flag.toml"))
        );
        similar_asserts::assert_eq!(
            actual: configuration_choice_with_variable(
                ConfigurationChoice::NoConfiguration,
                Some("ci/actionlint.toml")
            ),
            expected: ConfigurationChoice::NoConfiguration
        );
    }

    struct PolicyServer;

    impl HttpClient for PolicyServer {
        fn get(&self, _request: &HttpGetRequest) -> Result<HttpResponse, HttpFailure> {
            Ok(HttpResponse {
                status: 200,
                media_type: None,
                body: HttpResponseBody::Received(
                    indoc::indoc! {r#"
                        lint:
                          lifecycle:
                            policies:
                              - id: remote
                                description: remote
                                match: { subjects: [runners], events: [support-ends] }
                                notifications: [{ starts: { before: 90d }, severity: warning }]
                    "#}
                    .as_bytes()
                    .to_vec(),
                ),
            })
        }
    }

    #[test]
    fn a_download_the_cache_cannot_keep_is_a_warning_in_text_and_in_json() {
        let blocked =
            std::env::temp_dir().join(format!("actionlint-policy-cache-{}", std::process::id()));
        std::fs::write(&blocked, "").unwrap();
        let reason = std::fs::create_dir_all(blocked.join("configs"))
            .unwrap_err()
            .to_string();
        let settings = CheckSettings {
            network_access: Some(NetworkAccess::Online),
            cache_directory: Some(blocked.clone()),
            enforced_lifecycle_policy_files: vec![PathBuf::from("https://example.com/policy.yml")],
            ..CheckSettings::default()
        };
        let warnings_with = |json: bool| {
            let mut options = fujo::OutputOptions::default();
            options.json = json;
            let output = Output::capture(options);
            with_downloaded_enforced_policies(settings.clone(), &PolicyServer, &output).unwrap();
            output.captured().stderr
        };
        let warnings = (warnings_with(false), warnings_with(true));
        std::fs::remove_file(&blocked).unwrap();
        let message =
            format!("Could not cache configuration https://example.com/policy.yml: {reason}");
        similar_asserts::assert_eq!(
            actual: warnings,
            expected: (
                format!("warning: {message}\n"),
                format!("{}\n", serde_json::json!({ "warning": message })),
            ),
        );
    }
}
