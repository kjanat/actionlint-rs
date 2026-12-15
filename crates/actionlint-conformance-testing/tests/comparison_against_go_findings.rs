use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use actionlint_conformance_testing::go_comparison::{
    ComparisonInputIdentifier, ComparisonPlugins, FindingDifferences, GoComparisonReport,
    RECORDED_GO_DIFFERENCES_FILE, RECORDED_GO_FINDINGS_FILE, RecordedGoDifferences,
    compare_with_recorded_go_differences, conformance_crate_directory, observe_go_comparison,
    read_recorded_go_differences, repository_root,
};
use actionlint_conformance_testing::reference_conformance::AssessmentCategory;
use actionlint_conformance_testing::upstream_checkouts::PINNED_CHECKOUTS_BOOTSTRAP_INSTRUCTION;
use actionlint_suppression_policy::{CorrespondingCheck, go_rule_correspondence};

struct GoComparisonRun {
    recorded: RecordedGoDifferences,
    report: GoComparisonReport,
}

static GO_COMPARISON_RUN: LazyLock<Result<GoComparisonRun, String>> = LazyLock::new(|| {
    let observed = observe_go_comparison(
        &repository_root(),
        &conformance_crate_directory().join(RECORDED_GO_FINDINGS_FILE),
        &ComparisonPlugins::rshellcheck(
            &Path::new(env!("CARGO_TARGET_TMPDIR")).join("../wasm32-wasip2/release"),
        ),
    )
    .map_err(|error| {
        format!(
            "{error:?}. {PINNED_CHECKOUTS_BOOTSTRAP_INSTRUCTION}, run `mise run plugins`, and run `mise run record:go-findings` after a pin or fixture change"
        )
    })?;
    let differences: BTreeMap<ComparisonInputIdentifier, FindingDifferences> = observed
        .into_iter()
        .map(|(input, observation)| (input, observation.differences))
        .collect();
    let recorded = read_recorded_go_differences(
        &conformance_crate_directory().join(RECORDED_GO_DIFFERENCES_FILE),
    )
    .map_err(|error| format!("{RECORDED_GO_DIFFERENCES_FILE}: {error:?}"))?;
    let report = compare_with_recorded_go_differences(&differences, &recorded);
    Ok(GoComparisonRun { recorded, report })
});

fn go_comparison_run() -> &'static GoComparisonRun {
    GO_COMPARISON_RUN
        .as_ref()
        .unwrap_or_else(|reason| panic!("{reason}"))
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn every_difference_from_the_go_implementation_has_a_recorded_assessment() {
    let unrecorded = &go_comparison_run().report.unrecorded_differences;
    assert!(
        unrecorded.is_empty(),
        "{} inputs have differences without an entry in {RECORDED_GO_DIFFERENCES_FILE}. `cargo run -p actionlint-conformance-testing --example go_comparison_differences` prints them with messages:\n{}",
        unrecorded.len(),
        serde_json::to_string_pretty(unrecorded).unwrap()
    );
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn every_recorded_difference_is_still_observed() {
    let report = &go_comparison_run().report;
    assert!(
        report.stale_records.is_empty(),
        "these recorded differences are gone. Remove them from {RECORDED_GO_DIFFERENCES_FILE}:\n{}",
        serde_json::to_string_pretty(&report.stale_records).unwrap()
    );
    similar_asserts::assert_eq!(
        actual: report.records_without_input,
        expected: Vec::<ComparisonInputIdentifier>::new(),
        "these entries name no recorded input"
    );
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn matching_inputs_and_differences_per_category() {
    let run = go_comparison_run();
    println!(
        "{} of {} inputs match the Go implementation, and the recorded differences form {} assessment groups",
        run.report.matching_inputs,
        run.report.inputs,
        run.recorded.assessment_groups.len()
    );
    println!("differences per category");
    for category in AssessmentCategory::ALL {
        let count = run
            .report
            .differences_by_category
            .get(&category)
            .copied()
            .unwrap_or(0);
        if count > 0 {
            println!("{:<40} {count:>5}", category.name());
        }
    }
    println!("differences per rule");
    for (rule, count) in &run.report.differences_by_rule {
        println!("{rule:<40} {count:>5}");
    }
    assert!(run.report.inputs > 0);
}

#[test]
fn every_recorded_finding_under_another_rule_id_has_a_go_rule_correspondence() {
    let recorded = read_recorded_go_differences(
        &conformance_crate_directory().join(RECORDED_GO_DIFFERENCES_FILE),
    )
    .unwrap();
    let mut missing: Vec<String> = Vec::new();
    for group in &recorded.assessment_groups {
        if !group
            .categories()
            .contains(&AssessmentCategory::SameFindingDifferentRuleOrPosition)
        {
            continue;
        }
        for (input, differences) in &group.differences {
            for go in &differences.only_go {
                for rust in differences.only_rust.iter().filter(|rust| {
                    rust.position.file == go.file
                        && rust.position.line == go.line
                        && rust.position.rule != go.rule
                }) {
                    let covered = go_rule_correspondence(&go.rule).is_some_and(|correspondence| {
                        correspondence.checks.iter().any(|check| match check {
                            CorrespondingCheck::WholeRule { rule } => *rule == rust.position.rule,
                            CorrespondingCheck::OneCode { rule, code } => {
                                *rule == rust.position.rule && *code == rust.code
                            }
                        })
                    });
                    if !covered {
                        missing.push(format!(
                            "{input:?}:{}: Go {} is reported as {}/{}",
                            go.line, go.rule, rust.position.rule, rust.code
                        ));
                    }
                }
            }
        }
    }
    similar_asserts::assert_eq!(actual: missing, expected: Vec::<String>::new());
}
