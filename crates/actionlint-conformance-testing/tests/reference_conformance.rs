use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use actionlint_conformance_testing::reference_conformance::{
    AssessmentCategory, CaseObservation, ComparisonReport, RecordedDifferences, ReferenceProject,
    compare_with_records, observe_reference, read_recorded_differences,
};

const RECORDED_DIFFERENCES_FILE: &str = "reference_differences.json";

const CASE_COUNTS_AT_THE_PINNED_REVISIONS: [(ReferenceProject, usize); 4] = [
    (ReferenceProject::ActionsLanguageServices, 208),
    (ReferenceProject::ActionsRunner, 22),
    (ReferenceProject::SchemaStore, 81),
    (ReferenceProject::YamlTestSuite, 402),
];

struct ConformanceRun {
    observations: Vec<CaseObservation>,
    recorded: RecordedDifferences,
    report: ComparisonReport,
}

static CONFORMANCE_RUN: LazyLock<ConformanceRun> = LazyLock::new(|| {
    let mut observations = Vec::new();
    for reference in ReferenceProject::ALL {
        let observed = observe_reference(reference).unwrap_or_else(|error| {
            panic!(
                "{reference:?}: {error:?}. Run `mise bootstrap --yes --only tools,repos` to create the pinned checkouts"
            )
        });
        observations.extend(observed);
    }
    let recorded_path = Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDED_DIFFERENCES_FILE);
    let recorded = read_recorded_differences(&recorded_path).unwrap();
    let report = compare_with_records(&observations, &recorded);
    ConformanceRun {
        observations,
        recorded,
        report,
    }
});

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn every_reference_case_is_loaded_once() {
    let run = &*CONFORMANCE_RUN;
    assert_eq!(run.report.duplicate_cases, []);
    let observed_counts: BTreeMap<ReferenceProject, usize> = run
        .report
        .tallies
        .iter()
        .map(|(reference, tally)| (*reference, tally.cases))
        .collect();
    assert_eq!(
        observed_counts,
        BTreeMap::from(CASE_COUNTS_AT_THE_PINNED_REVISIONS),
        "the case inventory of a pinned checkout changed"
    );
}

#[test]
fn every_difference_from_a_reference_has_a_recorded_assessment() {
    let unrecorded = &CONFORMANCE_RUN.report.unrecorded_differences;
    assert!(
        unrecorded.is_empty(),
        "{} differences have no entry in {RECORDED_DIFFERENCES_FILE}:\n{}",
        unrecorded.len(),
        serde_json::to_string_pretty(unrecorded).unwrap()
    );
}

#[test]
fn every_recorded_difference_matches_the_current_observation() {
    let report = &CONFORMANCE_RUN.report;
    assert_eq!(report.stale_records, [], "recorded observations changed");
    assert_eq!(
        report.resolved_records,
        [],
        "these cases agree with their reference now. Remove their entries"
    );
    assert_eq!(
        report.records_without_case,
        [],
        "these entries name no case of a pinned checkout"
    );
}

#[test]
fn agreement_and_assessment_counts_per_reference() {
    let run = &*CONFORMANCE_RUN;
    println!(
        "{} observations, {} assessment groups",
        run.observations.len(),
        run.recorded.assessment_groups.len()
    );
    println!("reference                cases  agreements  differences");
    for (reference, tally) in &run.report.tallies {
        println!(
            "{:<24} {:>5}  {:>10}  {:>11}",
            reference.case_identifier_prefix(),
            tally.cases,
            tally.agreements,
            tally.differences
        );
    }
    println!("current assessed cases per category");
    for reference in ReferenceProject::ALL {
        for category in AssessmentCategory::ALL {
            let count = run
                .report
                .current_cases_by_category
                .get(&(reference, category))
                .copied()
                .unwrap_or(0);
            if count > 0 {
                println!(
                    "{:<24} {:<20} {count:>5}",
                    reference.case_identifier_prefix(),
                    category.name()
                );
            }
        }
    }
    assert_eq!(run.report.tallies.len(), ReferenceProject::ALL.len());
}
