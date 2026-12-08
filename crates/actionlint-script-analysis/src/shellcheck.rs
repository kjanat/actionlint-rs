use rshellcheck_core::{CheckSpec, Position, Severity, Shell, check_script};

use crate::script_diagnostics::{
    ScriptDiagnostics, ScriptFinding, ScriptFindingCode, ScriptFindingSeverity, ShellDialect,
    ShellScript,
};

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

    fn diagnose(&self, script: &ShellScript<'_>) -> Vec<ScriptFinding> {
        let spec = CheckSpec {
            script: script.text.to_owned(),
            excluded_warnings: self.excluded_codes.iter().copied().map(i64::from).collect(),
            shell_type_override: Some(match script.dialect {
                ShellDialect::Bash => Shell::Bash,
                ShellDialect::Sh => Shell::Sh,
            }),
            ..CheckSpec::default()
        };
        check_script(&spec)
            .comments
            .into_iter()
            .filter_map(|comment| {
                let start = byte_offset_of(script.text, &comment.start)?;
                let end = byte_offset_of(script.text, &comment.end)
                    .unwrap_or(start)
                    .max(start);
                Some(ScriptFinding {
                    byte_range: start..end,
                    severity: match comment.comment.severity {
                        Severity::ErrorC => ScriptFindingSeverity::Error,
                        Severity::WarningC => ScriptFindingSeverity::Warning,
                        Severity::InfoC => ScriptFindingSeverity::Information,
                        Severity::StyleC => ScriptFindingSeverity::Style,
                    },
                    code: ScriptFindingCode::ShellCheck(u32::try_from(comment.comment.code).ok()?),
                    description: comment.comment.message,
                })
            })
            .collect()
    }
}

// ShellCheck counts lines and columns from 1 and advances a tab to the next multiple of 8, as rshellcheck-core src/interface.rs documents for Position.
fn byte_offset_of(text: &str, position: &Position) -> Option<usize> {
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

    fn at(line: i64, column: i64) -> Position {
        Position {
            file: String::new(),
            line,
            column,
        }
    }

    #[test]
    fn positions_become_byte_offsets_with_tabs_and_wide_characters() {
        let text = "echo é\n\tx\n";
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
        });
        assert_eq!(
            findings,
            [ScriptFinding {
                byte_range: 5..7,
                severity: ScriptFindingSeverity::Information,
                code: ScriptFindingCode::ShellCheck(2086),
                description: "Double quote to prevent globbing and word splitting.".to_owned(),
            }]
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
                })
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
}
