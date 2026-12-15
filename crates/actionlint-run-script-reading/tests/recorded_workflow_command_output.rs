use actionlint_run_script_reading::{
    ScriptReaderLanguage, WorkflowCommandLineProblem, WorkflowCommandReader, WrittenText,
    literal_standard_output_lines, read_script,
};
use actionlint_shell_command_analysis::ShellDialect;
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

/// Bash 5.3 ran each script of this capture with the runner's Bash options, and the capture
/// records its standard output and the number of malformed command lines in it.
///
/// - the capture: [`reference.jsonl`][capture]
/// - the environment and how to repeat it: [`README.md`][readme]
///
/// [capture]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/conformance/scripts/testdata/stdout-stream/reference.jsonl
/// [readme]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/development/tests/conformance/scripts/testdata/stdout-stream/README.md
const BASH_STANDARD_OUTPUT: &str = include_str!("testdata/bash-standard-output.jsonl");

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

fn recorded_lines(standard_output: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut characters = standard_output.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\r' | '\n' => {
                if character == '\r' && characters.peek() == Some(&'\n') {
                    characters.next();
                }
                lines.push(std::mem::take(&mut line));
            }
            other => line.push(other),
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

#[test]
fn the_heuristic_literal_output_is_a_prefix_of_the_recorded_output_and_finds_its_problems() {
    let mut outputs_that_differ_from_the_recording = Vec::new();
    let mut finding_counts_that_differ_from_the_recording = Vec::new();
    let mut fewer_findings_than_recorded = Vec::new();
    for record in records(BASH_STANDARD_OUTPUT) {
        let name = text_field(&record, "name");
        let recorded = recorded_lines(text_field(&record, "stdout"));
        let recorded_findings = record["findings"].as_u64().unwrap();
        let writes = read_script(
            text_field(&record, "script"),
            ScriptReaderLanguage::PosixShell(ShellDialect::Bash),
        )
        .standard_output;
        let stops_at_unknown_output = writes
            .iter()
            .any(|write| write.text == WrittenText::Unknown);
        let modeled: Vec<String> = literal_standard_output_lines(&writes)
            .into_iter()
            .map(|line| line.text)
            .collect();
        let recorded_part: Vec<String> = if stops_at_unknown_output {
            recorded.iter().take(modeled.len()).cloned().collect()
        } else {
            recorded.clone()
        };
        if recorded_part != modeled {
            outputs_that_differ_from_the_recording.push((
                name.to_owned(),
                modeled.clone(),
                recorded,
            ));
        }
        let mut reader = WorkflowCommandReader::default();
        let findings = u64::try_from(
            modeled
                .iter()
                .filter_map(|line| reader.read_line(line))
                .count(),
        )
        .unwrap();
        let counts_agree = if stops_at_unknown_output {
            findings <= recorded_findings
        } else {
            findings == recorded_findings
        };
        if !counts_agree {
            finding_counts_that_differ_from_the_recording.push((
                name.to_owned(),
                findings,
                recorded_findings,
            ));
        } else if findings < recorded_findings {
            fewer_findings_than_recorded.push(name.to_owned());
        }
    }
    similar_asserts::assert_eq!(actual: outputs_that_differ_from_the_recording, expected: []);
    similar_asserts::assert_eq!(
        actual: finding_counts_that_differ_from_the_recording,
        expected: []
    );
    similar_asserts::assert_eq!(
        actual: fewer_findings_than_recorded,
        expected: [
            "disabled errexit",
            "invocation disabled errexit",
            "ignored group",
            "negated group",
            "condition list",
            "partial final line",
            "last substitution succeeds",
        ]
    );
}
