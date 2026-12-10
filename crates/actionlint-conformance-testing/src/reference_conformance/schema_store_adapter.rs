use std::path::Path;

use super::adapter_errors::AdapterError;
use super::fixture_files::{read_fixture_text, relative_slash_path, sorted_files_in_directory};
use super::reference_cases::{
    CaseIdentifier, ComparisonCriterion, InputKind, ReferenceCase, ReferenceExpectation,
};

const FIXTURE_DIRECTORIES: [(&str, InputKind, ReferenceExpectation); 4] = [
    (
        "src/test/github-action",
        InputKind::ActionManifest,
        ReferenceExpectation::Accepted,
    ),
    (
        "src/negative_test/github-action",
        InputKind::ActionManifest,
        ReferenceExpectation::Rejected,
    ),
    (
        "src/test/github-workflow",
        InputKind::Workflow,
        ReferenceExpectation::Accepted,
    ),
    (
        "src/negative_test/github-workflow",
        InputKind::Workflow,
        ReferenceExpectation::Rejected,
    ),
];

pub(crate) fn schema_store_cases(checkout: &Path) -> Result<Vec<ReferenceCase>, AdapterError> {
    let mut cases = Vec::new();
    for (directory, input_kind, reference_expectation) in FIXTURE_DIRECTORIES {
        for path in sorted_files_in_directory(&checkout.join(directory), |_| true)? {
            cases.push(ReferenceCase {
                identifier: CaseIdentifier::new(relative_slash_path(checkout, &path)),
                input: read_fixture_text(&path)?,
                input_kind,
                reference_expectation,
                criterion: ComparisonCriterion::Acceptance,
            });
        }
    }
    Ok(cases)
}
