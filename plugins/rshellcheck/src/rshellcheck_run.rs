use std::ops::Range;

use rshellcheck_core::CheckSpec;
use rshellcheck_core::ParsedScript;
use rshellcheck_core::Position;
use rshellcheck_core::PositionedComment;
use rshellcheck_core::Replacement;
use rshellcheck_core::Severity;
use rshellcheck_core::Shell;
use rshellcheck_core::cfg::InternalError;

use crate::parsing::ShellScriptFailsToParse;
use crate::parsing::syntax_error_in;
use crate::shell_syntax_error::ShellSyntaxError;

const TAB_STOP_WIDTH: usize = 8;

/// ShellCheck's codes for problems in the text of a script that its parser finds.
const PARSER_CODES: Range<i64> = 1000..2000;

/// A directive in front of half a compound command, in front of a `case` branch, and behind a
/// command.
const MISPLACED_DIRECTIVES: [i64; 3] = [1123, 1124, 1126];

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
    pub help: Option<String>,
    pub fix: Option<Vec<ScriptReplacement>>,
}

impl Finding {
    pub(crate) fn is_the_same_finding_as(&self, other: &Self) -> bool {
        self.byte_range == other.byte_range
            && self.severity == other.severity
            && self.code == other.code
            && self.description == other.description
            && self.help == other.help
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RshellcheckRunResult {
    pub findings: Vec<Finding>,
    pub dataflow_stop: Option<&'static str>,
    pub parse_failure: Option<ShellScriptFailsToParse>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RshellcheckRunSettings<'run> {
    pub dialect: Shell,
    pub startup_line: Option<&'run str>,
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
        shell_type_override: Some(run.dialect),
        min_severity: run.minimum_severity,
        ..CheckSpec::default()
    };
    let parsed = ParsedScript::parse(&spec);
    if let Some(failure) = ShellScriptFailsToParse::of(&parsed, &prepared.text, run.dialect) {
        return RshellcheckRunResult {
            findings: failure
                .syntax_error
                .as_ref()
                .and_then(|error| syntax_error_finding(error, &prepared, run))
                .into_iter()
                .collect(),
            dataflow_stop: None,
            parse_failure: Some(failure),
        };
    }
    let syntax_error = syntax_error_in(&parsed, &prepared.text, run.dialect);
    let result = parsed.check();
    let mut findings: Vec<Finding> = result
        .comments
        .into_iter()
        .filter(|comment| syntax_error.is_none() || !PARSER_CODES.contains(&comment.comment.code))
        .filter_map(|comment| {
            if MISPLACED_DIRECTIVES.contains(&comment.comment.code) {
                return misplaced_directive_finding(&comment, &prepared, run);
            }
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
                help: None,
                fix: comment
                    .fix
                    .and_then(|fix| replacements_in_the_script(&prepared, &fix.replacements)),
            })
        })
        .chain(
            syntax_error
                .as_ref()
                .and_then(|error| syntax_error_finding(error, &prepared, run)),
        )
        .collect();
    findings.sort_by_key(|finding| finding.byte_range.start);
    RshellcheckRunResult {
        findings,
        dataflow_stop: result
            .dataflow_error
            .map(|InternalError(internal_error)| internal_error),
        parse_failure: None,
    }
}

/// The shell reads the directive as a comment and runs the script.
fn misplaced_directive_finding(
    comment: &PositionedComment,
    prepared: &PreparedScript,
    run: &RshellcheckRunSettings<'_>,
) -> Option<Finding> {
    let severity = Severity::WarningC;
    if severity > run.minimum_severity {
        return None;
    }
    let start = byte_offset_of(&prepared.text, &comment.start)?;
    let directive = prepared.text.get(start..)?.lines().next()?.trim_end();
    Some(Finding {
        byte_range: prepared.original_range(start..start + directive.len())?,
        severity,
        code: comment.comment.code,
        description: "ShellCheck ignores this directive here".to_owned(),
        help: Some("put the directive on the line above a command".to_owned()),
        fix: None,
    })
}

fn syntax_error_finding(
    error: &ShellSyntaxError,
    prepared: &PreparedScript,
    run: &RshellcheckRunSettings<'_>,
) -> Option<Finding> {
    if run.excluded_codes.contains(&error.code) || error.severity > run.minimum_severity {
        return None;
    }
    Some(Finding {
        byte_range: prepared.original_range(error.byte_range.clone())?,
        severity: error.severity,
        code: error.code,
        description: error.statement.clone(),
        help: error.help.clone(),
        fix: None,
    })
}

fn replacements_in_the_script(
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
    fn findings_carry_the_code_severity_and_byte_range() {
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
            expected: (vec![("$1", Severity::InfoC, 2086)], None, None)
        );
    }

    #[test]
    fn excluded_codes_and_the_minimum_severity_silence_findings_and_dialects_differ() {
        let codes = |dialect, excluded_codes: &[i64], minimum_severity| {
            run_rshellcheck(
                concat!("[[ -n $x ]]\n", "echo $1\n"),
                &RshellcheckRunSettings {
                    dialect,
                    startup_line: None,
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
    fn a_script_in_which_bash_refuses_one_command_gets_every_finding() {
        let text = concat!("a=(1 (2 3))\n", "echo ${a[0]}\n");
        similar_asserts::assert_eq!(actual: codes_and_texts(text, None), expected: [(9003, "("), (2086, "${a[0]}")]);
    }

    #[test]
    fn a_wrong_test_keeps_the_findings_of_the_other_commands() {
        similar_asserts::assert_eq!(
            actual: codes_and_texts("[ 1 eq 0 ]\necho $1\n", None),
            expected: [(1072, "["), (2086, "$1")]
        );
        similar_asserts::assert_eq!(
            actual: codes_and_texts("echo $1\nif [ -n a; then echo b; fi\n", Some("set -e")),
            expected: [(2086, "$1"), (1073, "[")]
        );
    }

    #[test]
    fn a_directive_that_shellcheck_ignores_is_a_warning_over_the_directive() {
        let text = indoc! {r#"
            if a; then
              b
              # shellcheck disable=SC2086
            fi
            case $1 in
              # shellcheck disable=SC2086
              a) echo b ;;
            esac
            echo $1 # shellcheck disable=SC2086
        "#};
        let directive = "# shellcheck disable=SC2086";
        similar_asserts::assert_eq!(
            actual: codes_and_texts(text, Some("set -e")),
            expected: [(1123, directive), (1124, directive), (2086, "$1"), (1126, directive)]
        );
        let findings = |excluded_codes: &[i64], minimum_severity| {
            run_rshellcheck(
                "true # shellcheck disable=SC2086\n",
                &RshellcheckRunSettings {
                    dialect: Shell::Bash,
                    startup_line: None,
                    excluded_codes,
                    minimum_severity,
                },
            )
            .findings
        };
        similar_asserts::assert_eq!(
            actual: findings(&[], Severity::WarningC),
            expected: [Finding {
                byte_range: 5..32,
                severity: Severity::WarningC,
                code: 1126,
                description: "ShellCheck ignores this directive here".to_owned(),
                help: Some("put the directive on the line above a command".to_owned()),
                fix: None,
            }]
        );
        similar_asserts::assert_eq!(actual: findings(&[], Severity::ErrorC), expected: []);
        similar_asserts::assert_eq!(actual: findings(&[1126], Severity::WarningC), expected: []);
    }

    #[test]
    fn a_failing_cd_is_reported_only_without_errexit_in_the_startup_line() {
        similar_asserts::assert_eq!(actual: codes_and_texts("cd build\n", None), expected: [(2164, "cd build")]);
        similar_asserts::assert_eq!(actual: codes_and_texts("cd build\n", Some("set -e")), expected: []);
    }

    #[test]
    fn findings_keep_their_original_offsets_when_a_startup_line_is_prepended() {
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
    fn the_startup_line_follows_the_header_so_that_directives_still_cover_the_script() {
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
    fn scripts_without_a_body_still_receive_the_startup_line() {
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
    fn ranges_inside_the_generated_line_are_dropped_and_overlaps_are_clamped() {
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
    fn an_exported_environment_name_is_not_reported_as_an_unused_assignment() {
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
