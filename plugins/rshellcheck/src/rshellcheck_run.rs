use std::ops::Range;

use rshellcheck_core::CheckSpec;
use rshellcheck_core::ParsedScript;
use rshellcheck_core::Position;
use rshellcheck_core::Replacement;
use rshellcheck_core::Severity;
use rshellcheck_core::Shell;
use rshellcheck_core::cfg::InternalError;

const TAB_STOP_WIDTH: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScriptReplacement {
    pub byte_range: Range<usize>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Finding {
    pub byte_range: Range<usize>,
    pub severity: Severity,
    pub code: i64,
    pub description: String,
    pub fix: Option<Vec<ScriptReplacement>>,
}

impl Finding {
    pub(crate) fn is_same_finding_as(&self, other: &Self) -> bool {
        self.byte_range == other.byte_range
            && self.severity == other.severity
            && self.code == other.code
            && self.description == other.description
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RshellcheckRunResult {
    pub findings: Vec<Finding>,
    pub dataflow_stop: Option<&'static str>,
    pub parse_failure: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RshellcheckRunSettings<'run> {
    pub dialect: Shell,
    pub startup_line: Option<&'run str>,
    pub check_uppercase: bool,
    pub excluded_codes: &'run [i64],
    pub minimum_severity: Severity,
}

pub(crate) fn run_rshellcheck(
    text: &str,
    run: &RshellcheckRunSettings<'_>,
) -> RshellcheckRunResult {
    let prepared = PreparedScript::new(text, run.startup_line);
    let spec = CheckSpec {
        script: prepared.text.clone(),
        excluded_warnings: run.excluded_codes.to_vec(),
        optional_checks: if run.check_uppercase {
            vec!["check-unassigned-uppercase".to_owned()]
        } else {
            Vec::new()
        },
        shell_type_override: Some(run.dialect),
        min_severity: run.minimum_severity,
        ..CheckSpec::default()
    };
    let parsed = ParsedScript::parse(&spec);
    let parse_failure = parsed.output().root.is_none();
    let result = parsed.check();
    let findings = result
        .comments
        .into_iter()
        .filter_map(|comment| {
            let byte_range = match byte_offset_of(&prepared.text, &comment.start) {
                Some(start) => {
                    let end = byte_offset_of(&prepared.text, &comment.end)
                        .unwrap_or(start)
                        .max(start);
                    prepared.original_range(start..end)?
                }
                None => 0..text.len(),
            };
            Some(Finding {
                byte_range,
                severity: comment.comment.severity,
                code: comment.comment.code,
                description: comment.comment.message,
                fix: comment
                    .fix
                    .and_then(|fix| script_replacements(&prepared, &fix.replacements)),
            })
        })
        .collect();
    RshellcheckRunResult {
        findings,
        dataflow_stop: result
            .dataflow_error
            .map(|InternalError(internal_error)| internal_error),
        parse_failure,
    }
}

fn script_replacements(
    prepared: &PreparedScript,
    replacements: &[Replacement],
) -> Option<Vec<ScriptReplacement>> {
    let mut mapped = replacements
        .iter()
        .map(|replacement| {
            let start = byte_offset_of(&prepared.text, &replacement.start)?;
            let end = byte_offset_of(&prepared.text, &replacement.end)?;
            Some(ScriptReplacement {
                byte_range: prepared.exact_original_range(start..end.max(start))?,
                text: replacement.string.clone(),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    mapped.sort_by_key(|replacement| (replacement.byte_range.start, replacement.byte_range.end));
    let overlapping = mapped.windows(2).any(|pair| {
        let (first, second) = (&pair[0].byte_range, &pair[1].byte_range);
        first.end > second.start || first == second
    });
    (!mapped.is_empty() && !overlapping).then_some(mapped)
}

struct PreparedScript {
    text: String,
    generated: Range<usize>,
}

impl PreparedScript {
    fn new(text: &str, startup_line: Option<&str>) -> Self {
        let Some(command_line) = startup_line else {
            return Self {
                text: text.to_owned(),
                generated: 0..0,
            };
        };
        let insertion_point = header_length(text);
        let (header, body) = text.split_at(insertion_point);
        let separator = if body.is_empty() && !header.is_empty() && !header.ends_with('\n') {
            "\n"
        } else {
            ""
        };
        let generated = format!("{separator}{command_line}\n");
        Self {
            generated: insertion_point..insertion_point + generated.len(),
            text: format!("{header}{generated}{body}"),
        }
    }

    fn exact_original_range(&self, range: Range<usize>) -> Option<Range<usize>> {
        let generated_length = self.generated.len();
        if range.end <= self.generated.start {
            Some(range)
        } else if range.start >= self.generated.end {
            Some(range.start - generated_length..range.end - generated_length)
        } else {
            None
        }
    }

    fn original_range(&self, range: Range<usize>) -> Option<Range<usize>> {
        let generated_length = self.generated.len();
        let start = if range.start >= self.generated.end {
            range.start - generated_length
        } else if range.start >= self.generated.start {
            return None;
        } else {
            range.start
        };
        let end = if range.end >= self.generated.end {
            range.end - generated_length
        } else {
            range.end.min(self.generated.start)
        };
        Some(start..end.max(start))
    }
}

/// The leading comment and blank lines hold ShellCheck directives, which apply to the whole script
/// only when they precede the first command.
fn header_length(text: &str) -> usize {
    text.split_inclusive('\n')
        .take_while(|line| {
            let trimmed = line.trim();
            trimmed.is_empty() || trimmed.starts_with('#')
        })
        .map(str::len)
        .sum()
}

/// ShellCheck counts lines and columns from 1 and advances a tab to the next multiple of 8, as
/// rshellcheck-core src/interface.rs documents for Position.
pub(crate) fn byte_offset_of(text: &str, position: &Position) -> Option<usize> {
    let line_index = usize::try_from(position.line).ok()?.checked_sub(1)?;
    let target_column = usize::try_from(position.column).ok()?;
    let line_start = if line_index == 0 {
        0
    } else {
        text.match_indices('\n')
            .nth(line_index - 1)
            .map(|(index, _)| index + 1)?
    };
    let line = text.get(line_start..)?;
    let mut column = 1;
    for (offset, character) in line.char_indices() {
        if column >= target_column || character == '\n' {
            return Some(line_start + offset);
        }
        column = match character {
            '\t' => (column - 1) / TAB_STOP_WIDTH * TAB_STOP_WIDTH + TAB_STOP_WIDTH + 1,
            _ => column + 1,
        };
        if column > target_column {
            return Some(line_start + offset);
        }
    }
    Some(text.len())
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::*;

    fn at(line: i64, column: i64) -> Position {
        Position {
            file: String::new(),
            line,
            column,
        }
    }

    fn run(dialect: Shell, startup_line: Option<&str>) -> RshellcheckRunSettings<'_> {
        RshellcheckRunSettings {
            dialect,
            startup_line,
            check_uppercase: false,
            excluded_codes: &[],
            minimum_severity: Severity::StyleC,
        }
    }

    fn codes_and_texts<'text>(
        text: &'text str,
        startup_line: Option<&str>,
    ) -> Vec<(i64, &'text str)> {
        run_rshellcheck(text, &run(Shell::Bash, startup_line))
            .findings
            .into_iter()
            .map(|finding| (finding.code, &text[finding.byte_range]))
            .collect()
    }

    #[test]
    fn positions_become_byte_offsets_with_tabs_and_wide_characters() {
        let text = concat!("echo é\n", "\tx\n",);
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(1, 1)), expected: Some(0));
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(1, 6)), expected: Some(5));
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(1, 7)), expected: Some(7));
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(2, 9)), expected: Some(9));
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(2, 5)), expected: Some(8));
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(2, 40)), expected: Some(10));
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(3, 1)), expected: Some(11));
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(9, 1)), expected: None);
        similar_asserts::assert_eq!(actual: byte_offset_of(text, &at(0, 1)), expected: None);
        similar_asserts::assert_eq!(actual: byte_offset_of("echo", &at(1, 9)), expected: Some(4));
    }

    #[test]
    fn findings_carry_code_severity_and_byte_range() {
        let text = "echo $1\n";
        let run_result = run_rshellcheck(text, &run(Shell::Sh, None));
        let findings: Vec<_> = run_result
            .findings
            .iter()
            .map(|finding| {
                (
                    &text[finding.byte_range.clone()],
                    finding.severity,
                    finding.code,
                )
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: (findings, run_result.dataflow_stop, run_result.parse_failure),
            expected: (vec![("$1", Severity::InfoC, 2086)], None, false)
        );
    }

    #[test]
    fn excluded_codes_and_minimum_severity_silence_findings_and_dialects_differ() {
        let codes = |dialect, excluded_codes: &[i64], minimum_severity| {
            run_rshellcheck(
                concat!("[[ -n $x ]]\n", "echo $1\n"),
                &RshellcheckRunSettings {
                    dialect,
                    startup_line: None,
                    check_uppercase: false,
                    excluded_codes,
                    minimum_severity,
                },
            )
            .findings
            .into_iter()
            .map(|finding| finding.code)
            .collect::<Vec<_>>()
        };
        similar_asserts::assert_eq!(actual: codes(Shell::Bash, &[2154], Severity::StyleC), expected: [2086]);
        similar_asserts::assert_eq!(actual: codes(Shell::Bash, &[2154, 2086], Severity::StyleC), expected: Vec::<i64>::new());
        similar_asserts::assert_eq!(actual: codes(Shell::Sh, &[2154], Severity::StyleC), expected: [3010, 2086]);
        similar_asserts::assert_eq!(actual: codes(Shell::Sh, &[2154], Severity::WarningC), expected: [3010]);
    }

    #[test]
    fn one_bash_refusal_keeps_every_finding() {
        let text = concat!("a=(1 (2 3))\n", "echo ${a[0]}\n");
        similar_asserts::assert_eq!(actual: codes_and_texts(text, None), expected: [(9003, "("), (2086, "${a[0]}")]);
    }

    #[test]
    fn parser_and_analysis_findings_match_rshellcheck() {
        let fixtures = include_str!("testdata/scripts_with_their_syntax_errors.txt");
        for script in fixtures.split("---\n").chain([
            "echo a; fi",
            "[ 1 eq 0 ]\necho $1",
            "echo $1\nif [ -n a; then echo b; fi\n",
            "if a; then\n b\n # shellcheck disable=SC2086\nfi",
            "case $1 in\n # shellcheck disable=SC2086\n a) echo b ;;\nesac",
            "echo $undeclared",
            "echo $1 # shellcheck disable=SC2086",
        ]) {
            for dialect in [Shell::Bash, Shell::Sh] {
                let spec = CheckSpec {
                    script: script.to_string(),
                    shell_type_override: Some(dialect),
                    ..CheckSpec::default()
                };
                let expected = rshellcheck_core::check_script(&spec);
                let actual = run_rshellcheck(script, &run(dialect, None));
                let findings = actual
                    .findings
                    .iter()
                    .map(|finding| (finding.code, finding.severity, &finding.description))
                    .collect::<Vec<_>>();
                let comments = expected
                    .comments
                    .iter()
                    .map(|comment| {
                        (
                            comment.comment.code,
                            comment.comment.severity,
                            &comment.comment.message,
                        )
                    })
                    .collect::<Vec<_>>();
                similar_asserts::assert_eq!(actual: findings, expected: comments, "{dialect:?}: {script}");
            }
        }
    }

    #[test]
    fn failing_cd_reports_only_without_startup_errexit() {
        similar_asserts::assert_eq!(actual: codes_and_texts("cd build\n", None), expected: [(2164, "cd build")]);
        similar_asserts::assert_eq!(actual: codes_and_texts("cd build\n", Some("set -e")), expected: []);
    }

    #[test]
    fn prepended_startup_line_keeps_original_offsets() {
        let text = indoc! {r#"
            #!/usr/bin/env bash

            # shellcheck disable=SC2034
            echo $1
            unused=1
            echo $2
        "#};
        let without_startup = codes_and_texts(text, None);
        similar_asserts::assert_eq!(actual: without_startup.clone(), expected: [(2086, "$1"), (2086, "$2")]);
        similar_asserts::assert_eq!(
            actual: codes_and_texts(text, Some("set -e -o pipefail")),
            expected: without_startup
        );
    }

    #[test]
    fn startup_line_follows_header_and_directives_still_cover_script() {
        let text = indoc! {r#"
            # shellcheck disable=SC2164
            cd build
        "#};
        similar_asserts::assert_eq!(actual: codes_and_texts(text, None), expected: []);
        similar_asserts::assert_eq!(actual: codes_and_texts(text, Some("set -e")), expected: []);
        similar_asserts::assert_eq!(
            actual: PreparedScript::new(text, Some("set -e")).text,
            expected: indoc! {r#"
                # shellcheck disable=SC2164
                set -e
                cd build
            "#}
        );
    }

    #[test]
    fn bodyless_scripts_still_receive_startup_line() {
        let prepared: Vec<_> = [
            "",
            "\n",
            "# only a comment",
            "# only a comment\n",
            concat!("  \n", "#x\n", "\n",),
        ]
        .into_iter()
        .map(|text| (text, PreparedScript::new(text, Some("set -e")).text))
        .collect();
        similar_asserts::assert_eq!(
            actual: prepared,
            expected: [
                ("", "set -e\n".to_owned()),
                ("\n", concat!("\n", "set -e\n").to_owned()),
                (
                    "# only a comment",
                    concat!("# only a comment\n", "set -e\n").to_owned()
                ),
                (
                    "# only a comment\n",
                    concat!("# only a comment\n", "set -e\n").to_owned()
                ),
                (
                    concat!("  \n", "#x\n", "\n",),
                    concat!("  \n", "#x\n", "\n", "set -e\n").to_owned()
                ),
            ]
        );
    }

    #[test]
    fn run_drops_ranges_inside_generated_line_and_clamps_overlaps() {
        let prepared = PreparedScript::new(
            indoc! {r#"
                # a
                echo $1
            "#},
            Some("set -e"),
        );
        similar_asserts::assert_eq!(actual: prepared.generated, expected: 4..11);
        similar_asserts::assert_eq!(actual: prepared.original_range(0..3), expected: Some(0..3));
        similar_asserts::assert_eq!(actual: prepared.original_range(2..6), expected: Some(2..4));
        similar_asserts::assert_eq!(actual: prepared.original_range(4..6), expected: None);
        similar_asserts::assert_eq!(actual: prepared.original_range(10..12), expected: None);
        similar_asserts::assert_eq!(actual: prepared.original_range(11..13), expected: Some(4..6));
        similar_asserts::assert_eq!(actual: prepared.original_range(0..30), expected: Some(0..23));
    }

    #[test]
    fn exported_environment_name_avoids_unused_assignment_finding() {
        let codes = |startup_line| {
            codes_and_texts("foo=1\n", startup_line)
                .into_iter()
                .map(|(code, _)| code)
                .collect::<Vec<_>>()
        };
        similar_asserts::assert_eq!(actual: codes(None), expected: [2034]);
        similar_asserts::assert_eq!(actual: codes(Some("export foo")), expected: Vec::<i64>::new());
        similar_asserts::assert_eq!(actual: codes(Some("set -e; export bar")), expected: [2034]);
    }
}
