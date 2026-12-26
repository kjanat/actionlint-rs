use std::collections::BTreeMap;

use actionlint_builtin_rules::go_rule_names::GO_RULE_NAMES;
use actionlint_rule_analysis::legacy_rule_names::CorrespondingCheck;
use serde::Deserialize;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindingPosition {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub line: u32,
    pub column: u32,
    pub rule: String,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(
    from = "RecordedCodedFindingPosition",
    into = "RecordedCodedFindingPosition"
)]
pub struct CodedFindingPosition {
    pub position: FindingPosition,
    pub code: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordedCodedFindingPosition {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file: Option<String>,
    line: u32,
    column: u32,
    rule: String,
    code: String,
}

impl From<RecordedCodedFindingPosition> for CodedFindingPosition {
    fn from(recorded: RecordedCodedFindingPosition) -> Self {
        Self {
            position: FindingPosition {
                file: recorded.file,
                line: recorded.line,
                column: recorded.column,
                rule: recorded.rule,
            },
            code: recorded.code,
        }
    }
}

impl From<CodedFindingPosition> for RecordedCodedFindingPosition {
    fn from(coded: CodedFindingPosition) -> Self {
        Self {
            file: coded.position.file,
            line: coded.position.line,
            column: coded.position.column,
            rule: coded.position.rule,
            code: coded.code,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindingDifferences {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only_go: Vec<FindingPosition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only_rust: Vec<CodedFindingPosition>,
}

impl FindingDifferences {
    pub fn is_empty(&self) -> bool {
        self.only_go.is_empty() && self.only_rust.is_empty()
    }

    pub fn count(&self) -> usize {
        self.only_go.len() + self.only_rust.len()
    }

    pub fn extend(&mut self, other: &Self) {
        self.only_go.extend(other.only_go.iter().cloned());
        self.only_rust.extend(other.only_rust.iter().cloned());
        self.only_go.sort();
        self.only_rust.sort();
    }
}

fn counted<Position: Ord>(positions: &[Position]) -> BTreeMap<&Position, usize> {
    let mut counts = BTreeMap::new();
    for position in positions {
        *counts.entry(position).or_insert(0) += 1;
    }
    counts
}

pub fn positions_missing_from<Position: Ord + Clone>(
    positions: &[Position],
    others: &[Position],
) -> Vec<Position> {
    let mut remaining = counted(others);
    let mut missing: Vec<Position> = positions
        .iter()
        .filter(|position| match remaining.get_mut(position) {
            Some(count) if *count > 0 => {
                *count -= 1;
                false
            }
            _ => true,
        })
        .cloned()
        .collect();
    missing.sort();
    missing
}

fn reports_the_go_rule(go: &FindingPosition, rust: &CodedFindingPosition) -> bool {
    let position = &rust.position;
    go.file == position.file
        && go.line == position.line
        && go.column == position.column
        && GO_RULE_NAMES
            .go_rule_correspondence(&go.rule)
            .is_some_and(|correspondence| {
                correspondence.checks.iter().any(|check| match check {
                    CorrespondingCheck::WholeRule { rule } => *rule == position.rule,
                    CorrespondingCheck::OneCode { rule, code } => {
                        *rule == position.rule && *code == rust.code
                    }
                })
            })
}

pub fn finding_differences(
    go: &[FindingPosition],
    rust: &[CodedFindingPosition],
) -> FindingDifferences {
    let rust_positions: Vec<FindingPosition> =
        rust.iter().map(|coded| coded.position.clone()).collect();
    let mut only_go = positions_missing_from(go, &rust_positions);
    let mut unmatched_go = counted(go);
    let mut only_rust: Vec<&CodedFindingPosition> = rust
        .iter()
        .filter(|coded| match unmatched_go.get_mut(&coded.position) {
            Some(count) if *count > 0 => {
                *count -= 1;
                false
            }
            _ => true,
        })
        .collect();
    only_rust.sort();
    only_go.retain(|go_position| {
        match only_rust
            .iter()
            .position(|rust_position| reports_the_go_rule(go_position, rust_position))
        {
            Some(index) => {
                only_rust.remove(index);
                false
            }
            None => true,
        }
    });
    FindingDifferences {
        only_go,
        only_rust: only_rust.into_iter().cloned().collect(),
    }
}
