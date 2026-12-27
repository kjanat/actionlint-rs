use std::collections::BTreeSet;
use std::fmt::Write;

use actionlint_compiled_plugin_components_for_tests::rshellcheck_plugin_component;
use actionlint_conformance_testing::go_comparison::CodedFindingPosition;
use actionlint_conformance_testing::go_comparison::ComparisonInputIdentifier;
use actionlint_conformance_testing::go_comparison::ComparisonPlugins;
use actionlint_conformance_testing::go_comparison::FindingDifferences;
use actionlint_conformance_testing::go_comparison::FindingPosition;
use actionlint_conformance_testing::go_comparison::GoComparisonError;
use actionlint_conformance_testing::go_comparison::ObservedInput;
use actionlint_conformance_testing::go_comparison::PluginComponentFile;
use actionlint_conformance_testing::go_comparison::RECORDED_GO_FINDINGS_FILE;
use actionlint_conformance_testing::go_comparison::RecordedGoFindings;
use actionlint_conformance_testing::go_comparison::RecordedGoInput;
use actionlint_conformance_testing::go_comparison::comparison_input_identifiers;
use actionlint_conformance_testing::go_comparison::conformance_crate_directory;
use actionlint_conformance_testing::go_comparison::observe_go_comparison_input;
use actionlint_conformance_testing::go_comparison::read_recorded_go_findings;
use actionlint_conformance_testing::go_comparison::repository_root;
use actionlint_conformance_testing::upstream_checkouts::PINNED_CHECKOUTS_BOOTSTRAP_INSTRUCTION;
use indoc::formatdoc;
use libtest_mimic::Arguments;
use libtest_mimic::Failed;
use libtest_mimic::Trial;

const EVERY_INPUT_HAS_A_RECORDING: &str = "every_comparison_input_has_a_go_recording";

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
    ComparisonPlugins::rshellcheck(PluginComponentFile {
        path: rshellcheck_plugin_component().path(),
        bytes: rshellcheck_plugin_component().bytes(),
    })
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

fn if_condition_position(line: u32, column: u32) -> FindingPosition {
    FindingPosition {
        file: None,
        line,
        column,
        rule: "if-cond".to_owned(),
    }
}

/// The differences where a run on GitHub contradicts Go.
///
/// Go says that whitespace at an end of a workflow `if` makes the condition true. GitHub skipped a
/// step under `${{ false }}` with such whitespace in runs 51732406199, 51735185057 and
/// 51735185138.
///
/// Go says that Windows has no `sh`. A step with `shell: sh` succeeded on a hosted Windows runner
/// in job 158079684208 of run 51182310311 of codecov/codecov-action.
fn differences_that_github_decided(input: &ComparisonInputIdentifier) -> FindingDifferences {
    const WHITESPACE_AROUND_A_FALSE_EXPRESSION: &str = "internal/development/tests/integration/workflow/testdata/err/if_cond_edge_cases_trailing_leading_chars.yaml";
    const WHITESPACE_AFTER_A_RUNTIME_EXPRESSION: &str = "internal/development/tests/integration/workflow/testdata/examples/if_cond_always_true.yaml";
    const SH_ON_WINDOWS: &str = "internal/development/tests/integration/workflow/testdata/examples/shell_name_validation.yaml";
    match input.as_str() {
        SH_ON_WINDOWS => FindingDifferences {
            only_go: vec![FindingPosition {
                file: None,
                line: 27,
                column: 16,
                rule: "shell-name".to_owned(),
            }],
            only_rust: Vec::new(),
        },
        WHITESPACE_AROUND_A_FALSE_EXPRESSION => FindingDifferences {
            only_go: [(8, 13), (11, 13), (13, 13)]
                .map(|(line, column)| if_condition_position(line, column))
                .to_vec(),
            only_rust: [(9, 11), (11, 14), (13, 15)]
                .map(|(line, column)| CodedFindingPosition {
                    position: if_condition_position(line, column),
                    code: "constant-false-condition".to_owned(),
                })
                .to_vec(),
        },
        WHITESPACE_AFTER_A_RUNTIME_EXPRESSION => FindingDifferences {
            only_go: [(19, 13), (23, 13)]
                .map(|(line, column)| if_condition_position(line, column))
                .to_vec(),
            only_rust: Vec::new(),
        },
        _ => FindingDifferences::default(),
    }
}

fn go_and_rust_differ_only_where_github_decided(
    assessment_date: &str,
    input: &RecordedGoInput,
) -> Result<(), Failed> {
    let observed = observed_input(assessment_date, input)?;
    let decided = differences_that_github_decided(&input.id);
    if observed.differences == decided {
        Ok(())
    } else if decided.is_empty() {
        Err(described_differences(&observed).into())
    } else {
        Err(formatdoc! {"
            {}
            differences that GitHub decided: {decided:#?}
        ", described_differences(&observed)}
        .into())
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

fn main() {
    let arguments = Arguments::from_args();
    let mut trials = vec![
        Trial::test(
            EVERY_INPUT_HAS_A_RECORDING,
            every_comparison_input_has_a_go_recording,
        )
        .with_ignored_flag(true),
    ];
    match recorded_go_findings() {
        Ok(recorded) => {
            let assessment_date = recorded.assessment_date;
            trials.extend(recorded.inputs.into_iter().map(|input| {
                let assessment_date = assessment_date.clone();
                Trial::test(input.id.as_str().to_owned(), move || {
                    go_and_rust_differ_only_where_github_decided(&assessment_date, &input)
                })
                .with_ignored_flag(true)
            }));
        }
        Err(failure) => trials.push(Trial::test(RECORDED_GO_FINDINGS_FILE, move || Err(failure))),
    }
    libtest_mimic::run(&arguments, trials).exit();
}
