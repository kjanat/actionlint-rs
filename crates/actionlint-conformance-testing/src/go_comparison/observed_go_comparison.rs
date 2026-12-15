use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::finding_differences::{
    CodedFindingPosition, FindingDifferences, FindingPosition, finding_differences,
};
use super::recorded_go_findings::{
    ComparisonInputIdentifier, RecordedGoFinding, RecordedGoFindingsError, read_input_texts,
    read_recorded_go_findings,
};
use super::rust_findings::{
    ComparisonPlugins, FixtureGoArgumentError, RustCheckInputs, RustFinding, RustFindingsError,
    go_test_project, observe_rust_findings, recorded_go_check_flags,
};

pub const RECORDED_GO_FINDINGS_FILE: &str = "go_findings.json";
pub const RECORDED_GO_DIFFERENCES_FILE: &str = "go_differences.json";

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
        .into_iter()
        .map(|input| {
            let texts = read_input_texts(repository_root, &input)
                .map_err(GoComparisonError::RecordedFindings)?;
            let project = go_test_project(repository_root, &input)
                .map_err(GoComparisonError::RecordedFindings)?;
            let flags = recorded_go_check_flags(
                repository_root,
                &input.id,
                &assessment_date,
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
            Ok((
                input.id,
                ObservedInput {
                    go_findings: input.findings,
                    rust_findings,
                    differences,
                },
            ))
        })
        .collect()
}
