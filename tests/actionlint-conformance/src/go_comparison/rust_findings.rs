use std::path::Path;
use std::path::PathBuf;

use actionlint::CheckEnvironment;
use actionlint::CheckError;
use actionlint::CheckSettings;
use actionlint::CheckedProject;
use actionlint::ConfigurationChoice;
use actionlint::RunnerHostInputs;
use actionlint::RunnerProviderChoice;
use actionlint::RunnerTarget;
use actionlint::check_paths_with_configuration;
use actionlint::configuration::ConfigurationFormat;
use actionlint::configuration::parse_enforced_lifecycle_policy_layer;
use actionlint::report_rendering::JsonReport;
use actionlint::report_rendering::ProjectAnalysis;
use actionlint::report_rendering::json_report;
use actionlint_analysis::external_rule_providers::LoaderThatReportsEachPluginAsUnavailable;
use actionlint_diagnostics::Diagnostic;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_plugin_host::CompiledComponentStorage;
use actionlint_plugin_host::PluginLimits;
use actionlint_plugin_host::WasmtimeRuleProviderLoader;
use actionlint_project_loading::host_ports::CommittedFileLocation;
use actionlint_project_loading::host_ports::NetworkAccess;
use actionlint_project_loading::host_ports::RemoteFileCachePolicy;
use actionlint_project_loading::host_ports::RemoteFileContent;
use actionlint_project_loading::host_ports::RemoteRepositoryFiles;
use actionlint_project_loading::host_ports::RemoteRetrievalFailure;
use actionlint_project_loading::host_ports::RevisionResolution;
use actionlint_project_loading::hosts_without_effects::InMemoryFileSystem;
use actionlint_project_loading::hosts_without_effects::NoGitRepository;
use actionlint_project_model::RemoteRevision;
use actionlint_project_model::RepositoryFileScope;
use actionlint_project_model::runner_inventory_and_support_lifecycle::CalendarDate;
use actionlint_project_model::runner_inventory_and_support_lifecycle::WorkflowService;
use actionlint_project_model::runner_inventory_and_support_lifecycle::WorkflowServiceProblem;

use super::finding_differences::FindingPosition;
use super::recorded_go_findings::ComparisonInputIdentifier;
use super::recorded_go_findings::InputTexts;
use super::recorded_go_findings::RecordedGoFindingsError;
use super::recorded_go_findings::RecordedGoInput;

/// The recording names a finding in the configuration file of an input by this name, and the
/// Rust check reads the configuration from a file of this name. `INPUT_CONFIGURATION_FILE_NAME`
/// in `scripts/compare.mjs` holds the same name.
pub const INPUT_CONFIGURATION_FILE_NAME: &str = "actionlint.yaml";
const GIT_ENTRY_NAME: &str = ".git";
const PROJECT_FIXTURES_DIRECTORY: &str = "/testdata/projects/";
const BOUNDED_INPUT_PREFIX: &str = "bounded/";
const PROJECT_WORKFLOW_DIRECTORY: &str = "/.github/workflows/";
const ACTION_MANIFEST_FILE_NAMES: [&str; 2] = ["action.yml", "action.yaml"];
const SINGLE_FILE_FIXTURE_DIRECTORIES: [&str; 3] =
    ["/testdata/ok", "/testdata/examples", "/testdata/err"];
const GITHUB_DIRECTORY_NAME: &str = ".github";
pub const RUST_CONFIGURATION_WITHOUT_SETTINGS: &str = "{}\n";
const CACHE_DIRECTORY: &str = "cache";
const FIXTURE_FILE_ARGUMENT_PREFIX: &str = "fixture:";
const FIXTURE_FILES_DIRECTORY: &str = "tests/fixtures";
const ENFORCED_POLICY_DIRECTORY: &str = "enforced-policies";

/// The Go recording runs with `--no-tools`, which turns its ShellCheck rule off.
pub const SHELLCHECK_RULE_OF_RSHELLCHECK: &str = "rshellcheck";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginComponentFile {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
}

#[derive(Clone)]
pub struct ComparisonPlugins {
    pub loader: WasmtimeRuleProviderLoader,
    pub components: Vec<PluginComponentFile>,
}

impl ComparisonPlugins {
    pub fn rshellcheck(component: PluginComponentFile) -> Self {
        Self {
            loader: WasmtimeRuleProviderLoader::new(
                PluginLimits::default(),
                CompiledComponentStorage::ProcessMemory,
            ),
            components: vec![component],
        }
    }
}

#[derive(Clone, Default)]
pub struct RustCheckInputs {
    pub runner_host_inputs: RunnerHostInputs,
    pub enforced_lifecycle_policies: Vec<EnforcedPolicyFixture>,
    pub plugins: Option<ComparisonPlugins>,
}

/// The check inputs that the Go arguments of one recorded input name. An enforced policy is a
/// fixture file, which the Rust check reads below `enforced-policies`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedGoCheckFlags {
    pub runner_host_inputs: RunnerHostInputs,
    pub enforced_lifecycle_policies: Vec<EnforcedPolicyFixture>,
}

/// An enforced policy fixture: the path below `tests/fixtures` that `--enforce-policy` names, and
/// every fixture file of its local `extends` chain, the named file first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnforcedPolicyFixture {
    pub path: String,
    pub chain: Vec<GoTestProjectFile>,
}

fn lexically_normalized(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            std::path::Component::CurDir => {}
            std::path::Component::Normal(_)
            | std::path::Component::RootDir
            | std::path::Component::Prefix(_) => normalized.push(component),
        }
    }
    normalized
}

fn fixture_policy_chain(
    repository_root: &Path,
    input: &ComparisonInputIdentifier,
    fixture: &str,
    chain: &mut Vec<GoTestProjectFile>,
) -> Result<(), FixtureGoArgumentError> {
    if chain.iter().any(|file| file.path == fixture) {
        return Ok(());
    }
    let text = fixture_argument_value(
        repository_root,
        input,
        &format!("{FIXTURE_FILE_ARGUMENT_PREFIX}{fixture}"),
    )?;
    chain.push(GoTestProjectFile {
        path: fixture.to_owned(),
        text: text.clone(),
    });
    let Some(format) = ConfigurationFormat::of_file_name(fixture) else {
        return Ok(());
    };
    let Ok(source) = SourceText::new(SourceId::new(0), fixture, text) else {
        return Ok(());
    };
    let directory = Path::new(fixture).parent().unwrap_or_else(|| Path::new(""));
    for base in parse_enforced_lifecycle_policy_layer(&source, format)
        .layer
        .extends
    {
        if base.value.contains(':') {
            continue;
        }
        let base = lexically_normalized(&directory.join(&base.value));
        fixture_policy_chain(repository_root, input, &base.to_string_lossy(), chain)?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixtureGoArgumentError {
    UnknownArgument {
        input: ComparisonInputIdentifier,
        argument: String,
    },
    MissingValue {
        input: ComparisonInputIdentifier,
        flag: String,
    },
    InvalidDate {
        input: ComparisonInputIdentifier,
        text: String,
    },
    UnreadableFixtureFile {
        input: ComparisonInputIdentifier,
        path: PathBuf,
        error_kind: std::io::ErrorKind,
    },
    InvalidService {
        input: ComparisonInputIdentifier,
        problem: WorkflowServiceProblem,
    },
    EnforcedPolicyOutsideFixtures {
        input: ComparisonInputIdentifier,
        value: String,
    },
}

fn fixture_argument_value(
    repository_root: &Path,
    input: &ComparisonInputIdentifier,
    value: &str,
) -> Result<String, FixtureGoArgumentError> {
    let Some(fixture) = value.strip_prefix(FIXTURE_FILE_ARGUMENT_PREFIX) else {
        return Ok(value.to_owned());
    };
    let path = repository_root.join(FIXTURE_FILES_DIRECTORY).join(fixture);
    std::fs::read_to_string(&path).map_err(|error| FixtureGoArgumentError::UnreadableFixtureFile {
        input: input.clone(),
        path,
        error_kind: error.kind(),
    })
}

/// The check inputs of one recorded input: the assessment date of the recording, and the runner
/// and `--enforce-policy` flags that the input passes to Go. A `fixture:` value names a file below
/// `tests/fixtures`.
pub fn recorded_go_check_flags(
    repository_root: &Path,
    input: &ComparisonInputIdentifier,
    assessment_date: &str,
    fixture_go_arguments: &[String],
) -> Result<RecordedGoCheckFlags, FixtureGoArgumentError> {
    let date = |text: &str| {
        CalendarDate::parse(text).ok_or_else(|| FixtureGoArgumentError::InvalidDate {
            input: input.clone(),
            text: text.to_owned(),
        })
    };
    let mut inputs = RunnerHostInputs {
        assessment_date: Some(date(assessment_date)?),
        ..RunnerHostInputs::default()
    };
    let mut enforced_lifecycle_policies = Vec::new();
    let mut service_kind: Option<String> = None;
    let mut service_version: Option<String> = None;
    let mut arguments = fixture_go_arguments.iter();
    while let Some(flag) = arguments.next() {
        let value = arguments
            .next()
            .ok_or_else(|| FixtureGoArgumentError::MissingValue {
                input: input.clone(),
                flag: flag.clone(),
            })?;
        if flag == "--enforce-policy" {
            let Some(fixture) = value.strip_prefix(FIXTURE_FILE_ARGUMENT_PREFIX) else {
                return Err(FixtureGoArgumentError::EnforcedPolicyOutsideFixtures {
                    input: input.clone(),
                    value: value.clone(),
                });
            };
            let mut chain = Vec::new();
            fixture_policy_chain(repository_root, input, fixture, &mut chain)?;
            enforced_lifecycle_policies.push(EnforcedPolicyFixture {
                path: fixture.to_owned(),
                chain,
            });
            continue;
        }
        let value = fixture_argument_value(repository_root, input, value)?;
        match flag.as_str() {
            "--as-of" | "--runner-as-of" => inputs.assessment_date = Some(date(&value)?),
            "--runner-provider" if value == "snapshot" => {
                inputs.provider = RunnerProviderChoice::RunnerInventorySnapshot;
            }
            "--runner-provider" if value == "github" => {
                inputs.provider = RunnerProviderChoice::GitHubRunnerLabels;
            }
            "--runner-scope" => inputs.scope = Some(value),
            "--runner-snapshot" => inputs.snapshot_text = Some(value),
            "--runner-target" if value == "github" => inputs.target = RunnerTarget::GitHub,
            "--runner-target" => inputs.target = RunnerTarget::Other(value),
            "--runner-service" => service_kind = Some(value),
            "--runner-service-version" => service_version = Some(value),
            _ => {
                return Err(FixtureGoArgumentError::UnknownArgument {
                    input: input.clone(),
                    argument: format!("{flag} {value}"),
                });
            }
        }
    }
    if service_kind.is_some() || service_version.is_some() {
        inputs.service = Some(
            WorkflowService::parse(
                service_kind.as_deref().unwrap_or_default(),
                service_version.as_deref().unwrap_or_default(),
            )
            .map_err(|problem| FixtureGoArgumentError::InvalidService {
                input: input.clone(),
                problem,
            })?,
        );
    }
    Ok(RecordedGoCheckFlags {
        runner_host_inputs: inputs,
        enforced_lifecycle_policies,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RustFindingsError {
    Check {
        input: ComparisonInputIdentifier,
        error: CheckError,
    },
    RuleDefects {
        input: ComparisonInputIdentifier,
        defects: usize,
    },
    DiagnosticWithoutPosition {
        input: ComparisonInputIdentifier,
        rule: String,
    },
}

struct OfflineWithEmptyCache;

impl RemoteRepositoryFiles for OfflineWithEmptyCache {
    fn resolve_revision(
        &self,
        _revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure> {
        Err(RemoteRetrievalFailure::NotCachedWhileOffline)
    }

    fn fetch_file(
        &self,
        _location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        Err(RemoteRetrievalFailure::NotCachedWhileOffline)
    }
}

fn offline_with_empty_cache(
    _policy: RemoteFileCachePolicy,
    _cache_directory: &Path,
) -> Box<dyn RemoteRepositoryFiles> {
    Box::new(OfflineWithEmptyCache)
}

pub fn rust_configuration_text(input_configuration: Option<&str>) -> String {
    input_configuration
        .unwrap_or(RUST_CONFIGURATION_WITHOUT_SETTINGS)
        .to_owned()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustFinding {
    pub position: FindingPosition,
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoTestProjectFile {
    pub path: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoTestProject {
    RepositoryDirectory {
        directory: String,
        files: Vec<GoTestProjectFile>,
    },
    InputAlone,
}

/// The Go fixture tests load `testdata/{ok,examples,err}` and `testdata/projects/<name>` as
/// project directories. A bounded fixture under `.github/workflows` of a directory and a bounded
/// action manifest are projects of that directory: the recording writes a `.git` file into that
/// directory, and Go takes the nearest directory with a `.git` entry above a file as its project
/// root.
///
/// - project root: [`project.go`, line 44][project-root]
/// - `testdata/ok`: [`fixtures_test.go`, line 105][ok]
/// - `testdata/examples` and `testdata/err`: [`fixtures_test.go`, line 210][examples-and-err]
/// - `testdata/projects/<name>`: [`fixtures_test.go`, line 320][projects]
///
/// [project-root]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/input/workspace/project.go#L44
/// [ok]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/integration/workflow/fixtures_test.go#L105
/// [examples-and-err]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/integration/workflow/fixtures_test.go#L210
/// [projects]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/integration/workflow/fixtures_test.go#L320
fn go_test_project_directory(
    input: &ComparisonInputIdentifier,
) -> Option<(String, Option<&'static str>)> {
    let id = input.as_str();
    if id.starts_with(BOUNDED_INPUT_PREFIX)
        && let Some((project, _)) = id.split_once(PROJECT_WORKFLOW_DIRECTORY)
    {
        return Some((project.to_owned(), None));
    }
    if let Some(fixture) = id.strip_prefix(BOUNDED_INPUT_PREFIX)
        && let Some((directory, file)) = fixture.rsplit_once('/')
        && ACTION_MANIFEST_FILE_NAMES.contains(&file)
    {
        return Some((format!("{BOUNDED_INPUT_PREFIX}{directory}"), None));
    }
    if let Some((before, after)) = id.split_once(PROJECT_FIXTURES_DIRECTORY) {
        let (name, _) = after.split_once('/')?;
        return Some((format!("{before}{PROJECT_FIXTURES_DIRECTORY}{name}"), None));
    }
    let (directory, _) = id.rsplit_once('/')?;
    SINGLE_FILE_FIXTURE_DIRECTORIES
        .iter()
        .any(|fixtures| directory.ends_with(fixtures))
        .then(|| (directory.to_owned(), Some(GITHUB_DIRECTORY_NAME)))
}

pub fn go_test_project(
    repository_root: &Path,
    input: &RecordedGoInput,
) -> Result<GoTestProject, RecordedGoFindingsError> {
    let Some((directory, subdirectory)) = go_test_project_directory(&input.id) else {
        return Ok(GoTestProject::InputAlone);
    };
    let id_in_checkout = input
        .id
        .as_str()
        .strip_prefix(BOUNDED_INPUT_PREFIX)
        .unwrap_or(input.id.as_str());
    let Some(checkout) = input.source.strip_suffix(id_in_checkout) else {
        return Ok(GoTestProject::InputAlone);
    };
    let project_directory = repository_root.join(checkout).join(
        directory
            .strip_prefix(BOUNDED_INPUT_PREFIX)
            .unwrap_or(&directory),
    );
    let mut files = Vec::new();
    let mut pending = vec![match subdirectory {
        Some(subdirectory) => project_directory.join(subdirectory),
        None => project_directory.clone(),
    }];
    while let Some(next) = pending.pop() {
        let entries = std::fs::read_dir(&next).and_then(|entries| {
            entries
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<Result<Vec<PathBuf>, _>>()
        });
        let entries = match entries {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(RecordedGoFindingsError::UnreadableFile {
                    path: next,
                    error_kind: error.kind(),
                });
            }
        };
        for path in entries {
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let text = std::fs::read_to_string(&path).map_err(|error| {
                RecordedGoFindingsError::UnreadableFile {
                    path: path.clone(),
                    error_kind: error.kind(),
                }
            })?;
            let relative = path
                .strip_prefix(&project_directory)
                .map(|relative| relative.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            files.push(GoTestProjectFile {
                path: relative,
                text,
            });
        }
    }
    files.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(GoTestProject::RepositoryDirectory { directory, files })
}

pub fn observe_rust_findings(
    input: &ComparisonInputIdentifier,
    texts: &InputTexts,
    project: &GoTestProject,
    check_inputs: &RustCheckInputs,
) -> Result<Vec<RustFinding>, RustFindingsError> {
    let input_file_name = input.input_file_name();
    let mut file_system = InMemoryFileSystem::new()
        .with_file(&input_file_name, texts.source.clone())
        .with_file(
            INPUT_CONFIGURATION_FILE_NAME,
            rust_configuration_text(texts.configuration.as_deref()),
        );
    let repository_file_scope = match project {
        GoTestProject::RepositoryDirectory { directory, files } => {
            let root = ComparisonInputIdentifier::new(directory.clone()).input_file_name();
            file_system = file_system.with_file(&format!("{root}/{GIT_ENTRY_NAME}"), "");
            for file in files {
                let path = format!("{root}/{}", file.path);
                if path != input_file_name {
                    file_system = file_system.with_file(&path, file.text.clone());
                }
            }
            RepositoryFileScope::WholeRepository
        }
        GoTestProject::InputAlone => RepositoryFileScope::SuppliedFilesOnly,
    };
    let enforced_lifecycle_policy_files: Vec<PathBuf> = check_inputs
        .enforced_lifecycle_policies
        .iter()
        .map(|policy| Path::new(ENFORCED_POLICY_DIRECTORY).join(&policy.path))
        .collect();
    for file in check_inputs
        .enforced_lifecycle_policies
        .iter()
        .flat_map(|policy| &policy.chain)
    {
        let path = Path::new(ENFORCED_POLICY_DIRECTORY).join(&file.path);
        file_system = file_system.with_file(&path.to_string_lossy(), file.text.clone());
    }
    let plugin_components = check_inputs
        .plugins
        .as_ref()
        .map_or(&[][..], |plugins| &plugins.components);
    for component in plugin_components {
        file_system = file_system.with_file_of_bytes(&component.path, component.bytes.clone());
    }
    let environment = CheckEnvironment {
        file_system: &file_system,
        git: &NoGitRepository,
        platform_cache_directory: Some(PathBuf::from(CACHE_DIRECTORY)),
        remote_files: &offline_with_empty_cache,
        external_rule_provider_loader: match &check_inputs.plugins {
            Some(plugins) => &plugins.loader,
            None => &LoaderThatReportsEachPluginAsUnavailable,
        },
        repository_file_scope,
    };
    let check_settings = CheckSettings {
        configuration: ConfigurationChoice::UseFile(PathBuf::from(INPUT_CONFIGURATION_FILE_NAME)),
        network_access: Some(NetworkAccess::Offline),
        cache_directory: Some(PathBuf::from(CACHE_DIRECTORY)),
        plugin_components: plugin_components
            .iter()
            .map(|component| component.path.clone())
            .collect(),
        remote_findings: None,
        runner_host_inputs: check_inputs.runner_host_inputs.clone(),
        enforced_lifecycle_policy_files,
        ..CheckSettings::default()
    };
    let mut checked = check_paths_with_configuration(
        &environment,
        &[PathBuf::from(&input_file_name)],
        &check_settings,
    )
    .map_err(|error| RustFindingsError::Check {
        input: input.clone(),
        error,
    })?;
    for project in &mut checked {
        project.analysis.diagnostics =
            with_the_finding_of_each_place(std::mem::take(&mut project.analysis.diagnostics));
    }
    let analyses: Vec<ProjectAnalysis<'_>> = checked.iter().map(CheckedProject::view).collect();
    let mut findings = rust_findings_of_report(
        input,
        json_report(
            &analyses,
            checked
                .iter()
                .map(|checked| checked.hidden_remote_findings)
                .sum(),
        ),
    )?;
    findings.retain(|finding| finding.position.rule != SHELLCHECK_RULE_OF_RSHELLCHECK);
    Ok(findings)
}

/// Go reports a job without `permissions` on the job, also when every job of the workflow lacks
/// them.
///
/// - [`missing-permissions.go`, lines 40 to 76][go-rule]
///
/// [go-rule]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/checking/rules/security/missing-permissions.go#L40-L76
fn with_the_finding_of_each_place(diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    diagnostics
        .into_iter()
        .flat_map(|diagnostic| match diagnostic.finding_of_each_place() {
            [] => vec![diagnostic],
            places => places.to_vec(),
        })
        .collect()
}

pub fn rust_findings_of_report(
    input: &ComparisonInputIdentifier,
    report: JsonReport,
) -> Result<Vec<RustFinding>, RustFindingsError> {
    let input_file_name = input.input_file_name();
    if !report.rule_defects.is_empty() {
        return Err(RustFindingsError::RuleDefects {
            input: input.clone(),
            defects: report.rule_defects.len(),
        });
    }
    report
        .diagnostics
        .into_iter()
        .map(|diagnostic| {
            let start = diagnostic.location.start.ok_or_else(|| {
                RustFindingsError::DiagnosticWithoutPosition {
                    input: input.clone(),
                    rule: diagnostic.rule.clone(),
                }
            })?;
            Ok(RustFinding {
                position: FindingPosition {
                    file: diagnostic
                        .location
                        .file
                        .filter(|file| *file != input_file_name),
                    line: start.line,
                    column: start.column,
                    rule: diagnostic.rule,
                },
                code: diagnostic.code,
                message: diagnostic.message,
            })
        })
        .collect()
}
