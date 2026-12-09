use std::ops::Range;

use rshellcheck_core::cfg::InternalError;
use rshellcheck_core::{CheckSpec, Position, Severity, Shell, check_script};

use crate::script_diagnostics::{
    ScriptDiagnosis, ScriptDiagnosisCompleteness, ScriptDiagnostics, ScriptFinding,
    ScriptFindingCode, ScriptFindingSeverity, ShellDialect, ShellScript,
};
use crate::shell_startup::ShellStartup;

const TAB_STOP_WIDTH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShellCheck {
    excluded_codes: &'static [u32],
}

impl ShellCheck {
    pub fn excluding(excluded_codes: &'static [u32]) -> Self {
        Self { excluded_codes }
    }
}

impl ScriptDiagnostics for ShellCheck {
    type Script<'text> = ShellScript<'text>;

    fn diagnose(&self, script: &ShellScript<'_>) -> ScriptDiagnosis {
        let prepared = PreparedScript::new(script.text, script.startup);
        let spec = CheckSpec {
            script: prepared.text.clone(),
            excluded_warnings: self.excluded_codes.iter().copied().map(i64::from).collect(),
            shell_type_override: Some(match script.dialect {
                ShellDialect::Bash => Shell::Bash,
                ShellDialect::Sh => Shell::Sh,
            }),
            ..CheckSpec::default()
        };
        let result = check_script(&spec);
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
                    None => 0..script.text.len(),
                };
                Some(ScriptFinding {
                    byte_range,
                    severity: match comment.comment.severity {
                        Severity::ErrorC => ScriptFindingSeverity::Error,
                        Severity::WarningC => ScriptFindingSeverity::Warning,
                        Severity::InfoC => ScriptFindingSeverity::Information,
                        Severity::StyleC => ScriptFindingSeverity::Style,
                    },
                    code: ScriptFindingCode::ShellCheck(comment.comment.code),
                    description: comment.comment.message,
                })
            })
            .collect();
        let completeness = match result.dataflow_error {
            None => ScriptDiagnosisCompleteness::Complete,
            Some(InternalError(internal_error)) => {
                ScriptDiagnosisCompleteness::DataflowChecksStopped { internal_error }
            }
        };
        ScriptDiagnosis {
            findings,
            completeness,
        }
    }
}

struct PreparedScript {
    text: String,
    generated: Range<usize>,
}

impl PreparedScript {
    fn new(text: &str, startup: &ShellStartup) -> Self {
        let Some(command_line) = startup.command_line() else {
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
    use super::*;
    use indoc::indoc;

    fn at(line: i64, column: i64) -> Position {
        Position {
            file: String::new(),
            line,
            column,
        }
    }

    #[test]
    fn positions_become_byte_offsets_with_tabs_and_wide_characters() {
        let text = concat!("echo é\n", "\tx\n",);
        assert_eq!(byte_offset_of(text, &at(1, 1)), Some(0));
        assert_eq!(byte_offset_of(text, &at(1, 6)), Some(5));
        assert_eq!(byte_offset_of(text, &at(1, 7)), Some(7));
        assert_eq!(byte_offset_of(text, &at(2, 9)), Some(9));
        assert_eq!(byte_offset_of(text, &at(2, 5)), Some(8));
        assert_eq!(byte_offset_of(text, &at(2, 40)), Some(10));
        assert_eq!(byte_offset_of(text, &at(3, 1)), Some(11));
        assert_eq!(byte_offset_of(text, &at(9, 1)), None);
        assert_eq!(byte_offset_of(text, &at(0, 1)), None);
        assert_eq!(byte_offset_of("echo", &at(1, 9)), Some(4));
    }

    #[test]
    fn findings_carry_the_code_severity_and_byte_range() {
        let findings = ShellCheck::default().diagnose(&ShellScript {
            text: "echo $1\n",
            dialect: ShellDialect::Sh,
            startup: &ShellStartup::default(),
        });
        assert_eq!(
            findings,
            ScriptDiagnosis {
                findings: vec![ScriptFinding {
                    byte_range: 5..7,
                    severity: ScriptFindingSeverity::Information,
                    code: ScriptFindingCode::ShellCheck(2086),
                    description: "Double quote to prevent globbing and word splitting.".to_owned(),
                }],
                completeness: ScriptDiagnosisCompleteness::Complete,
            }
        );
    }

    #[test]
    fn excluded_codes_are_not_reported_and_dialects_differ() {
        let script = "[[ -n $x ]]\n";
        let excluding = ShellCheck::excluding(&[2154]);
        let codes = |dialect| {
            excluding
                .diagnose(&ShellScript {
                    text: script,
                    dialect,
                    startup: &ShellStartup::default(),
                })
                .findings
                .into_iter()
                .map(|finding| (finding.code, finding.severity))
                .collect::<Vec<_>>()
        };
        assert_eq!(codes(ShellDialect::Bash), []);
        assert_eq!(
            codes(ShellDialect::Sh),
            [(
                ScriptFindingCode::ShellCheck(3010),
                ScriptFindingSeverity::Warning
            )]
        );
    }

    fn startup_of(command: &str) -> ShellStartup {
        match crate::analyze_shell_invocation(
            command,
            crate::ShellCommandOrigin::Selected,
            crate::ShellArgumentPlatform::Unix,
        ) {
            crate::ShellInvocation::ReadsRunBlockAsScriptFile { startup, .. } => startup,
            crate::ShellInvocation::Unsupported(reason) => {
                panic!("{command} is unsupported: {reason:?}")
            }
            crate::ShellInvocation::StopsBeforeTheScript(invalid) => {
                panic!("{command} stops the shell: {invalid:?}")
            }
        }
    }

    fn codes_and_ranges(
        text: &str,
        dialect: ShellDialect,
        startup: &ShellStartup,
    ) -> Vec<(i64, Range<usize>)> {
        ShellCheck::default()
            .diagnose(&ShellScript {
                text,
                dialect,
                startup,
            })
            .findings
            .into_iter()
            .map(|finding| {
                let ScriptFindingCode::ShellCheck(code) = finding.code;
                (code, finding.byte_range)
            })
            .collect()
    }

    #[test]
    fn a_failing_cd_is_reported_only_when_errexit_is_not_in_effect() {
        let text = "cd build\n";
        let reported = |command: &str| {
            codes_and_ranges(text, ShellDialect::Bash, &startup_of(command))
                .into_iter()
                .any(|(code, _)| code == 2164)
        };
        assert!(reported("bash {0}"));
        assert!(reported("bash +e {0}"));
        assert!(!reported("bash -e {0}"));
        assert!(!reported("bash -eo pipefail {0}"));
        assert!(!reported("bash -o errexit {0}"));
        assert!(!reported("sh -e {0}"));
    }

    #[test]
    fn findings_keep_their_original_offsets_when_a_startup_line_is_prepended() {
        let startup = startup_of("bash -e -o pipefail {0}");
        let text = indoc! {r#"
                #!/usr/bin/env bash

                # shellcheck disable=SC2034
                echo $1
                unused=1
                echo $2
            "#};
        let without_startup = codes_and_ranges(text, ShellDialect::Bash, &ShellStartup::default());
        assert_eq!(without_startup, [(2086, 54..56), (2086, 71..73)]);
        assert_eq!(
            codes_and_ranges(text, ShellDialect::Bash, &startup),
            without_startup
        );
    }

    #[test]
    fn the_startup_line_follows_the_header_so_that_directives_still_cover_the_script() {
        let startup = startup_of("bash -e {0}");
        let text = indoc! {r#"
            # shellcheck disable=SC2164
            cd build
        "#};
        assert_eq!(
            codes_and_ranges(text, ShellDialect::Bash, &ShellStartup::default()),
            []
        );
        assert_eq!(codes_and_ranges(text, ShellDialect::Bash, &startup), []);
        let prepared = PreparedScript::new(text, &startup);
        assert_eq!(
            prepared.text,
            indoc! {r#"
                # shellcheck disable=SC2164
                set -e
                cd build
            "#}
        );
    }

    #[test]
    fn scripts_without_a_body_still_receive_the_startup_line() {
        let startup = startup_of("bash -e {0}");
        for text in [
            "",
            "\n",
            "# only a comment",
            "# only a comment\n",
            concat!("  \n", "#x\n", "\n",),
        ] {
            let prepared = PreparedScript::new(text, &startup);
            assert!(prepared.text.contains("set -e\n"), "{text:?}");
            assert_eq!(
                codes_and_ranges(text, ShellDialect::Bash, &startup),
                [],
                "{text:?}"
            );
        }
        assert_eq!(
            PreparedScript::new("# only a comment", &startup).text,
            indoc! {r#"
                # only a comment
                set -e
            "#}
        );
        assert_eq!(PreparedScript::new("", &startup).text, "set -e\n");
    }

    #[test]
    fn ranges_inside_the_generated_line_are_dropped_and_overlaps_are_clamped() {
        let startup = startup_of("bash -e {0}");
        let prepared = PreparedScript::new(
            indoc! {r#"
            # a
            echo $1
        "#},
            &startup,
        );
        assert_eq!(prepared.generated, 4..11);
        assert_eq!(prepared.original_range(0..3), Some(0..3));
        assert_eq!(prepared.original_range(2..6), Some(2..4));
        assert_eq!(prepared.original_range(4..6), None);
        assert_eq!(prepared.original_range(10..12), None);
        assert_eq!(prepared.original_range(11..13), Some(4..6));
        assert_eq!(prepared.original_range(0..30), Some(0..23));
    }

    #[test]
    fn an_exported_environment_name_is_not_reported_as_an_unused_assignment() {
        let text = "foo=1\n";
        let reported = |startup: &ShellStartup| {
            codes_and_ranges(text, ShellDialect::Bash, startup)
                .into_iter()
                .map(|(code, _)| code)
                .collect::<Vec<_>>()
        };
        assert_eq!(reported(&ShellStartup::default()), [2034]);
        assert_eq!(reported(&ShellStartup::default().exporting(["foo"])), []);
        assert_eq!(
            reported(&startup_of("bash -e {0}").exporting(["bar"])),
            [2034]
        );
    }
}
