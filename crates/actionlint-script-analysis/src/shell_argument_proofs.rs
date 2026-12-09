use std::collections::BTreeSet;
use std::ops::Range;

use actionlint_expression_syntax::{parse_expression, scan_template_expressions};
use rshellcheck_core::ast::{InnerToken, Token};
use rshellcheck_core::parser::{ParseOutput, parse_script_with};
use rshellcheck_core::{Severity, Shell};

use crate::script_diagnostics::ShellDialect;
use crate::shellcheck::byte_offset_of;

const MASK_CHARACTER: u8 = b'0';
const DATA_PRINTING_COMMANDS: [&str; 2] = ["echo", "printf"];

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShellArgumentProofs {
    data_arguments_of_printing_commands: BTreeSet<usize>,
    whole_literal_arguments_of_static_commands: BTreeSet<usize>,
}

impl ShellArgumentProofs {
    pub fn is_data_argument_of_printing_command(&self, template_start: usize) -> bool {
        self.data_arguments_of_printing_commands
            .contains(&template_start)
    }

    pub fn is_whole_literal_argument_of_static_command(&self, template_start: usize) -> bool {
        self.whole_literal_arguments_of_static_commands
            .contains(&template_start)
    }
}

/// The proofs follow `proveScriptArguments` in the Go implementation, with ShellCheck's parser in
/// place of `mvdan.cc/sh`.
///
/// - [`script_positions.go`, line 99][prove-script-arguments]
///
/// [prove-script-arguments]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/script_positions.go#L99
pub fn prove_shell_arguments(script: &str, dialect: ShellDialect) -> ShellArgumentProofs {
    let scan = scan_template_expressions(script);
    if scan.unterminated_expression.is_some() {
        return ShellArgumentProofs::default();
    }
    let mut templates = Vec::new();
    let mut masked = script.as_bytes().to_vec();
    for location in &scan.terminated_expressions {
        let inner = script
            .get(location.inner_span.start().to_usize()..location.inner_span.end().to_usize())
            .unwrap_or_default();
        if !parse_expression(inner).errors.is_empty() {
            return ShellArgumentProofs::default();
        }
        let range =
            location.delimited_span.start().to_usize()..location.delimited_span.end().to_usize();
        for byte in masked.get_mut(range.clone()).into_iter().flatten() {
            if *byte != b'\n' && *byte != b'\r' {
                *byte = MASK_CHARACTER;
            }
        }
        templates.push(range);
    }
    if templates.is_empty() {
        return ShellArgumentProofs::default();
    }
    let Ok(masked) = String::from_utf8(masked) else {
        return ShellArgumentProofs::default();
    };
    let shell = match dialect {
        ShellDialect::Bash => Shell::Bash,
        ShellDialect::Sh => Shell::Sh,
    };
    let parsed = parse_script_with("", &masked, true, Some(shell));
    let failed = parsed
        .notes
        .iter()
        .any(|note| note.severity == Severity::ErrorC);
    let Some(root) = parsed.root.as_ref().filter(|_| !failed) else {
        return ShellArgumentProofs::default();
    };
    let walk = ArgumentWalk {
        source: script,
        masked: &masked,
        parsed: &parsed,
        templates: &templates,
    };
    let mut proofs = ShellArgumentProofs::default();
    root.visit_preorder(&mut |token: &Token| walk.simple_command(token, &mut proofs));
    proofs
}

struct ArgumentWalk<'walk> {
    source: &'walk str,
    masked: &'walk str,
    parsed: &'walk ParseOutput,
    templates: &'walk [Range<usize>],
}

impl ArgumentWalk<'_> {
    fn byte_range(&self, token: &Token) -> Option<Range<usize>> {
        let (start, end) = self.parsed.positions.get(&token.id)?;
        let start = byte_offset_of(self.masked, start)?;
        let end = byte_offset_of(self.masked, end)?;
        (start <= end).then_some(start..end)
    }

    fn simple_command(&self, token: &Token, proofs: &mut ShellArgumentProofs) {
        let InnerToken::T_SimpleCommand { words, .. } = token.inner() else {
            return;
        };
        let [command_word, arguments @ ..] = words.as_slice() else {
            return;
        };
        if arguments.is_empty() {
            return;
        }
        let command = unquoted_literal(command_word);
        let static_command = command.is_some()
            && self
                .byte_range(command_word)
                .and_then(|range| self.source.get(range))
                .is_some_and(|text| !text.contains("${{"));
        let printing = command.is_some_and(|name| DATA_PRINTING_COMMANDS.contains(&name));
        for argument in arguments {
            let InnerToken::T_NormalWord(parts) = argument.inner() else {
                continue;
            };
            if !parts.iter().all(is_literal_part) {
                continue;
            }
            let Some(argument_range) = self.byte_range(argument) else {
                continue;
            };
            for template in self.templates_within(&argument_range) {
                if printing {
                    proofs
                        .data_arguments_of_printing_commands
                        .insert(template.start);
                }
                if static_command && self.occupies_whole_argument(parts, &argument_range, template)
                {
                    proofs
                        .whole_literal_arguments_of_static_commands
                        .insert(template.start);
                }
            }
        }
    }

    fn templates_within<'range>(
        &'range self,
        argument: &'range Range<usize>,
    ) -> impl Iterator<Item = &'range Range<usize>> {
        self.templates.iter().filter(move |template| {
            template.start >= argument.start && template.end <= argument.end
        })
    }

    fn occupies_whole_argument(
        &self,
        parts: &[Token],
        argument: &Range<usize>,
        template: &Range<usize>,
    ) -> bool {
        let [part] = parts else {
            return false;
        };
        let inner = match part.inner() {
            InnerToken::T_Literal(_) => argument.clone(),
            InnerToken::T_SingleQuoted(_) | InnerToken::T_DoubleQuoted(_) => {
                argument.start + 1..argument.end.saturating_sub(1)
            }
            _ => return false,
        };
        inner == *template
    }
}

fn unquoted_literal(word: &Token) -> Option<&str> {
    let InnerToken::T_NormalWord(parts) = word.inner() else {
        return None;
    };
    match parts.as_slice() {
        [part] => match part.inner() {
            InnerToken::T_Literal(text) if !text.is_empty() => Some(text.as_str()),
            _ => None,
        },
        _ => None,
    }
}

/// `mvdan.cc/sh` reads globs and brace expansions as plain literal text, so `literalScriptWord` in
/// the Go implementation accepts them.
///
/// - [`script_positions.go`, line 216][literal-script-word]
///
/// [literal-script-word]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/script_positions.go#L216
fn is_literal_part(part: &Token) -> bool {
    match part.inner() {
        InnerToken::T_Literal(_) | InnerToken::T_Glob(_) | InnerToken::T_SingleQuoted(_) => true,
        InnerToken::T_DoubleQuoted(parts) => parts
            .iter()
            .all(|part| matches!(part.inner(), InnerToken::T_Literal(_))),
        InnerToken::T_BraceExpansion(parts) | InnerToken::T_NormalWord(parts) => {
            parts.iter().all(is_literal_part)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use indoc::indoc;

    fn proofs(script: &str) -> ShellArgumentProofs {
        prove_shell_arguments(script, ShellDialect::Bash)
    }

    fn start_of(script: &str, needle: &str) -> usize {
        script.find(needle).unwrap_or(usize::MAX)
    }

    #[test]
    fn printed_arguments_are_data_arguments_inside_quotes_and_words() {
        let script = indoc! {r#"
            echo "${{ inputs.a }}" x${{ inputs.b }}
            printf '%s' ${{ inputs.c }}
        "#};
        let found = proofs(script);
        for needle in ["${{ inputs.a", "${{ inputs.b", "${{ inputs.c"] {
            assert!(
                found.is_data_argument_of_printing_command(start_of(script, needle)),
                "{needle}"
            );
        }
        assert!(
            found.is_whole_literal_argument_of_static_command(start_of(script, "${{ inputs.a"))
        );
        assert!(
            !found.is_whole_literal_argument_of_static_command(start_of(script, "${{ inputs.b"))
        );
        assert!(
            found.is_whole_literal_argument_of_static_command(start_of(script, "${{ inputs.c"))
        );
    }

    #[test]
    fn commands_and_expanding_words_prove_nothing() {
        let script = indoc! {r#"
            ${{ inputs.tool }} ${{ inputs.a }}
            ls "$HOME/${{ inputs.b }}"
            cat ${{ inputs.c }}
            ${{ inputs.d }}
        "#};
        let found = proofs(script);
        for needle in [
            "${{ inputs.a",
            "${{ inputs.b",
            "${{ inputs.tool",
            "${{ inputs.d",
        ] {
            let start = start_of(script, needle);
            assert!(
                !found.is_data_argument_of_printing_command(start),
                "{needle}"
            );
            assert!(
                !found.is_whole_literal_argument_of_static_command(start),
                "{needle}"
            );
        }
        let cat = start_of(script, "${{ inputs.c");
        assert!(!found.is_data_argument_of_printing_command(cat));
        assert!(found.is_whole_literal_argument_of_static_command(cat));
    }

    #[test]
    fn globs_and_single_quotes_stay_literal_and_dollar_quotes_do_not() {
        let script = "ls *.go${{ inputs.a }} '${{ inputs.b }}' $'${{ inputs.c }}'\n";
        let found = proofs(script);
        assert!(
            found.is_whole_literal_argument_of_static_command(start_of(script, "${{ inputs.b"))
        );
        assert!(
            !found.is_whole_literal_argument_of_static_command(start_of(script, "${{ inputs.a"))
        );
        assert!(
            !found.is_whole_literal_argument_of_static_command(start_of(script, "${{ inputs.c"))
        );
    }

    #[test]
    fn unparsable_scripts_and_templates_prove_nothing() {
        for script in [
            "echo ${{ inputs.a\n",
            "echo ${{ inputs.a + }}\n",
            "echo \"${{ inputs.a }}\n",
            "echo plain\n",
        ] {
            assert_eq!(proofs(script), ShellArgumentProofs::default(), "{script:?}");
        }
    }

    #[test]
    fn sh_dialect_and_tabs_keep_byte_offsets() {
        let script = "\tif true; then echo \"é ${{ inputs.a }}\"; fi\n";
        let found = prove_shell_arguments(script, ShellDialect::Sh);
        assert!(found.is_data_argument_of_printing_command(start_of(script, "${{ inputs.a")));
    }
}
