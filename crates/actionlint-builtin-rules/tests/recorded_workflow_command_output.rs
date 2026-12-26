use actionlint_builtin_rules::workflow_command_lines::WorkflowCommandReader;
use actionlint_project_model::step_shells::ShellDialect;
use actionlint_run_script_reading::ScriptReaderLanguage;
use actionlint_run_script_reading::WrittenText;
use actionlint_run_script_reading::literal_standard_output_lines;
use actionlint_run_script_reading::read_script;
use serde_json::Value;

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
