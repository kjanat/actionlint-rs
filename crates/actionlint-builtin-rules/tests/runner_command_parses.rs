use actionlint_builtin_rules::workflow_command_lines::WorkflowCommandLineProblem;
use actionlint_builtin_rules::workflow_command_lines::WorkflowCommandReader;
use serde_json::Value;

/// The runner's `ActionCommand.TryParseV2` read each line of this capture, and the capture
/// records whether it parsed a command.
///
/// - the capture: [`runner-reference.jsonl`][capture]
/// - the driver and how to repeat it: [`README.md`][readme]
///
/// [capture]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/conformance/scripts/testdata/runner-reference.jsonl
/// [readme]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/conformance/scripts/README.md
const RUNNER_COMMAND_PARSES: &str = include_str!("testdata/runner-command-parses.jsonl");

fn records(capture: &str) -> Vec<Value> {
    capture
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn text_field<'record>(record: &'record Value, field: &str) -> &'record str {
    record[field].as_str().unwrap()
}

#[test]
fn a_line_the_runner_parses_is_no_problem_and_the_malformed_lines_are() {
    let unclosed = |name: &str| {
        Some(WorkflowCommandLineProblem::CommandWithoutClosingSeparator {
            name: name.to_owned(),
        })
    };
    let read: Vec<(String, bool, Option<WorkflowCommandLineProblem>)> =
        records(RUNNER_COMMAND_PARSES)
            .iter()
            .map(|record| {
                let input = text_field(record, "input");
                (
                    input.to_owned(),
                    record["parsed"].as_bool().unwrap(),
                    WorkflowCommandReader::default().read_line(input),
                )
            })
            .collect();
    let expected = [
        ("::notice:Up to date", false, unclosed("notice")),
        ("::error:msg", false, unclosed("error")),
        ("::warning single-colon", false, unclosed("warning")),
        ("::group unterminated", false, unclosed("group")),
        (
            "::notic::msg",
            false,
            Some(WorkflowCommandLineProblem::UnknownCommand {
                name: "notic".to_owned(),
            }),
        ),
        ("::notice::Up to date", true, None),
        ("::NOTICE::ok", true, None),
        ("  ::warning file=a,line=2::msg", true, None),
        ("[System.IO.Path]::GetTempPath()", false, None),
        ("example ::notic::msg", false, None),
        ("::debug ignored-property::ok", true, None),
        ("::add-matcher::matcher.json", true, None),
    ];
    similar_asserts::assert_eq!(
        actual: read,
        expected: expected
            .into_iter()
            .map(|(input, parsed, problem)| (input.to_owned(), parsed, problem))
            .collect::<Vec<_>>()
    );
}
