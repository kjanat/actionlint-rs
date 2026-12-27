use crate::scripts::reading::RunnerFile;
use crate::scripts::reading::RunnerFileWrite;
use crate::scripts::reading::RunnerFileWriteMode;
use std::ops::Range;

use crate::scripts::reading::WrittenLiteral;
use crate::scripts::reading::WrittenText;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerFileRecordProblem {
    LineIsNeitherForm { line: String },
    DelimitedRecordWithEmptyNameOrDelimiter { line: String },
    DelimitedRecordWithoutItsDelimiter { name: String, delimiter: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerFileLineEnds {
    LineFeedOfALinuxOrMacOsRunner,
    CarriageReturnAndLineFeedOfAWindowsRunner,
    EitherRunner,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Record {
    name: String,
    value: String,
    line_start: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextEnd {
    EndOfFile,
    MoreTextFollows,
}

/// The record format follows `EnvFileKeyValuePairs` of the runner. A Windows runner removes a
/// carriage return before a line feed and keeps one at the end of the file.
///
/// - the record forms: [`FileCommandManager.cs`, lines 391 to 439][record-forms]
/// - line ends: [`FileCommandManager.cs`, lines 473 to 494][line-ends]
///
/// [record-forms]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/FileCommandManager.cs#L391-L439
/// [line-ends]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/FileCommandManager.cs#L473-L494
fn records_of(
    text: &str,
    removes_carriage_returns: bool,
    end: TextEnd,
) -> Result<Vec<Record>, RunnerFileRecordProblem> {
    let complete_text = match end {
        TextEnd::EndOfFile => text,
        TextEnd::MoreTextFollows => &text[..text.rfind('\n').map_or(0, |line_feed| line_feed + 1)],
    };
    let mut lines = complete_text.split_inclusive('\n').scan(0, |offset, line| {
        let start = *offset;
        *offset += line.len();
        let line = match line.strip_suffix('\n') {
            Some(line) if removes_carriage_returns => line.strip_suffix('\r').unwrap_or(line),
            Some(line) => line,
            None => line,
        };
        Some((start, line))
    });
    let mut records = Vec::new();
    while let Some((line_start, line)) = lines.next() {
        if line.is_empty() {
            continue;
        }
        let equals = line.find('=');
        let delimited = line.find("<<");
        match (equals, delimited) {
            (Some(equals), Some(delimited)) if equals < delimited => records.push(Record {
                name: line[..equals].to_owned(),
                value: line[equals + 1..].to_owned(),
                line_start,
            }),
            (Some(equals), None) => records.push(Record {
                name: line[..equals].to_owned(),
                value: line[equals + 1..].to_owned(),
                line_start,
            }),
            (Some(_) | None, Some(delimited)) => {
                let name = &line[..delimited];
                let delimiter = &line[delimited + 2..];
                if name.is_empty() || delimiter.is_empty() {
                    return Err(
                        RunnerFileRecordProblem::DelimitedRecordWithEmptyNameOrDelimiter {
                            line: line.to_owned(),
                        },
                    );
                }
                let mut value_lines = Vec::new();
                loop {
                    match lines.next() {
                        Some((_, value_line)) if value_line == delimiter => break,
                        Some((_, value_line)) => value_lines.push(value_line),
                        None if end == TextEnd::MoreTextFollows => break,
                        None => {
                            return Err(
                                RunnerFileRecordProblem::DelimitedRecordWithoutItsDelimiter {
                                    name: name.to_owned(),
                                    delimiter: delimiter.to_owned(),
                                },
                            );
                        }
                    }
                }
                records.push(Record {
                    name: name.to_owned(),
                    value: value_lines.join("\n"),
                    line_start,
                });
            }
            (None, None) => {
                return Err(RunnerFileRecordProblem::LineIsNeitherForm {
                    line: line.to_owned(),
                });
            }
        }
    }
    Ok(records)
}

/// When the runner is unknown, contents count as invalid only when both readings fail.
pub fn runner_file_record_problem(
    text: &str,
    line_ends: RunnerFileLineEnds,
) -> Option<RunnerFileRecordProblem> {
    let problem = |removes_carriage_returns| {
        records_of(text, removes_carriage_returns, TextEnd::EndOfFile).err()
    };
    match line_ends {
        RunnerFileLineEnds::LineFeedOfALinuxOrMacOsRunner => problem(false),
        RunnerFileLineEnds::CarriageReturnAndLineFeedOfAWindowsRunner => problem(true),
        RunnerFileLineEnds::EitherRunner => {
            let linux_or_mac_os = problem(false)?;
            problem(true)?;
            Some(linux_or_mac_os)
        }
    }
}

/// The name and value of each record, in file order, as a Linux or macOS runner reads them, or
/// `None` when a record is malformed. A delimited value joins its lines with line feeds.
pub fn runner_file_record_values(text: &str) -> Option<Vec<(String, String)>> {
    records_of(text, false, TextEnd::EndOfFile)
        .ok()
        .map(|records| {
            records
                .into_iter()
                .map(|record| (record.name, record.value))
                .collect()
        })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerFileRecord {
    pub name: String,
    pub starting_write: usize,
    pub name_in_script: Option<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerFileRecordsCompleteness {
    KnowsEveryWrite,
    TextUnknownUntilRunTimeFollows,
    Malformed(RunnerFileRecordProblem),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerFileRecords {
    pub records: Vec<RunnerFileRecord>,
    pub completeness: RunnerFileRecordsCompleteness,
}

pub fn parse_runner_file_writes(
    file: RunnerFile,
    writes: &[RunnerFileWrite],
    line_ends: RunnerFileLineEnds,
) -> RunnerFileRecords {
    let mut text = WrittenLiteral::default();
    let mut starts_of_writes: Vec<(usize, usize)> = Vec::new();
    let mut unknown_text_follows = false;
    for (position, write) in writes.iter().enumerate() {
        if write.file != file {
            continue;
        }
        if write.mode == RunnerFileWriteMode::Truncate {
            text = WrittenLiteral::default();
            starts_of_writes.clear();
            unknown_text_follows = false;
        }
        if unknown_text_follows {
            continue;
        }
        match &write.text {
            WrittenText::Literal(written) => {
                starts_of_writes.push((text.len(), position));
                text.push(written);
            }
            WrittenText::Unknown => unknown_text_follows = true,
        }
    }
    let end = if unknown_text_follows {
        TextEnd::MoreTextFollows
    } else {
        TextEnd::EndOfFile
    };
    let write_at = |offset: usize| {
        let after = starts_of_writes.partition_point(|(start, _)| *start <= offset);
        starts_of_writes
            .get(after.saturating_sub(1))
            .map_or(0, |(_, position)| *position)
    };
    let read = |removes_carriage_returns| records_of(&text, removes_carriage_returns, end);
    let read = match line_ends {
        RunnerFileLineEnds::LineFeedOfALinuxOrMacOsRunner => read(false),
        RunnerFileLineEnds::CarriageReturnAndLineFeedOfAWindowsRunner => read(true),
        RunnerFileLineEnds::EitherRunner => read(false).or_else(|_| read(true)),
    };
    match read {
        Ok(records) => RunnerFileRecords {
            records: records
                .into_iter()
                .map(|record| RunnerFileRecord {
                    starting_write: write_at(record.line_start),
                    name_in_script: text
                        .script_range_of(record.line_start..record.line_start + record.name.len()),
                    name: record.name,
                })
                .collect(),
            completeness: match end {
                TextEnd::EndOfFile => RunnerFileRecordsCompleteness::KnowsEveryWrite,
                TextEnd::MoreTextFollows => {
                    RunnerFileRecordsCompleteness::TextUnknownUntilRunTimeFollows
                }
            },
        },
        Err(problem) => RunnerFileRecords {
            records: Vec::new(),
            completeness: RunnerFileRecordsCompleteness::Malformed(problem),
        },
    }
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::*;

    fn runner_file_record_problem_on_either_runner(text: &str) -> Option<RunnerFileRecordProblem> {
        runner_file_record_problem(text, RunnerFileLineEnds::EitherRunner)
    }

    #[test]
    fn records_follow_runner_format() {
        similar_asserts::assert_eq!(
            actual: runner_file_record_problem_on_either_runner(indoc! {"
                a=1

                b<<EOF
                x
                EOF
                =empty
                a<<b=c
                b=c
            "}),
            expected: None
        );
        similar_asserts::assert_eq!(
            actual: runner_file_record_problem_on_either_runner("available\n"),
            expected: Some(RunnerFileRecordProblem::LineIsNeitherForm {
                line: "available".to_owned()
            })
        );
        for line in ["name<<", "<<EOF"] {
            similar_asserts::assert_eq!(
                actual: runner_file_record_problem_on_either_runner(&format!("{line}\n")),
                expected: Some(
                    RunnerFileRecordProblem::DelimitedRecordWithEmptyNameOrDelimiter {
                        line: line.to_owned()
                    }
                )
            );
        }
        similar_asserts::assert_eq!(
            actual: runner_file_record_problem_on_either_runner(indoc! {"
                name<<EOF
                value
            "}),
            expected: Some(
                RunnerFileRecordProblem::DelimitedRecordWithoutItsDelimiter {
                    name: "name".to_owned(),
                    delimiter: "EOF".to_owned()
                }
            )
        );
        similar_asserts::assert_eq!(
            actual: runner_file_record_problem_on_either_runner(concat!("name<<EOF\r\n", "value\r\n", "EOF\r\n")),
            expected: None
        );
    }

    #[test]
    fn record_values_keep_file_order_and_join_delimited_lines() {
        let owned = |records: &[(&str, &str)]| {
            records
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect::<Vec<_>>()
        };
        similar_asserts::assert_eq!(
            actual: runner_file_record_values(indoc! {"
                a=1

                b<<EOF
                x
                y
                EOF
                a<<b=c
                b=c
            "}),
            expected: Some(owned(&[("a", "1"), ("b", "x\ny"), ("a", "")]))
        );
        for malformed in ["available\n", "name<<\n", "name<<EOF\n"] {
            similar_asserts::assert_eq!(actual: runner_file_record_values(malformed), expected: None);
        }
    }

    #[test]
    fn a_carriage_return_ends_a_line_only_before_a_line_feed_on_a_windows_runner() {
        let without_its_delimiter = Some(
            RunnerFileRecordProblem::DelimitedRecordWithoutItsDelimiter {
                name: "name".to_owned(),
                delimiter: "EOF".to_owned(),
            },
        );
        let crlf_delimiter = concat!("name<<EOF\n", "EOF\r\n");
        similar_asserts::assert_eq!(
            actual: [
                RunnerFileLineEnds::LineFeedOfALinuxOrMacOsRunner,
                RunnerFileLineEnds::CarriageReturnAndLineFeedOfAWindowsRunner,
                RunnerFileLineEnds::EitherRunner,
            ]
            .map(|line_ends| runner_file_record_problem(crlf_delimiter, line_ends)),
            expected: [without_its_delimiter.clone(), None, None],
        );
        similar_asserts::assert_eq!(
            actual: runner_file_record_problem(
                concat!("name<<EOF\n", "EOF\r"),
                RunnerFileLineEnds::CarriageReturnAndLineFeedOfAWindowsRunner,
            ),
            expected: without_its_delimiter,
        );
    }

    fn write(file: RunnerFile, mode: RunnerFileWriteMode, text: Option<&str>) -> RunnerFileWrite {
        RunnerFileWrite {
            file,
            mode,
            text: text.map_or(WrittenText::Unknown, |text| {
                WrittenText::Literal(WrittenLiteral::decoded(text))
            }),
            destination_byte_range: 0..0,
        }
    }

    #[test]
    fn record_names_point_into_the_script_that_writes_them() {
        use crate::scripts::ScriptReaderLanguage;
        use crate::scripts::read_script;
        use crate::shells::ShellDialect;
        let names_in = |script: &str, language| {
            let reading = read_script(script, language);
            parse_runner_file_writes(
                RunnerFile::Output,
                &reading.runner_file_writes,
                RunnerFileLineEnds::LineFeedOfALinuxOrMacOsRunner,
            )
            .records
            .into_iter()
            .map(|record| {
                (
                    record.name,
                    record.name_in_script.map(|range| script[range].to_owned()),
                )
            })
            .collect::<Vec<_>>()
        };
        let bash = ScriptReaderLanguage::PosixShell(ShellDialect::Bash);
        similar_asserts::assert_eq!(
            actual: [
                names_in("printf 'first=1\\nsecond=%s\\n' 2 >> \"$GITHUB_OUTPUT\"\n", bash),
                names_in("echo -e \"escaped=1\\tx\" >> \"$GITHUB_OUTPUT\"\n", bash),
                names_in(
                    "import os\nopen(os.environ['GITHUB_OUTPUT'], 'a').write('lang=py\\n')\n",
                    ScriptReaderLanguage::Python,
                ),
                names_in(
                    "fs.appendFileSync(process.env.GITHUB_OUTPUT, \"lang=js\\n\");\n",
                    ScriptReaderLanguage::JavaScript,
                ),
            ],
            expected: [
                vec![
                    ("first".to_owned(), Some("first".to_owned())),
                    ("second".to_owned(), Some("second".to_owned())),
                ],
                vec![("escaped".to_owned(), None)],
                vec![("lang".to_owned(), Some("lang".to_owned()))],
                vec![("lang".to_owned(), Some("lang".to_owned()))],
            ]
        );
    }

    fn names_and_writes(records: &RunnerFileRecords) -> Vec<(&str, usize)> {
        records
            .records
            .iter()
            .map(|record| (record.name.as_str(), record.starting_write))
            .collect()
    }

    #[test]
    fn each_record_names_its_starting_write() {
        use RunnerFile::Environment;
        use RunnerFile::Output;
        use RunnerFileWriteMode::Append;
        use RunnerFileWriteMode::Truncate;
        let continued_line = [
            write(Output, Append, Some("first=1\nsec")),
            write(Environment, Append, Some("other=1\n")),
            write(Output, Append, Some("ond=2\nthird<<EOF\n")),
            write(Output, Append, Some("x\nEOF\n")),
        ];
        let read = parse_runner_file_writes(
            Output,
            &continued_line,
            RunnerFileLineEnds::LineFeedOfALinuxOrMacOsRunner,
        );
        similar_asserts::assert_eq!(
            actual: (names_and_writes(&read), read.completeness.clone()),
            expected: (
                vec![("first", 0), ("second", 0), ("third", 2)],
                RunnerFileRecordsCompleteness::KnowsEveryWrite
            )
        );
        let emptied = [
            write(Output, Append, Some("dropped=1\n")),
            write(Output, Truncate, Some("kept=1\n")),
        ];
        similar_asserts::assert_eq!(actual: names_and_writes(&parse_runner_file_writes(Output, &emptied, RunnerFileLineEnds::LineFeedOfALinuxOrMacOsRunner)), expected: vec![("kept", 1)]);
        let unknown_after = [
            write(Output, Append, Some("known=1\nopen")),
            write(Output, Append, None),
            write(Output, Append, Some("after=1\n")),
        ];
        let read = parse_runner_file_writes(
            Output,
            &unknown_after,
            RunnerFileLineEnds::LineFeedOfALinuxOrMacOsRunner,
        );
        similar_asserts::assert_eq!(
            actual: (names_and_writes(&read), read.completeness.clone()),
            expected: (
                vec![("known", 0)],
                RunnerFileRecordsCompleteness::TextUnknownUntilRunTimeFollows
            )
        );
        similar_asserts::assert_eq!(
            actual: parse_runner_file_writes(Output, &[write(Output, Append, Some("broken\n"))], RunnerFileLineEnds::LineFeedOfALinuxOrMacOsRunner).completeness,
            expected: RunnerFileRecordsCompleteness::Malformed(RunnerFileRecordProblem::LineIsNeitherForm {
                line: "broken".to_owned()
            })
        );
    }

    #[test]
    fn a_closing_delimiter_with_a_carriage_return_ends_a_record_on_windows_and_on_either_runner() {
        let mixed = [write(
            RunnerFile::Output,
            RunnerFileWriteMode::Append,
            Some("foo<<EOF\nvalue\nEOF\r\n"),
        )];
        let names = |line_ends| {
            let read = parse_runner_file_writes(RunnerFile::Output, &mixed, line_ends);
            (
                names_and_writes(&read)
                    .into_iter()
                    .map(|(name, _)| name.to_owned())
                    .collect::<Vec<_>>(),
                matches!(
                    read.completeness,
                    RunnerFileRecordsCompleteness::Malformed(_)
                ),
            )
        };
        similar_asserts::assert_eq!(
            actual: [
                names(RunnerFileLineEnds::LineFeedOfALinuxOrMacOsRunner),
                names(RunnerFileLineEnds::CarriageReturnAndLineFeedOfAWindowsRunner),
                names(RunnerFileLineEnds::EitherRunner),
            ],
            expected: [
                (vec![], true),
                (vec!["foo".to_owned()], false),
                (vec!["foo".to_owned()], false),
            ]
        );
    }
}
