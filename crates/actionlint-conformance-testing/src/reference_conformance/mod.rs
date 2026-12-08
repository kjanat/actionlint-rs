mod adapter_errors;
mod comparison;
mod fixture_files;
mod language_services_adapter;
mod pipeline_verdict;
mod recorded_differences;
mod reference_cases;
mod reference_projects;
mod runner_adapter;
mod schema_store_adapter;
mod yaml_test_suite_adapter;

pub use adapter_errors::{AdapterError, FixtureStructureProblem};
pub use comparison::{
    CaseObservation, ComparisonReport, ObservationError, ReferenceTally, StaleRecord,
    compare_with_records, observe_case, observe_reference,
};
pub use language_services_adapter::{
    language_service_test_cases, reader_fixture_case, split_reader_fixture_documents,
};
pub use pipeline_verdict::{
    MalformedObservedProblem, ObservedProblem, PipelineStage, RustVerdict, observe_rust_verdict,
};
pub use recorded_differences::{
    AssessmentCategory, AssessmentFinding, AssessmentGroup, RecordedDifferences,
    RecordedDifferencesError, RecordedObservation, parse_recorded_differences,
    read_recorded_differences, validate_recorded_differences,
};
pub use reference_cases::{
    CaseIdentifier, ComparisonContract, FixtureLimit, InputKind, ReferenceCase,
    ReferenceExpectation,
};
pub use reference_projects::ReferenceProject;
pub use runner_adapter::manifest_load_expectations;
