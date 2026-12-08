use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use actionlint_analysis_engine::{AnalysisReport, analyze};
use actionlint_builtin_rules::{builtin_rule_enablement, builtin_rule_set};
use actionlint_diagnostic::{InvalidIdentifier, Severity};
use actionlint_host_interfaces::{
    FileSystem, FileSystemEntryKind, GitHubRawFiles, GitRepository, NativeHttpClient,
    RemoteRepositoryFiles, SystemClock, github_token_from_environment,
};
use actionlint_project_discovery::{DiscoveryError, discover_directory, discover_files};
use actionlint_project_model::Project;
use actionlint_reference_resolution::{
    CachedRemoteRepositoryFiles, DEFAULT_NAMED_REFERENCE_FRESHNESS, NetworkAccess,
    RemoteFileCachePolicy, ResolutionError, resolve_references,
};
use actionlint_report_rendering::ProjectAnalysis;
use actionlint_rule_api::InvalidRuleDeclaration;
use actionlint_suppression_policy::{SuppressionPolicy, apply_policy};

#[derive(Debug, Clone, PartialEq)]
pub struct CheckedProject {
    pub project: Project,
    pub analysis: AnalysisReport,
}

impl CheckedProject {
    pub fn view(&self) -> ProjectAnalysis<'_> {
        ProjectAnalysis {
            project: &self.project,
            analysis: &self.analysis,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckError {
    InvalidBuiltinRules(InvalidRuleDeclaration),
    InvalidPolicyIdentifier(InvalidIdentifier),
    Discovery(DiscoveryError),
    Resolution(ResolutionError),
}

impl fmt::Display for CheckError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBuiltinRules(error) => {
                write!(formatter, "the built-in rules are invalid: {error}")
            }
            Self::InvalidPolicyIdentifier(error) => {
                write!(formatter, "the suppression policy is invalid: {error}")
            }
            Self::Discovery(error) => error.fmt(formatter),
            Self::Resolution(error) => error.fmt(formatter),
        }
    }
}

impl Error for CheckError {}

const CURRENT_DIRECTORY: &str = ".";

pub type GitHubRemoteFiles =
    CachedRemoteRepositoryFiles<GitHubRawFiles<NativeHttpClient>, SystemClock>;

pub fn github_remote_files(
    network_access: NetworkAccess,
    cache_directory: &Path,
    read_environment_variable: impl Fn(&str) -> Option<String>,
) -> GitHubRemoteFiles {
    CachedRemoteRepositoryFiles::new(
        GitHubRawFiles::new(
            NativeHttpClient::new(),
            github_token_from_environment(read_environment_variable),
        ),
        SystemClock,
        cache_directory,
        RemoteFileCachePolicy {
            network_access,
            named_reference_freshness: DEFAULT_NAMED_REFERENCE_FRESHNESS,
        },
    )
}

pub fn check_paths(
    file_system: &dyn FileSystem,
    git: &dyn GitRepository,
    remote: &dyn RemoteRepositoryFiles,
    paths: &[PathBuf],
) -> Result<Vec<CheckedProject>, CheckError> {
    let rules = builtin_rule_set().map_err(CheckError::InvalidBuiltinRules)?;
    let declarations = rules.declarations();
    let policy = SuppressionPolicy {
        enablement: builtin_rule_enablement().map_err(CheckError::InvalidPolicyIdentifier)?,
        ..SuppressionPolicy::default()
    };
    let current_directory = [PathBuf::from(CURRENT_DIRECTORY)];
    let paths = if paths.is_empty() {
        &current_directory[..]
    } else {
        paths
    };
    let mut discovered = Vec::new();
    let mut files = Vec::new();
    for path in paths {
        let kind = file_system
            .entry_kind(path)
            .map_err(|error| CheckError::Discovery(DiscoveryError::FileSystem(error)))?;
        if kind == Some(FileSystemEntryKind::Directory) {
            discovered
                .push(discover_directory(file_system, git, path).map_err(CheckError::Discovery)?);
        } else {
            files.push(path.clone());
        }
    }
    if !files.is_empty() {
        discovered.push(
            discover_files(file_system, git, Path::new(CURRENT_DIRECTORY), &files)
                .map_err(CheckError::Discovery)?,
        );
    }
    discovered
        .into_iter()
        .map(|project| {
            let project =
                resolve_references(project, file_system, remote).map_err(CheckError::Resolution)?;
            let mut analysis = analyze(&project, &rules);
            let outcome = apply_policy(
                &project,
                &declarations,
                std::mem::take(&mut analysis.diagnostics),
                &policy,
            )
            .map_err(CheckError::InvalidPolicyIdentifier)?;
            analysis.diagnostics = outcome.diagnostics;
            Ok(CheckedProject { project, analysis })
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckVerdict {
    NoErrorDiagnostics,
    ErrorDiagnostics,
    RuleDefects,
}

pub fn check_verdict(projects: &[CheckedProject]) -> CheckVerdict {
    let analyses = || projects.iter().map(|checked| &checked.analysis);
    if analyses().any(|analysis| !analysis.rule_defects.is_empty()) {
        CheckVerdict::RuleDefects
    } else if analyses()
        .flat_map(|analysis| &analysis.diagnostics)
        .any(|diagnostic| diagnostic.severity() == Severity::Error)
    {
        CheckVerdict::ErrorDiagnostics
    } else {
        CheckVerdict::NoErrorDiagnostics
    }
}
