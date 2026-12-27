use std::collections::BTreeMap;
use std::collections::BTreeSet;

use actionlint::in_memory_check::InMemoryCheckError;
use actionlint_analysis::rule_declarations::InvalidRuleDeclaration;
use actionlint_diagnostics::source_text::SourceTextTooLarge;

use super::adapter_errors::AdapterError;
use super::pipeline_verdict::RustVerdictError;
use super::pipeline_verdict::observe_rust_verdict;
use super::recorded_differences::AssessmentCategory;
use super::recorded_differences::RecordedDifferences;
use super::recorded_differences::RecordedObservation;
use super::reference_cases::CaseIdentifier;
use super::reference_cases::ReferenceCase;
use super::reference_projects::ReferenceProject;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseObservation {
    pub reference: ReferenceProject,
    pub identifier: CaseIdentifier,
    pub observation: RecordedObservation,
    pub differs_from_reference: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObservationError {
    Adapter(AdapterError),
    InputTooLarge {
        case: CaseIdentifier,
        error: SourceTextTooLarge,
    },
    InvalidRuleDeclaration(InvalidRuleDeclaration),
    Check {
        case: CaseIdentifier,
        error: InMemoryCheckError,
    },
    UndeclaredCode {
        case: CaseIdentifier,
        code: String,
    },
}

pub fn observe_case(
    reference: ReferenceProject,
    case: &ReferenceCase,
) -> Result<CaseObservation, ObservationError> {
    let rust_verdict = observe_rust_verdict(case).map_err(|error| match error {
        RustVerdictError::SourceTextTooLarge(error) => ObservationError::InputTooLarge {
            case: case.identifier.clone(),
            error,
        },
        RustVerdictError::InvalidRuleDeclaration(error) => {
            ObservationError::InvalidRuleDeclaration(error)
        }
        RustVerdictError::Check(error) => ObservationError::Check {
            case: case.identifier.clone(),
            error,
        },
        RustVerdictError::UndeclaredCode(code) => ObservationError::UndeclaredCode {
            case: case.identifier.clone(),
            code,
        },
    })?;
    Ok(CaseObservation {
        reference,
        identifier: case.identifier.clone(),
        differs_from_reference: rust_verdict.differs_from_reference(case),
        observation: RecordedObservation {
            reference_expectation: case.reference_expectation,
            rust_verdict,
        },
    })
}

pub fn observe_reference(
    reference: ReferenceProject,
) -> Result<Vec<CaseObservation>, ObservationError> {
    reference
        .load_cases()
        .map_err(ObservationError::Adapter)?
        .iter()
        .map(|case| observe_case(reference, case))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReferenceTally {
    pub cases: usize,
    pub agreements: usize,
    pub differences: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaleRecord {
    pub case: CaseIdentifier,
    pub recorded: RecordedObservation,
    pub observed: RecordedObservation,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ComparisonReport {
    pub tallies: BTreeMap<ReferenceProject, ReferenceTally>,
    pub unrecorded_differences: BTreeMap<CaseIdentifier, RecordedObservation>,
    pub stale_records: Vec<StaleRecord>,
    pub resolved_records: Vec<CaseIdentifier>,
    pub records_without_case: Vec<CaseIdentifier>,
    pub duplicate_cases: Vec<CaseIdentifier>,
    pub current_cases_by_category: BTreeMap<(ReferenceProject, AssessmentCategory), usize>,
}

pub fn compare_with_records(
    observations: &[CaseObservation],
    recorded: &RecordedDifferences,
) -> ComparisonReport {
    let mut records: BTreeMap<
        &CaseIdentifier,
        (&RecordedObservation, BTreeSet<AssessmentCategory>),
    > = BTreeMap::new();
    for group in &recorded.assessment_groups {
        let categories: BTreeSet<AssessmentCategory> = group
            .findings
            .iter()
            .map(|finding| finding.category)
            .collect();
        for (case, observation) in &group.cases {
            records.insert(case, (observation, categories.clone()));
        }
    }
    let mut report = ComparisonReport::default();
    let mut seen_cases = BTreeSet::new();
    for observed in observations {
        if !seen_cases.insert(&observed.identifier) {
            report.duplicate_cases.push(observed.identifier.clone());
        }
        let tally = report.tallies.entry(observed.reference).or_default();
        tally.cases += 1;
        let record = records.remove(&observed.identifier);
        if !observed.differs_from_reference {
            tally.agreements += 1;
            if record.is_some() {
                report.resolved_records.push(observed.identifier.clone());
            }
            continue;
        }
        tally.differences += 1;
        match record {
            None => {
                report
                    .unrecorded_differences
                    .insert(observed.identifier.clone(), observed.observation.clone());
            }
            Some((recorded_observation, _)) if *recorded_observation != observed.observation => {
                report.stale_records.push(StaleRecord {
                    case: observed.identifier.clone(),
                    recorded: recorded_observation.clone(),
                    observed: observed.observation.clone(),
                });
            }
            Some((_, categories)) => {
                for category in categories {
                    *report
                        .current_cases_by_category
                        .entry((observed.reference, category))
                        .or_default() += 1;
                }
            }
        }
    }
    report.records_without_case = records.into_keys().cloned().collect();
    report
}
