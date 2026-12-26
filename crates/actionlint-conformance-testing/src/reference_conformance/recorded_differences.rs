use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::Path;
use std::path::PathBuf;

use serde::Deserialize;
use serde::Serialize;

use super::pipeline_verdict::RustVerdict;
use super::reference_cases::CaseIdentifier;
use super::reference_cases::ReferenceExpectation;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AssessmentCategory {
    ActionlintGap,
    ReferenceGap,
    ExtraLint,
    AdapterLimit,
    DependencyGap,
    IntendedDifference,
    SameFindingDifferentRuleOrPosition,
    Unassessed,
}

impl AssessmentCategory {
    pub const ALL: [Self; 8] = [
        Self::ActionlintGap,
        Self::ReferenceGap,
        Self::ExtraLint,
        Self::AdapterLimit,
        Self::DependencyGap,
        Self::IntendedDifference,
        Self::SameFindingDifferentRuleOrPosition,
        Self::Unassessed,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::ActionlintGap => "actionlint-gap",
            Self::ReferenceGap => "reference-gap",
            Self::ExtraLint => "extra-lint",
            Self::AdapterLimit => "adapter-limit",
            Self::DependencyGap => "dependency-gap",
            Self::IntendedDifference => "intended-difference",
            Self::SameFindingDifferentRuleOrPosition => "same-finding-different-rule-or-position",
            Self::Unassessed => "unassessed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssessmentFinding {
    pub category: AssessmentCategory,
    pub rationale: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedObservation {
    pub reference_expectation: ReferenceExpectation,
    pub rust_verdict: RustVerdict,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssessmentGroup {
    pub findings: Vec<AssessmentFinding>,
    pub cases: BTreeMap<CaseIdentifier, RecordedObservation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedDifferences {
    pub assessment_groups: Vec<AssessmentGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedDifferencesError {
    UnreadableFile {
        path: PathBuf,
        error_kind: ErrorKind,
    },
    MalformedJson {
        line: usize,
        column: usize,
    },
    GroupWithoutCases {
        group_index: usize,
    },
    GroupWithoutFindings {
        group_index: usize,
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
    CaseInMoreThanOneGroup {
        case: CaseIdentifier,
    },
}

pub fn parse_recorded_differences(
    text: &str,
) -> Result<RecordedDifferences, RecordedDifferencesError> {
    let recorded: RecordedDifferences =
        serde_json::from_str(text).map_err(|error| RecordedDifferencesError::MalformedJson {
            line: error.line(),
            column: error.column(),
        })?;
    validate_recorded_differences(&recorded)?;
    Ok(recorded)
}

pub fn read_recorded_differences(
    path: &Path,
) -> Result<RecordedDifferences, RecordedDifferencesError> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        RecordedDifferencesError::UnreadableFile {
            path: path.to_path_buf(),
            error_kind: error.kind(),
        }
    })?;
    parse_recorded_differences(&text)
}

pub fn validate_recorded_differences(
    recorded: &RecordedDifferences,
) -> Result<(), RecordedDifferencesError> {
    let mut seen_cases = BTreeSet::new();
    for (group_index, group) in recorded.assessment_groups.iter().enumerate() {
        if group.cases.is_empty() {
            return Err(RecordedDifferencesError::GroupWithoutCases { group_index });
        }
        if group.findings.is_empty() {
            return Err(RecordedDifferencesError::GroupWithoutFindings { group_index });
        }
        for finding in &group.findings {
            if finding.rationale.trim().is_empty() {
                return Err(RecordedDifferencesError::BlankRationale { group_index });
            }
            if finding.category != AssessmentCategory::Unassessed && finding.sources.is_empty() {
                return Err(RecordedDifferencesError::AssessmentWithoutSources {
                    group_index,
                    category: finding.category,
                });
            }
            if finding
                .sources
                .iter()
                .any(|source| source.trim().is_empty())
            {
                return Err(RecordedDifferencesError::BlankSource { group_index });
            }
        }
        for case in group.cases.keys() {
            if !seen_cases.insert(case) {
                return Err(RecordedDifferencesError::CaseInMoreThanOneGroup {
                    case: case.clone(),
                });
            }
        }
    }
    Ok(())
}
