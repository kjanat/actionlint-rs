use std::error::Error;
use std::fmt;
use std::path::Path;

use actionlint::builtin_rules::{ExecutableBit, SHELLCHECK_RULE_ID};
use actionlint::rule_api::{InvalidRuleDeclaration, Rule};
use actionlint::{
    CheckedProject, CommittedFileLocation, InMemoryCheckError, InMemoryFile, RemoteFileCachePolicy,
    RemoteFileContent, RemoteRepositoryFiles, RemoteRetrievalFailure, RemoteRevision,
    RevisionResolution, builtin_rule_set, check_in_memory_files,
};

use crate::lint_result::{
    ColumnUnitName, IncompletenessNote, LintResult, ProjectFile, RuleUnavailabilityReason,
    lint_diagnostic, rule_defect_report,
};

const NO_NETWORK_ACCESS: &str = "the browser package has no network access";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectFileLintError {
    Check(InMemoryCheckError),
    InvalidBuiltinRules(InvalidRuleDeclaration),
}

impl fmt::Display for ProjectFileLintError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Check(error) => error.fmt(formatter),
            Self::InvalidBuiltinRules(error) => {
                write!(formatter, "the built-in rules are invalid: {error}")
            }
        }
    }
}

impl Error for ProjectFileLintError {}

struct NoNetworkAccess;

impl RemoteRepositoryFiles for NoNetworkAccess {
    fn resolve_revision(
        &self,
        _revision: &RemoteRevision,
    ) -> Result<RevisionResolution, RemoteRetrievalFailure> {
        Err(RemoteRetrievalFailure::Transport {
            detail: NO_NETWORK_ACCESS.to_owned(),
        })
    }

    fn fetch_file(
        &self,
        _location: &CommittedFileLocation,
    ) -> Result<RemoteFileContent, RemoteRetrievalFailure> {
        Err(RemoteRetrievalFailure::Transport {
            detail: NO_NETWORK_ACCESS.to_owned(),
        })
    }
}

fn no_network_access(
    _policy: RemoteFileCachePolicy,
    _cache_directory: &Path,
) -> Box<dyn RemoteRepositoryFiles> {
    Box::new(NoNetworkAccess)
}

fn in_memory_file(file: &ProjectFile) -> InMemoryFile {
    InMemoryFile {
        path: file.path.clone(),
        text: file.text.clone(),
    }
}

fn rule_notes() -> Result<Vec<IncompletenessNote>, ProjectFileLintError> {
    let declarations = builtin_rule_set()
        .map_err(ProjectFileLintError::InvalidBuiltinRules)?
        .declarations();
    let runs = |rule: &str| {
        declarations
            .iter()
            .any(|declaration| declaration.id().as_str() == rule)
    };
    let mut notes = Vec::new();
    if !runs(SHELLCHECK_RULE_ID) {
        notes.push(IncompletenessNote::RuleNotAvailableHere {
            rule: SHELLCHECK_RULE_ID.to_owned(),
            reason: RuleUnavailabilityReason::LinksGplLicensedShellCheck,
        });
    }
    notes.push(IncompletenessNote::RuleLimitedHere {
        rule: ExecutableBit::METADATA.id.to_owned(),
        reason: RuleUnavailabilityReason::NeedsGitFileModes,
    });
    Ok(notes)
}

fn lint_result(checked: &[CheckedProject]) -> Result<LintResult, ProjectFileLintError> {
    let mut incompleteness: Vec<IncompletenessNote> = checked
        .iter()
        .flat_map(|project| project.analysis.completeness.reasons_for_incompleteness())
        .map(|reason| IncompletenessNote::AnalysisIncomplete {
            reason: reason.clone(),
        })
        .collect();
    incompleteness.extend(rule_notes()?);
    incompleteness.extend(
        checked
            .iter()
            .flat_map(|project| &project.unavailable_plugins)
            .map(|plugin| IncompletenessNote::PluginNotAvailableHere {
                plugin: plugin.to_string(),
            }),
    );
    Ok(LintResult {
        column_unit: ColumnUnitName::Utf16CodeUnits,
        complete: incompleteness.is_empty(),
        incompleteness,
        diagnostics: checked
            .iter()
            .flat_map(|project| {
                project
                    .analysis
                    .diagnostics
                    .iter()
                    .map(|diagnostic| lint_diagnostic(&project.project, diagnostic))
            })
            .collect(),
        rule_defects: checked
            .iter()
            .flat_map(|project| project.analysis.rule_defects.iter().map(rule_defect_report))
            .collect(),
    })
}

pub fn lint_project_files(
    files: &[ProjectFile],
    configuration: Option<&ProjectFile>,
) -> Result<LintResult, ProjectFileLintError> {
    let files: Vec<InMemoryFile> = files.iter().map(in_memory_file).collect();
    let configuration = configuration.map(in_memory_file);
    let checked = check_in_memory_files(&files, configuration.as_ref(), &no_network_access)
        .map_err(ProjectFileLintError::Check)?;
    lint_result(&checked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use actionlint::diagnostic::RuleId;
    use indoc::indoc;

    fn file(path: &str, text: &str) -> ProjectFile {
        ProjectFile {
            path: path.to_owned(),
            text: text.to_owned(),
        }
    }

    const WORKFLOW: &str = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: actions/checkout@v4
              - uses: ./actions/setup
                with:
                  version: 1
    "#};

    const ACTION: &str = indoc! {r#"
        name: Setup
        description: Set up
        runs:
          using: composite
          steps:
            - run: echo setup
              shell: bash
    "#};

    fn rules_of(result: &LintResult) -> Vec<&str> {
        result
            .diagnostics
            .iter()
            .map(|diagnostic| diagnostic.rule.as_str())
            .collect()
    }

    #[test]
    fn a_workflow_resolves_its_local_action_and_names_what_the_browser_leaves_out() {
        let result = lint_project_files(
            &[
                file(".github/workflows/ci.yml", WORKFLOW),
                file("actions/setup/action.yml", ACTION),
            ],
            None,
        )
        .unwrap();
        assert_eq!(rules_of(&result), ["unknown-input"]);
        assert_eq!(result.incompleteness[0], IncompletenessNote::AnalysisIncomplete {
            reason: "\"actions/checkout@v4\" could not be retrieved, so its contract is unknown: the request failed: the browser package has no network access".to_owned()
        });
        assert_eq!(
            result.incompleteness.last(),
            Some(&IncompletenessNote::RuleLimitedHere {
                rule: "executable-bit".to_owned(),
                reason: RuleUnavailabilityReason::NeedsGitFileModes
            })
        );
        assert!(!result.complete);
        assert_eq!(result.column_unit, ColumnUnitName::Utf16CodeUnits);
        assert!(result.rule_defects.is_empty());
    }

    #[test]
    fn the_shellcheck_note_follows_the_rules_of_this_build() {
        let shellcheck_runs = builtin_rule_set()
            .unwrap()
            .declarations()
            .iter()
            .any(|declaration| declaration.id() == &RuleId::new(SHELLCHECK_RULE_ID).unwrap());
        let notes = rule_notes().unwrap();
        assert_eq!(
            notes.contains(&IncompletenessNote::RuleNotAvailableHere {
                rule: "shellcheck".to_owned(),
                reason: RuleUnavailabilityReason::LinksGplLicensedShellCheck
            }),
            !shellcheck_runs
        );
    }

    #[test]
    fn a_configuration_applies_and_a_configured_plugin_is_a_note() {
        let result = lint_project_files(
            &[
                file(".github/workflows/ci.yml", WORKFLOW),
                file("actions/setup/action.yml", ACTION),
            ],
            Some(&file(
                ".github/actionlint.yml",
                indoc! {r#"
                    lint:
                      rules:
                        disable: [unknown-input]
                    plugins:
                      - name: example
                        component: example.wasm
                "#},
            )),
        )
        .unwrap();
        assert_eq!(rules_of(&result), Vec::<&str>::new());
        assert_eq!(
            result.incompleteness.last(),
            Some(&IncompletenessNote::PluginNotAvailableHere {
                plugin: "./example.wasm".to_owned()
            })
        );
    }

    #[test]
    fn invalid_paths_are_errors_with_the_facade_wording() {
        let error = lint_project_files(&[file("/a.yml", "")], None).unwrap_err();
        assert_eq!(
            error.to_string(),
            "file path \"/a.yml\" is invalid: the path starts with \"/\"; give a path relative to the repository root"
        );
        assert_eq!(
            ProjectFileLintError::InvalidBuiltinRules(InvalidRuleDeclaration::DuplicateRuleId(
                RuleId::new("job-id").unwrap()
            ))
            .to_string(),
            "the built-in rules are invalid: rule job-id is declared twice"
        );
        assert_eq!(lint_project_files(&[], None).unwrap().diagnostics, []);
    }
}
