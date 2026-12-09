use std::ops::Range;

use crate::literal_script_output::{
    LiteralStatements, LiteralStatementsEnd, RunnerFileWrite, literal_statements,
};
use crate::script_diagnostics::ShellDialect;
use crate::shell_variable_uses::ShellParseFailure;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RunnerFile {
    Output,
    Environment,
    State,
}

impl RunnerFile {
    pub const ALL: [Self; 3] = [Self::Output, Self::Environment, Self::State];

    pub fn variable_name(self) -> &'static str {
        match self {
            Self::Output => "GITHUB_OUTPUT",
            Self::Environment => "GITHUB_ENV",
            Self::State => "GITHUB_STATE",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerFileContents {
    pub file: RunnerFile,
    pub text: String,
    pub destination_byte_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerFileWrites {
    Literal(Vec<RunnerFileContents>),
    HoldsATemplate,
    HoldsAStatementOutsideTheLiteralForms,
}

pub fn literal_runner_file_writes(
    text: &str,
    dialect: ShellDialect,
) -> Result<RunnerFileWrites, ShellParseFailure> {
    Ok(match literal_statements(text, dialect)? {
        LiteralStatements::HoldsATemplate => RunnerFileWrites::HoldsATemplate,
        LiteralStatements::Evaluated {
            end: LiteralStatementsEnd::StatementOutsideTheLiteralForms,
            ..
        } => RunnerFileWrites::HoldsAStatementOutsideTheLiteralForms,
        LiteralStatements::Evaluated {
            statements,
            end: LiteralStatementsEnd::EndOfTheScript | LiteralStatementsEnd::Exit,
        } => {
            let writes: Vec<RunnerFileWrite> = statements
                .into_iter()
                .flat_map(|statement| statement.writes)
                .collect();
            RunnerFileWrites::Literal(final_contents(&writes))
        }
    })
}

fn final_contents(writes: &[RunnerFileWrite]) -> Vec<RunnerFileContents> {
    let mut contents: Vec<RunnerFileContents> = Vec::new();
    for write in writes {
        let existing = contents
            .iter_mut()
            .find(|contents| contents.file == write.file);
        match existing {
            Some(contents) if write.appends => contents.text.push_str(&write.text),
            Some(contents) => {
                contents.text.clone_from(&write.text);
                contents
                    .destination_byte_range
                    .clone_from(&write.destination_byte_range);
            }
            None => contents.push(RunnerFileContents {
                file: write.file,
                text: write.text.clone(),
                destination_byte_range: write.destination_byte_range.clone(),
            }),
        }
    }
    contents
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerFileRecordProblem {
    LineIsNeitherForm { line: String },
    DelimitedRecordWithEmptyNameOrDelimiter { line: String },
    DelimitedRecordWithoutItsDelimiter { name: String, delimiter: String },
}

/// The record format follows `EnvFileKeyValuePairs` of the runner. A Windows runner removes a
/// carriage return before a line feed, so contents count as invalid only when both readings fail.
///
/// - the record forms: [`FileCommandManager.cs`, lines 391 to 439][record-forms]
/// - carriage returns on Windows: [`FileCommandManager.cs`, line 483][windows-line-ends]
///
/// [record-forms]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/FileCommandManager.cs#L391-L439
/// [windows-line-ends]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/FileCommandManager.cs#L483
pub fn runner_file_record_problem(text: &str) -> Option<RunnerFileRecordProblem> {
    let unix = record_problem(text, false)?;
    record_problem(text, true)?;
    Some(unix)
}

fn record_problem(text: &str, removes_carriage_returns: bool) -> Option<RunnerFileRecordProblem> {
    let mut lines = text.split_inclusive('\n').map(|line| {
        let line = line.strip_suffix('\n').unwrap_or(line);
        if removes_carriage_returns {
            line.strip_suffix('\r').unwrap_or(line)
        } else {
            line
        }
    });
    while let Some(line) = lines.next() {
        if line.is_empty() {
            continue;
        }
        let equals = line.find('=');
        let delimited = line.find("<<");
        match (equals, delimited) {
            (Some(equals), Some(delimited)) if equals < delimited => {}
            (Some(_), None) => {}
            (Some(_) | None, Some(delimited)) => {
                let name = &line[..delimited];
                let delimiter = &line[delimited + 2..];
                if name.is_empty() || delimiter.is_empty() {
                    return Some(
                        RunnerFileRecordProblem::DelimitedRecordWithEmptyNameOrDelimiter {
                            line: line.to_owned(),
                        },
                    );
                }
                if !lines.any(|value| value == delimiter) {
                    return Some(
                        RunnerFileRecordProblem::DelimitedRecordWithoutItsDelimiter {
                            name: name.to_owned(),
                            delimiter: delimiter.to_owned(),
                        },
                    );
                }
            }
            (None, None) => {
                return Some(RunnerFileRecordProblem::LineIsNeitherForm {
                    line: line.to_owned(),
                });
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::*;

    fn writes_of(text: &str) -> RunnerFileWrites {
        literal_runner_file_writes(text, ShellDialect::Bash).unwrap()
    }

    fn contents(
        file: RunnerFile,
        text: &str,
        destination_byte_range: Range<usize>,
    ) -> RunnerFileContents {
        RunnerFileContents {
            file,
            text: text.to_owned(),
            destination_byte_range,
        }
    }

    #[test]
    fn literal_commands_write_their_text_to_the_runner_files() {
        let script = indoc! {r#"
            echo 'name=a' >> "$GITHUB_OUTPUT"
            printf '%s\n' 'b=1' 'c=2' >> "$GITHUB_OUTPUT"
            { echo x=1; printf 'y=2\n'; } > "${GITHUB_ENV}"
            cat <<'EOF' | tee -a "$GITHUB_STATE"
            s=$literal
            EOF
            true
        "#};
        let output = script.find("\"$GITHUB_OUTPUT\"").unwrap();
        let environment = script.find("\"${GITHUB_ENV}\"").unwrap();
        let state = script.find("\"$GITHUB_STATE\"").unwrap();
        assert_eq!(
            writes_of(script),
            RunnerFileWrites::Literal(vec![
                contents(
                    RunnerFile::Output,
                    indoc! {r#"
                        name=a
                        b=1
                        c=2
                    "#},
                    output..output + 16
                ),
                contents(
                    RunnerFile::Environment,
                    indoc! {r#"
                        x=1
                        y=2
                    "#},
                    environment..environment + 15
                ),
                contents(RunnerFile::State, "s=$literal\n", state..state + 15),
            ])
        );
    }

    #[test]
    fn a_truncating_write_starts_the_final_contents() {
        let script = indoc! {r#"
            echo 'first=1' >> "$GITHUB_OUTPUT"
            echo 'second=2' > "$GITHUB_OUTPUT"
            echo 'third=3' | tee -a "$GITHUB_OUTPUT"
        "#};
        let second = script.find("2' > ").unwrap() + 5;
        assert_eq!(
            writes_of(script),
            RunnerFileWrites::Literal(vec![contents(
                RunnerFile::Output,
                indoc! {r#"
                    second=2
                    third=3
                "#},
                second..second + 16
            )])
        );
    }

    #[test]
    fn set_options_and_exit_keep_the_writes_literal() {
        let script = indoc! {r#"
            set -eu -o pipefail
            echo 'a=1' >> "$GITHUB_OUTPUT"
            exit 0
            echo 'unreached' >> "$GITHUB_OUTPUT"
        "#};
        let output = script.find("\"$GITHUB_OUTPUT\"").unwrap();
        assert_eq!(
            writes_of(script),
            RunnerFileWrites::Literal(vec![contents(
                RunnerFile::Output,
                "a=1\n",
                output..output + 16
            )])
        );
    }

    #[test]
    fn expansions_unknown_commands_and_templates_end_the_literal_forms() {
        for script in [
            indoc! {r#"
                make
                echo a=1 >> "$GITHUB_OUTPUT"
            "#},
            "echo \"a=$b\" >> \"$GITHUB_OUTPUT\"\n",
            "echo -n a=1 >> \"$GITHUB_OUTPUT\"\n",
            "echo 'a\\n' >> \"$GITHUB_OUTPUT\"\n",
            "echo a=1 >> $GITHUB_OUTPUT\n",
            indoc! {r#"
                cat <<EOF >> "$GITHUB_OUTPUT"
                a=$b
                EOF
            "#},
            indoc! {"
                cat <<-EOF >> \"$GITHUB_OUTPUT\"
                \ta=1
                EOF
            "},
            "printf '%d' 1 >> \"$GITHUB_OUTPUT\"\n",
            "a=1 echo b >> \"$GITHUB_OUTPUT\"\n",
            "tee \"$GITHUB_OUTPUT\"\n",
            "echo a=1 2>> \"$GITHUB_OUTPUT\"\n",
            "{ echo a=1 >> \"$GITHUB_ENV\"; } >> \"$GITHUB_OUTPUT\"\n",
            "echo a | tee \"$GITHUB_ENV\" | tee \"$GITHUB_OUTPUT\"\n",
            "echo a > \"$GITHUB_OUTPUT\" > \"$GITHUB_ENV\"\n",
            "echo a=1 >> \"$GITHUB_OUTPUT\" &\n",
            ": ok\n",
        ] {
            assert_eq!(
                writes_of(script),
                RunnerFileWrites::HoldsAStatementOutsideTheLiteralForms,
                "{script:?}"
            );
        }
        assert_eq!(
            writes_of("echo '${{ inputs.a }}' >> \"$GITHUB_OUTPUT\"\n"),
            RunnerFileWrites::HoldsATemplate
        );
        assert_eq!(writes_of("echo a\n"), RunnerFileWrites::Literal(Vec::new()));
        assert!(literal_runner_file_writes("echo \"a\n", ShellDialect::Sh).is_err());
    }

    #[test]
    fn each_word_redirection_and_command_outside_the_literal_forms_ends_them() {
        for script in [
            "true && echo a=1 >> \"$GITHUB_OUTPUT\"\n",
            "cat a >> \"$GITHUB_OUTPUT\"\n",
            "cat >> \"$GITHUB_OUTPUT\"\n",
            "echo a=1 < input >> \"$GITHUB_OUTPUT\"\n",
            "echo a=1 >&2\n",
            "tee \"$GITHUB_OUTPUT\" other\n",
            "echo ~/a=1 >> \"$GITHUB_OUTPUT\"\n",
            "echo a=* >> \"$GITHUB_OUTPUT\"\n",
            "echo \"a=\\1\" >> \"$GITHUB_OUTPUT\"\n",
            "echo \"a=$(date)\" >> \"$GITHUB_OUTPUT\"\n",
            "echo a=1 >> \"$GITHUB_OUTPUT$x\"\n",
            "echo a=1 >> \"x$GITHUB_OUTPUT\"\n",
            "echo a=1 >> \"${GITHUB_OUTPUT:-x}\"\n",
            "echo a=1 >> \"$OTHER_FILE\"\n",
            "echo a=1 >> 'GITHUB_OUTPUT'\n",
            indoc! {r#"
                { echo a; } <<'EOF' >> "$GITHUB_OUTPUT"
                x
                EOF
            "#},
            indoc! {r#"
                cat 3<<'EOF' >> "$GITHUB_OUTPUT"
                x
                EOF
            "#},
        ] {
            assert_eq!(
                writes_of(script),
                RunnerFileWrites::HoldsAStatementOutsideTheLiteralForms,
                "{script:?}"
            );
        }
        let output = |text: &str, start: usize| {
            RunnerFileWrites::Literal(vec![contents(RunnerFile::Output, text, start..start + 16)])
        };
        assert_eq!(writes_of("echo >> \"$GITHUB_OUTPUT\"\n"), output("\n", 8));
        assert_eq!(
            writes_of("echo a=1 | tee -a >> \"$GITHUB_OUTPUT\"\n"),
            output("a=1\n", 21)
        );
        assert_eq!(
            writes_of("echo \"a=\"'1' >> \"$GITHUB_OUTPUT\"\n"),
            output("a=1\n", 16)
        );
    }

    #[test]
    fn records_follow_the_runner_format() {
        assert_eq!(
            runner_file_record_problem(indoc! {"
                a=1

                b<<EOF
                x
                EOF
                =empty
                a<<b=c
                b=c
            "}),
            None
        );
        assert_eq!(
            runner_file_record_problem("available\n"),
            Some(RunnerFileRecordProblem::LineIsNeitherForm {
                line: "available".to_owned()
            })
        );
        for line in ["name<<", "<<EOF"] {
            assert_eq!(
                runner_file_record_problem(&format!("{line}\n")),
                Some(
                    RunnerFileRecordProblem::DelimitedRecordWithEmptyNameOrDelimiter {
                        line: line.to_owned()
                    }
                )
            );
        }
        assert_eq!(
            runner_file_record_problem(indoc! {"
                name<<EOF
                value
            "}),
            Some(
                RunnerFileRecordProblem::DelimitedRecordWithoutItsDelimiter {
                    name: "name".to_owned(),
                    delimiter: "EOF".to_owned()
                }
            )
        );
        assert_eq!(
            runner_file_record_problem(concat!("name<<EOF\r\n", "value\r\n", "EOF\r\n")),
            None
        );
    }
}
