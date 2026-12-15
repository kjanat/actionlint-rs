use std::collections::{BTreeMap, BTreeSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::finding_differences::{FindingDifferences, positions_missing_from};
use super::recorded_go_findings::ComparisonInputIdentifier;
use crate::reference_conformance::{AssessmentCategory, AssessmentFinding};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoAssessmentGroup {
    pub findings: Vec<AssessmentFinding>,
    pub differences: BTreeMap<ComparisonInputIdentifier, FindingDifferences>,
}

impl GoAssessmentGroup {
    pub fn categories(&self) -> BTreeSet<AssessmentCategory> {
        self.findings
            .iter()
            .map(|finding| finding.category)
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedGoDifferences {
    pub assessment_groups: Vec<GoAssessmentGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedGoDifferencesError {
    UnreadableFile {
        path: PathBuf,
        error_kind: ErrorKind,
    },
    MalformedJson {
        line: usize,
        column: usize,
    },
    GroupWithoutDifferences {
        group_index: usize,
    },
    GroupWithoutFindings {
        group_index: usize,
    },
    InputWithoutDifferences {
        group_index: usize,
        input: ComparisonInputIdentifier,
    },
    BlankRationale {
        group_index: usize,
    },
    AssessmentWithoutSources {
        group_index: usize,
        category: AssessmentCategory,
    },
    BlankSource {
        group_index: usize,
    },
}

pub fn validate_recorded_go_differences(
    recorded: &RecordedGoDifferences,
) -> Result<(), RecordedGoDifferencesError> {
    for (group_index, group) in recorded.assessment_groups.iter().enumerate() {
        if group.differences.is_empty() {
            return Err(RecordedGoDifferencesError::GroupWithoutDifferences { group_index });
        }
        if group.findings.is_empty() {
            return Err(RecordedGoDifferencesError::GroupWithoutFindings { group_index });
        }
        if let Some((input, _)) = group
            .differences
            .iter()
            .find(|(_, differences)| differences.is_empty())
        {
            return Err(RecordedGoDifferencesError::InputWithoutDifferences {
                group_index,
                input: input.clone(),
            });
        }
        for finding in &group.findings {
            if finding.rationale.trim().is_empty() {
                return Err(RecordedGoDifferencesError::BlankRationale { group_index });
            }
            if finding.category != AssessmentCategory::Unassessed && finding.sources.is_empty() {
                return Err(RecordedGoDifferencesError::AssessmentWithoutSources {
                    group_index,
                    category: finding.category,
                });
            }
            if finding
                .sources
                .iter()
                .any(|source| source.trim().is_empty())
            {
                return Err(RecordedGoDifferencesError::BlankSource { group_index });
            }
        }
    }
    Ok(())
}

pub fn parse_recorded_go_differences(
    text: &str,
) -> Result<RecordedGoDifferences, RecordedGoDifferencesError> {
    let recorded: RecordedGoDifferences =
        serde_json::from_str(text).map_err(|error| RecordedGoDifferencesError::MalformedJson {
            line: error.line(),
            column: error.column(),
        })?;
    validate_recorded_go_differences(&recorded)?;
    Ok(recorded)
}

pub fn read_recorded_go_differences(
    path: &Path,
) -> Result<RecordedGoDifferences, RecordedGoDifferencesError> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        RecordedGoDifferencesError::UnreadableFile {
            path: path.to_path_buf(),
            error_kind: error.kind(),
        }
    })?;
    parse_recorded_go_differences(&text)
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GoComparisonReport {
    pub inputs: usize,
    pub matching_inputs: usize,
    pub unrecorded_differences: BTreeMap<ComparisonInputIdentifier, FindingDifferences>,
    pub stale_records: BTreeMap<ComparisonInputIdentifier, FindingDifferences>,
    pub records_without_input: Vec<ComparisonInputIdentifier>,
    pub differences_by_category: BTreeMap<AssessmentCategory, usize>,
    pub differences_by_rule: BTreeMap<String, usize>,
}

pub fn compare_with_recorded_go_differences(
    observed: &BTreeMap<ComparisonInputIdentifier, FindingDifferences>,
    recorded: &RecordedGoDifferences,
) -> GoComparisonReport {
    let mut recorded_per_input: BTreeMap<&ComparisonInputIdentifier, FindingDifferences> =
        BTreeMap::new();
    let mut report = GoComparisonReport {
        inputs: observed.len(),
        matching_inputs: observed
            .values()
            .filter(|differences| differences.is_empty())
            .count(),
        ..GoComparisonReport::default()
    };
    for group in &recorded.assessment_groups {
        let categories = group.categories();
        for (input, differences) in &group.differences {
            recorded_per_input
                .entry(input)
                .or_default()
                .extend(differences);
            let observed_differences = observed.get(input).cloned().unwrap_or_default();
            let still_observed = differences.count()
                - positions_missing_from(&differences.only_go, &observed_differences.only_go).len()
                - positions_missing_from(&differences.only_rust, &observed_differences.only_rust)
                    .len();
            for category in &categories {
                *report.differences_by_category.entry(*category).or_default() += still_observed;
            }
        }
    }
    for (input, differences) in observed {
        let rules = differences
            .only_go
            .iter()
            .chain(differences.only_rust.iter().map(|coded| &coded.position))
            .map(|position| &position.rule);
        for rule in rules {
            *report.differences_by_rule.entry(rule.clone()).or_default() += 1;
        }
        let recorded = recorded_per_input.remove(input).unwrap_or_default();
        let unrecorded = FindingDifferences {
            only_go: positions_missing_from(&differences.only_go, &recorded.only_go),
            only_rust: positions_missing_from(&differences.only_rust, &recorded.only_rust),
        };
        let stale = FindingDifferences {
            only_go: positions_missing_from(&recorded.only_go, &differences.only_go),
            only_rust: positions_missing_from(&recorded.only_rust, &differences.only_rust),
        };
        if !unrecorded.is_empty() {
            report
                .unrecorded_differences
                .insert(input.clone(), unrecorded);
        }
        if !stale.is_empty() {
            report.stale_records.insert(input.clone(), stale);
        }
    }
    report.records_without_input = recorded_per_input.into_keys().cloned().collect();
    report
}
