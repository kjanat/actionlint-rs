use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use actionlint_conformance_testing::reference_conformance::ComparisonReport;
use actionlint_conformance_testing::reference_conformance::ReferenceProject;
use actionlint_conformance_testing::reference_conformance::compare_with_records;
use actionlint_conformance_testing::reference_conformance::observe_reference;
use actionlint_conformance_testing::reference_conformance::read_recorded_differences;
use actionlint_conformance_testing::upstream_checkouts::PINNED_CHECKOUTS_BOOTSTRAP_INSTRUCTION;

const RECORDED_DIFFERENCES_FILE: &str = "reference_differences.json";

const CASE_COUNTS_AT_THE_PINNED_REVISIONS: [(ReferenceProject, usize); 3] = [
    (ReferenceProject::ActionsLanguageServices, 208),
    (ReferenceProject::ActionsRunner, 22),
    (ReferenceProject::YamlTestSuite, 402),
];

static COMPARISON_REPORT: LazyLock<Result<ComparisonReport, String>> = LazyLock::new(|| {
    let mut observations = Vec::new();
    for reference in ReferenceProject::ALL {
        let observed = observe_reference(reference).map_err(|error| {
            format!("{reference:?}: {error:?}. {PINNED_CHECKOUTS_BOOTSTRAP_INSTRUCTION}")
        })?;
        observations.extend(observed);
    }
    let recorded_path = Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDED_DIFFERENCES_FILE);
    let recorded = read_recorded_differences(&recorded_path)
        .map_err(|error| format!("{RECORDED_DIFFERENCES_FILE}: {error:?}"))?;
    Ok(compare_with_records(&observations, &recorded))
});

fn comparison_report() -> &'static ComparisonReport {
    COMPARISON_REPORT
        .as_ref()
        .unwrap_or_else(|reason| panic!("{reason}"))
}

#[test]
fn every_reference_case_is_loaded_once() {
    similar_asserts::assert_eq!(actual: comparison_report().duplicate_cases, expected: []);
}

#[test]
#[ignore = "mise run test:compatibility counts the cases of the pinned upstream checkouts"]
fn the_pinned_checkouts_hold_the_recorded_number_of_reference_cases() {
    let observed_counts: BTreeMap<ReferenceProject, usize> = comparison_report()
        .tallies
        .iter()
        .map(|(reference, tally)| (*reference, tally.cases))
        .collect();
    similar_asserts::assert_eq!(
        actual: observed_counts,
        expected: BTreeMap::from(CASE_COUNTS_AT_THE_PINNED_REVISIONS),
        "the case inventory of a pinned checkout changed"
    );
}

#[test]
fn every_difference_from_a_reference_has_a_recorded_assessment() {
    let unrecorded = &comparison_report().unrecorded_differences;
    assert!(
        unrecorded.is_empty(),
        "{} differences have no entry in {RECORDED_DIFFERENCES_FILE}:\n{}",
        unrecorded.len(),
        serde_json::to_string_pretty(unrecorded).unwrap()
    );
}

#[test]
fn every_recorded_difference_matches_the_current_observation() {
    let report = comparison_report();
    similar_asserts::assert_eq!(
        actual: report.stale_records,
        expected: [],
        "recorded observations changed"
    );
    similar_asserts::assert_eq!(
        actual: report.resolved_records,
        expected: [],
        "these cases agree with their reference now. Remove their entries"
    );
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn every_recorded_difference_names_a_case_of_a_pinned_checkout() {
    similar_asserts::assert_eq!(
        actual: comparison_report().records_without_case,
        expected: [],
        "these entries name no case of a pinned checkout"
    );
}
