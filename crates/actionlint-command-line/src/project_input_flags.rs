use actionlint::RepositoryFileScope;
use std::env;
use std::path::PathBuf;

use actionlint::{
    CONFIGURATION_VARIABLE, CheckEnvironment, CommandLineSettings, ConfigurationChoice,
    GitCommandLine, NativeFileSystem, NetworkAccess, PluginLimits, PluginRuntime, PluginSupport,
    REMOTE_FINDING_VISIBILITY_NAMES, RemoteFileCachePolicy, RemoteFindingVisibility,
    RemoteRepositoryFiles, configuration_choice_with_variable, default_cache_directory,
    github_remote_files_with_policy,
};
use fujo::{Flag, Required, flag, value};

pub const GIT_PROGRAM: &str = "git";

fujo::flags! {
    pub struct ProjectInputFlags => ProjectInputValues {
        config: Flag<PathBuf>,
        no_config: Flag<bool, Required>,
        offline: Flag<bool, Required>,
        online: Flag<bool, Required>,
        cache_directory: Flag<PathBuf>,
        plugin: Flag<Vec<PathBuf>, Required>,
        remote_findings: Flag<String>,
    }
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

pub fn command_line_settings(values: &ProjectInputValues<'_>) -> CommandLineSettings {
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
    CommandLineSettings {
        configuration,
        network_access,
        cache_directory: values.cache_directory.cloned(),
        plugin_components: values.plugin.clone(),
        remote_findings: values
            .remote_findings
            .and_then(|name| RemoteFindingVisibility::parse(name)),
    }
}

fn native_remote_files(
    policy: RemoteFileCachePolicy,
    cache_directory: &std::path::Path,
) -> Box<dyn RemoteRepositoryFiles> {
    Box::new(github_remote_files_with_policy(
        policy,
        cache_directory,
        |name| env::var(name).ok(),
    ))
}

pub struct NativeCheckHost {
    file_system: NativeFileSystem,
    git: GitCommandLine,
    plugin_runtime: PluginRuntime,
}

impl NativeCheckHost {
    pub fn new() -> Self {
        Self {
            file_system: NativeFileSystem,
            git: GitCommandLine::new(GIT_PROGRAM),
            plugin_runtime: PluginRuntime::in_user_cache_directory(PluginLimits::default()),
        }
    }

    pub fn environment(&self) -> CheckEnvironment<'_> {
        CheckEnvironment {
            file_system: &self.file_system,
            git: &self.git,
            platform_cache_directory: default_cache_directory(),
            remote_files: &native_remote_files,
            plugins: PluginSupport::RunComponents(self.plugin_runtime.clone()),
            repository_file_scope: RepositoryFileScope::WholeRepository,
        }
    }
}
