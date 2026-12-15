use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::Path;

use actionlint_conformance_testing::go_comparison::{
    ComparisonInputIdentifier, ComparisonPlugins, FindingPosition, GoComparisonError,
    ObservedInput, RECORDED_GO_FINDINGS_FILE, RecordedGoFindings, RecordedGoInput,
    comparison_input_identifiers, conformance_crate_directory, observe_go_comparison_input,
    read_recorded_go_findings, repository_root,
};
use actionlint_conformance_testing::upstream_checkouts::PINNED_CHECKOUTS_BOOTSTRAP_INSTRUCTION;
use actionlint_suppression_policy::{CorrespondingCheck, go_rule_correspondence};
use indoc::formatdoc;
use libtest_mimic::{Arguments, Failed, Trial};

const EVERY_INPUT_HAS_A_RECORDING: &str = "every_comparison_input_has_a_go_recording";
const EVERY_SHARED_POSITION_HAS_A_CORRESPONDENCE: &str =
    "every_finding_both_report_at_one_position_under_another_rule_has_a_go_rule_correspondence";

fn comparison_failure(error: &GoComparisonError) -> Failed {
    format!(
        "{error:?}. {PINNED_CHECKOUTS_BOOTSTRAP_INSTRUCTION}, run `mise run plugins`, and run `mise run record:go-findings` after a pin or fixture change"
    )
    .into()
}

fn recorded_go_findings() -> Result<RecordedGoFindings, Failed> {
    read_recorded_go_findings(&conformance_crate_directory().join(RECORDED_GO_FINDINGS_FILE))
        .map_err(|error| format!("{RECORDED_GO_FINDINGS_FILE}: {error:?}").into())
}

fn comparison_plugins() -> ComparisonPlugins {
    ComparisonPlugins::rshellcheck(
        &Path::new(env!("CARGO_TARGET_TMPDIR")).join("../wasm32-wasip2/release"),
    )
}

fn observed_input(assessment_date: &str, input: &RecordedGoInput) -> Result<ObservedInput, Failed> {
    observe_go_comparison_input(
        &repository_root(),
        assessment_date,
        input,
        &comparison_plugins(),
    )
    .map_err(|error| comparison_failure(&error))
}

fn position_text(position: &FindingPosition) -> String {
    let place = format!("{}:{}", position.line, position.column);
    match &position.file {
        Some(file) => format!("{file}:{place} {}", position.rule),
        None => format!("{place} {}", position.rule),
    }
}

fn described_differences(observed: &ObservedInput) -> String {
    let mut description = String::new();
    for position in &observed.differences.only_go {
        let message = observed
            .go_findings
            .iter()
            .find(|finding| finding.position() == *position)
            .map_or("", |finding| finding.message.as_str());
        writeln!(
            description,
            "only Go   {}: {message}",
            position_text(position)
        )
        .unwrap();
    }
    for coded in &observed.differences.only_rust {
        let message = observed
            .rust_findings
            .iter()
            .find(|finding| finding.position == coded.position && finding.code == coded.code)
            .map_or("", |finding| finding.message.as_str());
        writeln!(
            description,
            "only Rust {}/{}: {message}",
            position_text(&coded.position),
            coded.code
        )
        .unwrap();
    }
    description
}

fn go_and_rust_agree_on(assessment_date: &str, input: &RecordedGoInput) -> Result<(), Failed> {
    let observed = observed_input(assessment_date, input)?;
    if observed.differences.is_empty() {
        Ok(())
    } else {
        Err(described_differences(&observed).into())
    }
}

fn every_comparison_input_has_a_go_recording() -> Result<(), Failed> {
    let inputs = comparison_input_identifiers(&repository_root())
        .map_err(|error| format!("{error:?}. {PINNED_CHECKOUTS_BOOTSTRAP_INSTRUCTION}"))?;
    let recorded: BTreeSet<ComparisonInputIdentifier> = recorded_go_findings()?
        .inputs
        .into_iter()
        .map(|input| input.id)
        .collect();
    let without_recording: Vec<&ComparisonInputIdentifier> = inputs.difference(&recorded).collect();
    let without_input: Vec<&ComparisonInputIdentifier> = recorded.difference(&inputs).collect();
    if without_recording.is_empty() && without_input.is_empty() {
        Ok(())
    } else {
        Err(formatdoc! {"
            run `mise run record:go-findings`.
            inputs without a recording: {without_recording:#?}
            recordings without an input: {without_input:#?}
        "}
        .into())
    }
}

fn every_finding_both_report_at_one_position_under_another_rule_has_a_go_rule_correspondence()
-> Result<(), Failed> {
    let recorded = recorded_go_findings()?;
    let mut missing = Vec::new();
    for input in recorded
        .inputs
        .iter()
        .filter(|input| !input.findings.is_empty())
    {
        let observed = observed_input(&recorded.assessment_date, input)?;
        for go in &observed.differences.only_go {
            for rust in observed.differences.only_rust.iter().filter(|rust| {
                rust.position.file == go.file
                    && rust.position.line == go.line
                    && rust.position.column == go.column
            }) {
                let checks = go_rule_correspondence(&go.rule)
                    .map(|correspondence| correspondence.checks)
                    .unwrap_or_default();
                let covered = checks.iter().any(|check| match check {
                    CorrespondingCheck::WholeRule { rule } => *rule == rust.position.rule,
                    CorrespondingCheck::OneCode { rule, code } => {
                        *rule == rust.position.rule && *code == rust.code
                    }
                });
                if !covered {
                    let listed: Vec<String> = checks.iter().map(|check| check.text()).collect();
                    missing.push(format!(
                        "{}:{}:{}: Go reports {} and Rust reports {}/{}, and the correspondence of {} lists {listed:?}",
                        input.id.as_str(),
                        go.line,
                        go.column,
                        go.rule,
                        rust.position.rule,
                        rust.code,
                        go.rule
                    ));
                }
            }
        }
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(missing.join("\n").into())
    }
}

fn main() {
    let arguments = Arguments::from_args();
    let mut trials = vec![
        Trial::test(
            EVERY_INPUT_HAS_A_RECORDING,
            every_comparison_input_has_a_go_recording,
        )
        .with_ignored_flag(true),
        Trial::test(
            EVERY_SHARED_POSITION_HAS_A_CORRESPONDENCE,
            every_finding_both_report_at_one_position_under_another_rule_has_a_go_rule_correspondence,
        )
        .with_ignored_flag(true),
    ];
    match recorded_go_findings() {
        Ok(recorded) => {
            let assessment_date = recorded.assessment_date;
            trials.extend(recorded.inputs.into_iter().map(|input| {
                let assessment_date = assessment_date.clone();
                Trial::test(input.id.as_str().to_owned(), move || {
                    go_and_rust_agree_on(&assessment_date, &input)
                })
                .with_ignored_flag(true)
            }));
        }
        Err(failure) => trials.push(Trial::test(RECORDED_GO_FINDINGS_FILE, move || Err(failure))),
    }
    libtest_mimic::run(&arguments, trials).exit();
}
