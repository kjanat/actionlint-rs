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

/// The record format follows `EnvFileKeyValuePairs` of the runner. A Windows runner removes a
/// carriage return before a line feed and keeps one at the end of the file. When the runner is
/// unknown, contents count as invalid only when both readings fail.
///
/// - the record forms: [`FileCommandManager.cs`, lines 391 to 439][record-forms]
/// - line ends: [`FileCommandManager.cs`, lines 473 to 494][line-ends]
///
/// [record-forms]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/FileCommandManager.cs#L391-L439
/// [line-ends]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/FileCommandManager.cs#L473-L494
pub fn runner_file_record_problem(
    text: &str,
    line_ends: RunnerFileLineEnds,
) -> Option<RunnerFileRecordProblem> {
    match line_ends {
        RunnerFileLineEnds::LineFeedOfALinuxOrMacOsRunner => record_problem(text, false),
        RunnerFileLineEnds::CarriageReturnAndLineFeedOfAWindowsRunner => record_problem(text, true),
        RunnerFileLineEnds::EitherRunner => {
            let linux_or_mac_os = record_problem(text, false)?;
            record_problem(text, true)?;
            Some(linux_or_mac_os)
        }
    }
}

/// The name and value of each record, in file order, as a Linux or macOS runner reads them, or
/// `None` when a record is malformed. A delimited value joins its lines with line feeds.
pub fn runner_file_record_values(text: &str) -> Option<Vec<(String, String)>> {
    let mut lines = text
        .split_inclusive('\n')
        .map(|line| line.strip_suffix('\n').unwrap_or(line));
    let mut records = Vec::new();
    while let Some(line) = lines.next() {
        if line.is_empty() {
            continue;
        }
        let equals = line.find('=');
        let delimited = line.find("<<");
        match (equals, delimited) {
            (Some(equals), Some(delimited)) if equals < delimited => {
                records.push((line[..equals].to_owned(), line[equals + 1..].to_owned()));
            }
            (Some(equals), None) => {
                records.push((line[..equals].to_owned(), line[equals + 1..].to_owned()));
            }
            (Some(_) | None, Some(delimited)) => {
                let name = &line[..delimited];
                let delimiter = &line[delimited + 2..];
                if name.is_empty() || delimiter.is_empty() {
                    return None;
                }
                let mut value_lines = Vec::new();
                loop {
                    let value_line = lines.next()?;
                    if value_line == delimiter {
                        break;
                    }
                    value_lines.push(value_line);
                }
                records.push((name.to_owned(), value_lines.join("\n")));
            }
            (None, None) => return None,
        }
    }
    Some(records)
}

fn record_problem(text: &str, removes_carriage_returns: bool) -> Option<RunnerFileRecordProblem> {
    let mut lines = text
        .split_inclusive('\n')
        .map(|line| match line.strip_suffix('\n') {
            Some(line) if removes_carriage_returns => line.strip_suffix('\r').unwrap_or(line),
            Some(line) => line,
            None => line,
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

    fn runner_file_record_problem_on_either_runner(text: &str) -> Option<RunnerFileRecordProblem> {
        runner_file_record_problem(text, RunnerFileLineEnds::EitherRunner)
    }

    #[test]
    fn records_follow_the_runner_format() {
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
}
