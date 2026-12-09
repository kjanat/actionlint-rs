use std::path::{Path, PathBuf};

use actionlint::CheckedProject;
use actionlint::diagnostic::{IncompletenessNote, Location};
use actionlint::project_model::Project;
use lsp_types::Uri;
use serde::Serialize;

use crate::position_conversion::lsp_range;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RuleUnavailabilityReason {
    LinksGplLicensedShellCheck,
    NeedsGitFileModes,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum AnalysisNote {
    AnalysisIncomplete {
        reason: String,
        locations: Vec<lsp_types::Location>,
    },
    RuleSkipped {
        rules: Vec<String>,
        reason: String,
        locations: Vec<lsp_types::Location>,
    },
    RuleNotAvailableHere {
        rule: String,
        reason: RuleUnavailabilityReason,
    },
    RuleLimitedHere {
        rule: String,
        reason: RuleUnavailabilityReason,
    },
    PluginNotAvailableHere {
        plugin: String,
    },
}

fn rule_names_in_a_sentence(rules: &[String]) -> String {
    match rules {
        [] => String::new(),
        [rule] => format!("rule {rule} "),
        [earlier @ .., last] => format!("rules {} and {last} ", earlier.join(", ")),
    }
}

fn reason_name(reason: RuleUnavailabilityReason) -> &'static str {
    match reason {
        RuleUnavailabilityReason::LinksGplLicensedShellCheck => "links-gpl-licensed-shell-check",
        RuleUnavailabilityReason::NeedsGitFileModes => "needs-git-file-modes",
    }
}

impl AnalysisNote {
    pub fn worded(&self) -> String {
        match self {
            Self::AnalysisIncomplete { reason, .. } => reason.clone(),
            Self::RuleSkipped { rules, reason, .. } => {
                format!("{}{reason}", rule_names_in_a_sentence(rules))
            }
            Self::RuleNotAvailableHere { rule, reason } => {
                format!("rule {rule} does not run here ({})", reason_name(*reason))
            }
            Self::RuleLimitedHere { rule, reason } => {
                format!("rule {rule} reports less here ({})", reason_name(*reason))
            }
            Self::PluginNotAvailableHere { plugin } => {
                format!("plugin {plugin} does not run here")
            }
        }
    }

    pub fn locations(&self) -> &[lsp_types::Location] {
        match self {
            Self::AnalysisIncomplete { locations, .. } | Self::RuleSkipped { locations, .. } => {
                locations
            }
            Self::RuleNotAvailableHere { .. }
            | Self::RuleLimitedHere { .. }
            | Self::PluginNotAvailableHere { .. } => &[],
        }
    }
}

fn placed(
    project: &Project,
    locations: &[Location],
    uri_of: &dyn Fn(&Path) -> Option<Uri>,
) -> Vec<lsp_types::Location> {
    locations
        .iter()
        .filter_map(|location| {
            let source = project.source(location.source)?;
            Some(lsp_types::Location {
                uri: uri_of(&PathBuf::from(source.name()))?,
                range: lsp_range(source, location.span)?,
            })
        })
        .collect()
}

fn note_of_the_analysis(
    project: &Project,
    note: IncompletenessNote<'_>,
    uri_of: &dyn Fn(&Path) -> Option<Uri>,
) -> AnalysisNote {
    match note {
        IncompletenessNote::Reason { reason, locations } => AnalysisNote::AnalysisIncomplete {
            reason: reason.to_owned(),
            locations: placed(project, locations, uri_of),
        },
        IncompletenessNote::RulesSkipped {
            rules,
            reason,
            locations,
        } => AnalysisNote::RuleSkipped {
            rules: rules.iter().map(ToString::to_string).collect(),
            reason: reason.to_string(),
            locations: placed(project, locations, uri_of),
        },
    }
}

pub fn analysis_notes(
    projects: &[CheckedProject],
    notes_of_the_host: &[AnalysisNote],
    uri_of: &dyn Fn(&Path) -> Option<Uri>,
) -> Vec<AnalysisNote> {
    projects
        .iter()
        .flat_map(|checked| {
            checked
                .analysis
                .completeness
                .notes()
                .into_iter()
                .map(|note| note_of_the_analysis(&checked.project, note, uri_of))
                .collect::<Vec<_>>()
        })
        .chain(notes_of_the_host.iter().cloned())
        .chain(
            projects
                .iter()
                .flat_map(|project| &project.unavailable_plugins)
                .map(|plugin| AnalysisNote::PluginNotAvailableHere {
                    plugin: plugin.to_string(),
                }),
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use std::str::FromStr;

    use super::*;
    use actionlint::diagnostic::{Completeness, RuleId, SkippedRuleNote};
    use actionlint::source_text::{SourceId, Span};
    use serde_json::json;

    fn range(line: u32, start: u32, end: u32) -> lsp_types::Range {
        lsp_types::Range {
            start: lsp_types::Position {
                line,
                character: start,
            },
            end: lsp_types::Position {
                line,
                character: end,
            },
        }
    }

    #[test]
    fn notes_serialize_with_their_kind_and_read_as_text() {
        let location = lsp_types::Location {
            uri: Uri::from_str("file:///repository/ci.yml").unwrap(),
            range: range(7, 13, 21),
        };
        let notes = [
            AnalysisNote::AnalysisIncomplete {
                reason: "a reason".to_owned(),
                locations: Vec::new(),
            },
            AnalysisNote::RuleSkipped {
                rules: vec!["invalid-output-file".to_owned(), "shellcheck".to_owned()],
                reason: "skips the script".to_owned(),
                locations: vec![location.clone()],
            },
            AnalysisNote::RuleNotAvailableHere {
                rule: "shellcheck".to_owned(),
                reason: RuleUnavailabilityReason::LinksGplLicensedShellCheck,
            },
            AnalysisNote::RuleLimitedHere {
                rule: "executable-bit".to_owned(),
                reason: RuleUnavailabilityReason::NeedsGitFileModes,
            },
            AnalysisNote::PluginNotAvailableHere {
                plugin: "./example.wasm".to_owned(),
            },
        ];
        similar_asserts::assert_eq!(
            actual: serde_json::to_value(&notes).unwrap(),
            expected: json!([
                { "kind": "analysis-incomplete", "reason": "a reason", "locations": [] },
                {
                    "kind": "rule-skipped",
                    "rules": ["invalid-output-file", "shellcheck"],
                    "reason": "skips the script",
                    "locations": [{
                        "uri": "file:///repository/ci.yml",
                        "range": { "start": { "line": 7, "character": 13 }, "end": { "line": 7, "character": 21 } }
                    }]
                },
                {
                    "kind": "rule-not-available-here",
                    "rule": "shellcheck",
                    "reason": "links-gpl-licensed-shell-check"
                },
                { "kind": "rule-limited-here", "rule": "executable-bit", "reason": "needs-git-file-modes" },
                { "kind": "plugin-not-available-here", "plugin": "./example.wasm" }
            ])
        );
        similar_asserts::assert_eq!(
            actual: notes.iter().map(AnalysisNote::worded).collect::<Vec<_>>(),
            expected: [
                "a reason",
                "rules invalid-output-file and shellcheck skips the script",
                "rule shellcheck does not run here (links-gpl-licensed-shell-check)",
                "rule executable-bit reports less here (needs-git-file-modes)",
                "plugin ./example.wasm does not run here",
            ]
        );
        similar_asserts::assert_eq!(actual: notes[1].locations(), expected: [location]);
        similar_asserts::assert_eq!(actual: notes[2].locations(), expected: []);
    }

    #[test]
    fn a_skipped_rule_note_reads_as_the_completeness_words_it() {
        let location = Location {
            source: SourceId::new(0),
            span: Span::empty_at(actionlint::source_text::ByteOffset::new(0)),
        };
        for rules in [
            vec!["shellcheck"],
            vec!["invalid-output-file", "shellcheck"],
            vec!["errexit-status", "invalid-output-file", "shellcheck"],
        ] {
            let completeness = rules
                .iter()
                .fold(Completeness::complete(), |completeness, rule| {
                    completeness.with_skipped_rule_note(SkippedRuleNote {
                        rule: RuleId::new(rule).unwrap(),
                        explanation: "skips the script".to_owned(),
                        document: "ci.yml".to_owned(),
                        location,
                    })
                });
            let note = AnalysisNote::RuleSkipped {
                rules: rules.iter().map(|rule| (*rule).to_owned()).collect(),
                reason: "skips the script in ci.yml".to_owned(),
                locations: Vec::new(),
            };
            similar_asserts::assert_eq!(
                actual: completeness.reasons_for_incompleteness(),
                expected: vec![note.worded()]
            );
        }
    }
}
