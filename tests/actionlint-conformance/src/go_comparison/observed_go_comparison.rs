use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use super::finding_differences::CodedFindingPosition;
use super::finding_differences::FindingDifferences;
use super::finding_differences::FindingPosition;
use super::finding_differences::finding_differences;
use super::recorded_go_findings::ComparisonInputIdentifier;
use super::recorded_go_findings::RecordedGoFinding;
use super::recorded_go_findings::RecordedGoFindingsError;
use super::recorded_go_findings::RecordedGoInput;
use super::recorded_go_findings::read_input_texts;
use super::recorded_go_findings::read_recorded_go_findings;
use super::rust_findings::ComparisonPlugins;
use super::rust_findings::FixtureGoArgumentError;
use super::rust_findings::RustCheckInputs;
use super::rust_findings::RustFinding;
use super::rust_findings::RustFindingsError;
use super::rust_findings::go_test_project;
use super::rust_findings::observe_rust_findings;
use super::rust_findings::recorded_go_check_flags;

pub const RECORDED_GO_FINDINGS_FILE: &str = "go_findings.json";

pub fn conformance_crate_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

pub fn repository_root() -> PathBuf {
    conformance_crate_directory().join("../..")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedInput {
    pub go_findings: Vec<RecordedGoFinding>,
    pub rust_findings: Vec<RustFinding>,
    pub differences: FindingDifferences,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoComparisonError {
    RecordedFindings(RecordedGoFindingsError),
    FixtureGoArguments(FixtureGoArgumentError),
    RustFindings(RustFindingsError),
}

pub fn observe_go_comparison_input(
    repository_root: &Path,
    assessment_date: &str,
    input: &RecordedGoInput,
    plugins: &ComparisonPlugins,
) -> Result<ObservedInput, GoComparisonError> {
    let texts =
        read_input_texts(repository_root, input).map_err(GoComparisonError::RecordedFindings)?;
    let project =
        go_test_project(repository_root, input).map_err(GoComparisonError::RecordedFindings)?;
    let flags = recorded_go_check_flags(
        repository_root,
        &input.id,
        assessment_date,
        &input.fixture_go_arguments,
    )
    .map_err(GoComparisonError::FixtureGoArguments)?;
    let check_inputs = RustCheckInputs {
        runner_host_inputs: flags.runner_host_inputs,
        enforced_lifecycle_policies: flags.enforced_lifecycle_policies,
        plugins: Some(plugins.clone()),
    };
    let rust_findings = observe_rust_findings(&input.id, &texts, &project, &check_inputs)
        .map_err(GoComparisonError::RustFindings)?;
    let go_positions: Vec<FindingPosition> = input
        .findings
        .iter()
        .map(RecordedGoFinding::position)
        .collect();
    let rust_positions: Vec<CodedFindingPosition> = rust_findings
        .iter()
        .map(|finding| CodedFindingPosition {
            position: finding.position.clone(),
            code: finding.code.clone(),
        })
        .collect();
    let differences = finding_differences(&go_positions, &rust_positions);
    Ok(ObservedInput {
        go_findings: input.findings.clone(),
        rust_findings,
        differences,
    })
}

pub fn observe_go_comparison(
    repository_root: &Path,
    recorded_findings_path: &Path,
    plugins: &ComparisonPlugins,
) -> Result<BTreeMap<ComparisonInputIdentifier, ObservedInput>, GoComparisonError> {
    let recorded = read_recorded_go_findings(recorded_findings_path)
        .map_err(GoComparisonError::RecordedFindings)?;
    let assessment_date = recorded.assessment_date;
    recorded
        .inputs
        .iter()
        .map(|input| {
            observe_go_comparison_input(repository_root, &assessment_date, input, plugins)
                .map(|observed| (input.id.clone(), observed))
        })
        .collect()
}
