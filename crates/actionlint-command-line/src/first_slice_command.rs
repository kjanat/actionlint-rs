use std::fs;
use std::io::{self, Read};

use actionlint::lint_text;
use fujo::{Command, arg, flag};

use crate::operational_failure::operational_failure;

const STANDARD_INPUT_ARGUMENT: &str = "-";
const STANDARD_INPUT_DEFAULT_NAME: &str = "workflow.yaml";

pub fn first_slice_command() -> Command {
    let input = arg::string("input").describe("Workflow file to lint, or - for standard input");
    let format = flag::enumeration("format", ["json"]).describe("Report format: json");
    let standard_input_name = flag::string("stdin-filename")
        .non_empty()
        .describe("File name for diagnostics of standard input");
    Command::new("first-slice-lint-text")
        .describe(
            "Lint one workflow with the expression-only first slice and print its JSON result",
        )
        .hidden()
        .inputs((input, format, standard_input_name))
        .action(|context, (input, _format, standard_input_name), ()| {
            let reads_standard_input = input == STANDARD_INPUT_ARGUMENT;
            if !reads_standard_input && standard_input_name.is_some() {
                return Err(operational_failure(
                    "STANDARD_INPUT_NAME_WITHOUT_STANDARD_INPUT",
                    "--stdin-filename only applies to standard input (-)",
                ));
            }
            let source = if reads_standard_input {
                let mut source = String::new();
                io::stdin()
                    .read_to_string(&mut source)
                    .map_err(|error| operational_failure("STANDARD_INPUT_UNREADABLE", error))?;
                source
            } else {
                fs::read_to_string(input).map_err(|error| {
                    operational_failure("INPUT_UNREADABLE", format!("{input}: {error}"))
                })?
            };
            let label = match (reads_standard_input, standard_input_name) {
                (true, Some(name)) => name.as_str(),
                (true, None) => STANDARD_INPUT_DEFAULT_NAME,
                (false, _) => input.as_str(),
            };
            let result = lint_text(&source, label);
            context.out.json(&result)?;
            context
                .out
                .set_exit_code(i32::from(!result.diagnostics.is_empty()));
            Ok(())
        })
}
