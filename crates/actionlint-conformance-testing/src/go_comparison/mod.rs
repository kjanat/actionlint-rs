mod comparison_inputs;
mod finding_differences;
mod observed_go_comparison;
mod recorded_go_findings;
mod rust_findings;

pub use comparison_inputs::{
    BOUNDED_FIXTURE_MANIFEST, REFERENCE_CHECKOUT_DIRECTORY, REFERENCE_CORPUS_DIRECTORY,
    comparison_input_identifiers, is_reference_corpus_workflow,
};
pub use finding_differences::{
    CodedFindingPosition, FindingDifferences, FindingPosition, finding_differences,
    positions_missing_from,
};
pub use observed_go_comparison::{
    GoComparisonError, ObservedInput, RECORDED_GO_FINDINGS_FILE, conformance_crate_directory,
    observe_go_comparison, observe_go_comparison_input, repository_root,
};
pub use recorded_go_findings::{
    ComparisonInputIdentifier, InputTexts, RecordedGoFinding, RecordedGoFindings,
    RecordedGoFindingsError, RecordedGoInput, pinned_upstream_actionlint_commit, read_input_texts,
    read_recorded_go_findings, sha256_hexadecimal,
};
pub use rust_findings::{
    ComparisonPlugins, EnforcedPolicyFixture, FixtureGoArgumentError, GoTestProject,
    GoTestProjectFile, RSHELLCHECK_COMPONENT_FILE_NAME, INPUT_CONFIGURATION_FILE_NAME,
    RUST_CONFIGURATION_WITHOUT_SETTINGS, RecordedGoCheckFlags, RustCheckInputs, RustFinding,
    RustFindingsError, SHELLCHECK_RULE_OF_RSHELLCHECK, go_test_project, observe_rust_findings,
    recorded_go_check_flags, rust_configuration_text, rust_findings_of_report,
};
