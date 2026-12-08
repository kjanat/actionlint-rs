use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use super::finding_differences::{
    CodedFindingPosition, FindingDifferences, FindingPosition, finding_differences,
};
use super::recorded_go_findings::{
    ComparisonInputIdentifier, RecordedGoFinding, RecordedGoFindingsError,
    check_recorded_commit_against_pin, read_input_texts, read_recorded_go_findings,
};
use super::rust_findings::{
    RustFinding, RustFindingsError, go_test_project, observe_rust_findings,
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
    RustFindings(RustFindingsError),
}

pub fn observe_go_comparison(
    repository_root: &Path,
    recorded_findings_path: &Path,
) -> Result<BTreeMap<ComparisonInputIdentifier, ObservedInput>, GoComparisonError> {
    let recorded = read_recorded_go_findings(recorded_findings_path)
        .map_err(GoComparisonError::RecordedFindings)?;
    let mise_configuration =
        std::fs::read_to_string(repository_root.join("mise.toml")).map_err(|error| {
            GoComparisonError::RecordedFindings(RecordedGoFindingsError::UnreadableFile {
                path: repository_root.join("mise.toml"),
                error_kind: error.kind(),
            })
        })?;
    check_recorded_commit_against_pin(&recorded, &mise_configuration)
        .map_err(GoComparisonError::RecordedFindings)?;
    recorded
        .inputs
        .into_iter()
        .map(|input| {
            let texts = read_input_texts(repository_root, &input)
                .map_err(GoComparisonError::RecordedFindings)?;
            let project = go_test_project(repository_root, &input)
                .map_err(GoComparisonError::RecordedFindings)?;
            let rust_findings = observe_rust_findings(&input.id, &texts, &project)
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
