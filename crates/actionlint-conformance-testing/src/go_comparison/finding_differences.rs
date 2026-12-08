use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindingPosition {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub line: u32,
    pub column: u32,
    pub rule: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindingDifferences {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only_go: Vec<FindingPosition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only_rust: Vec<FindingPosition>,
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

fn counted(positions: &[FindingPosition]) -> BTreeMap<&FindingPosition, usize> {
    let mut counts = BTreeMap::new();
    for position in positions {
        *counts.entry(position).or_insert(0) += 1;
    }
    counts
}

pub fn positions_missing_from(
    positions: &[FindingPosition],
    others: &[FindingPosition],
) -> Vec<FindingPosition> {
    let mut remaining = counted(others);
    let mut missing: Vec<FindingPosition> = positions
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

pub fn finding_differences(go: &[FindingPosition], rust: &[FindingPosition]) -> FindingDifferences {
    FindingDifferences {
        only_go: positions_missing_from(go, rust),
        only_rust: positions_missing_from(rust, go),
    }
}
