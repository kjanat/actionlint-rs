use std::path::{Path, PathBuf};

use actionlint::{
    CheckEnvironment, CheckError, CheckedProject, CommandLineSettings, ConfigurationChoice,
    InMemoryFileSystem, JsonReport, NetworkAccess, ProjectAnalysis, RemoteFileCachePolicy,
    check_paths_with_configuration, json_report,
};
use actionlint_host_interfaces::{
    GitError, GitIgnoreFileMatches, GitRepository, GitWorkingTreeListing, RemoteFileContent,
    RemoteFileLocation, RemoteRepositoryFiles, RemoteRetrievalFailure,
};

use super::finding_differences::FindingPosition;
use super::recorded_go_findings::{ComparisonInputIdentifier, InputTexts};

pub const RUST_CONFIGURATION_FILE_NAME: &str = "actionlint.yaml";
pub const RUST_CONFIGURATION_DISABLING_SHELLCHECK: &str =
    "lint:\n  rules:\n    disable: [shellcheck]\n";
const CACHE_DIRECTORY: &str = "cache";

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

struct WorkingTreeOutsideGit;

impl GitRepository for WorkingTreeOutsideGit {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::NotInsideWorkingTree)
    }

    fn paths_matched_by_ignore_files(
        &self,
        _directory: &Path,
        _paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::NotInsideWorkingTree)
    }
}

struct OfflineWithEmptyCache;

impl RemoteRepositoryFiles for OfflineWithEmptyCache {
    fn fetch_file(
        &self,
        _location: &RemoteFileLocation,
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
    format!(
        "{}{RUST_CONFIGURATION_DISABLING_SHELLCHECK}",
        input_configuration.unwrap_or_default()
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustFinding {
    pub position: FindingPosition,
    pub message: String,
}

pub fn observe_rust_findings(
    input: &ComparisonInputIdentifier,
    texts: &InputTexts,
) -> Result<Vec<RustFinding>, RustFindingsError> {
    let input_file_name = input.input_file_name();
    let file_system = InMemoryFileSystem::new()
        .with_file(&input_file_name, texts.source.clone())
        .with_file(
            RUST_CONFIGURATION_FILE_NAME,
            rust_configuration_text(texts.configuration.as_deref()),
        );
    let environment = CheckEnvironment {
        file_system: &file_system,
        git: &WorkingTreeOutsideGit,
        platform_cache_directory: Some(PathBuf::from(CACHE_DIRECTORY)),
        remote_files: &offline_with_empty_cache,
        plugins: actionlint::PluginSupport::ReportConfiguredPluginsAsUnavailable,
    };
    let command_line = CommandLineSettings {
        configuration: ConfigurationChoice::UseFile(PathBuf::from(RUST_CONFIGURATION_FILE_NAME)),
        network_access: Some(NetworkAccess::Offline),
        cache_directory: Some(PathBuf::from(CACHE_DIRECTORY)),
        plugin_components: Vec::new(),
    };
    let checked = check_paths_with_configuration(
        &environment,
        &[PathBuf::from(&input_file_name)],
        &command_line,
    )
    .map_err(|error| RustFindingsError::Check {
        input: input.clone(),
        error,
    })?;
    let analyses: Vec<ProjectAnalysis<'_>> = checked.iter().map(CheckedProject::view).collect();
    rust_findings_of_report(input, json_report(&analyses))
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
                message: diagnostic.message,
            })
        })
        .collect()
}
