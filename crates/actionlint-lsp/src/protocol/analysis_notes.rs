use std::path::Path;

use actionlint::CheckedProject;
use actionlint_diagnostics::serialized_findings::SerializedIncompletenessNote;
use actionlint_diagnostics::serialized_findings::SerializedLocation;
use lsp_types::Uri;
use serde::Serialize;

use crate::protocol::position_conversion::LANGUAGE_SERVER_COLUMN_UNIT;
use crate::protocol::position_conversion::lsp_position_of_serialized_position;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum AnalysisNote {
    AnalysisIncomplete {
        reason: String,
        locations: Vec<lsp_types::Location>,
    },
    Unevaluated {
        rules: Vec<String>,
        reason: String,
        locations: Vec<lsp_types::Location>,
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

impl AnalysisNote {
    pub fn worded(&self) -> String {
        match self {
            Self::AnalysisIncomplete { reason, .. } => reason.clone(),
            Self::Unevaluated { rules, reason, .. } => {
                format!("{}{reason}", rule_names_in_a_sentence(rules))
            }
            Self::PluginNotAvailableHere { plugin } => {
                format!("plugin {plugin} does not run here")
            }
        }
    }

    pub fn locations(&self) -> &[lsp_types::Location] {
        match self {
            Self::AnalysisIncomplete { locations, .. } | Self::Unevaluated { locations, .. } => {
                locations
            }
            Self::PluginNotAvailableHere { .. } => &[],
        }
    }
}

fn placed(
    locations: Vec<SerializedLocation>,
    uri_of: &dyn Fn(&Path) -> Option<Uri>,
) -> Vec<lsp_types::Location> {
    locations
        .into_iter()
        .filter_map(|location| {
            Some(lsp_types::Location {
                uri: uri_of(Path::new(&location.file?))?,
                range: lsp_types::Range {
                    start: lsp_position_of_serialized_position(location.start?),
                    end: lsp_position_of_serialized_position(location.end?),
                },
            })
        })
        .collect()
}

fn note_of_the_analysis(
    note: SerializedIncompletenessNote,
    uri_of: &dyn Fn(&Path) -> Option<Uri>,
) -> AnalysisNote {
    match note {
        SerializedIncompletenessNote::Reason { reason, locations } => {
            AnalysisNote::AnalysisIncomplete {
                reason,
                locations: placed(locations, uri_of),
            }
        }
        SerializedIncompletenessNote::Unevaluated {
            rules,
            reason,
            locations,
        } => AnalysisNote::Unevaluated {
            rules,
            reason,
            locations: placed(locations, uri_of),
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
                .map(|note| {
                    let serialized = SerializedIncompletenessNote::new(
                        note,
                        LANGUAGE_SERVER_COLUMN_UNIT,
                        |source| checked.project.source(source),
                    );
                    note_of_the_analysis(serialized, uri_of)
                })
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
    use actionlint_diagnostics::Completeness;
    use actionlint_diagnostics::Location;
    use actionlint_diagnostics::RuleId;
    use actionlint_diagnostics::UnevaluatedPlace;
    use actionlint_diagnostics::source_text::ByteOffset;
    use actionlint_diagnostics::source_text::SourceId;
    use actionlint_diagnostics::source_text::Span;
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
            AnalysisNote::Unevaluated {
                rules: vec![
                    "invalid-output-file".to_owned(),
                    "workflow-command-syntax".to_owned(),
                ],
                reason: "skips the script".to_owned(),
                locations: vec![location.clone()],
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
                    "kind": "unevaluated",
                    "rules": ["invalid-output-file", "workflow-command-syntax"],
                    "reason": "skips the script",
                    "locations": [{
                        "uri": "file:///repository/ci.yml",
                        "range": { "start": { "line": 7, "character": 13 }, "end": { "line": 7, "character": 21 } }
                    }]
                },
                { "kind": "plugin-not-available-here", "plugin": "./example.wasm" }
            ])
        );
        similar_asserts::assert_eq!(
            actual: notes.iter().map(AnalysisNote::worded).collect::<Vec<_>>(),
            expected: [
                "a reason",
                "rules invalid-output-file and workflow-command-syntax skips the script",
                "plugin ./example.wasm does not run here",
            ]
        );
        similar_asserts::assert_eq!(actual: notes[1].locations(), expected: [location]);
        similar_asserts::assert_eq!(actual: notes[2].locations(), expected: []);
    }

    #[test]
    fn an_unevaluated_place_reads_as_the_completeness_words_it() {
        let location = Location {
            source: SourceId::new(0),
            span: Span::empty_at(ByteOffset::new(0)),
        };
        for rules in [
            vec!["workflow-command-syntax"],
            vec!["invalid-output-file", "workflow-command-syntax"],
            vec![
                "errexit-status",
                "invalid-output-file",
                "workflow-command-syntax",
            ],
        ] {
            let completeness = rules
                .iter()
                .fold(Completeness::complete(), |completeness, rule| {
                    completeness.with_unevaluated_place(UnevaluatedPlace {
                        rule: RuleId::new(rule).unwrap(),
                        explanation: "skips the script".to_owned(),
                        document: "ci.yml".to_owned(),
                        location,
                    })
                });
            let note = AnalysisNote::Unevaluated {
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
