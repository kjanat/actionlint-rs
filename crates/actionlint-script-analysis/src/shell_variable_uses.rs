use std::ops::Range;

use actionlint_expression_syntax::scan_template_expressions;
use rshellcheck_core::analyzer_lib::{StackData, make_parameters_ext};
use rshellcheck_core::ast::{InnerToken, Token};
use rshellcheck_core::ast_lib::get_literal_string;
use rshellcheck_core::interface::PositionMap;
use rshellcheck_core::parser::parse_script_with;
use rshellcheck_core::{Severity, Shell};

use crate::script_diagnostics::ShellDialect;
use crate::shellcheck::byte_offset_of;

const COMMAND_PREFIXES: [&str; 2] = ["builtin", "command"];
const COMMANDS_READING_VARIABLES_BY_NAME: [&str; 4] = ["eval", "printenv", "env", "envsubst"];
const COMMANDS_LISTING_VARIABLES_WITH_P: [&str; 3] = ["declare", "typeset", "export"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellVariableOccurrence {
    pub name: String,
    pub byte_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellReadByComputedName {
    IndirectExpansion {
        byte_range: Range<usize>,
    },
    CommandReadingVariablesByName {
        command: String,
        byte_range: Range<usize>,
    },
    VariableListing {
        command: String,
        byte_range: Range<usize>,
    },
    UnsetOfAComputedName {
        byte_range: Range<usize>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnplacedShellUse {
    Read { name: String },
    Assignment { name: String },
    ReadByComputedName,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShellVariableUses {
    pub reads: Vec<ShellVariableOccurrence>,
    pub reads_without_a_name_span: Vec<ShellVariableOccurrence>,
    pub assignments: Vec<ShellVariableOccurrence>,
    pub reads_by_computed_name: Vec<ShellReadByComputedName>,
    pub unplaced: Vec<UnplacedShellUse>,
}

impl ShellVariableUses {
    fn add_reference(
        &mut self,
        text: &str,
        token: &Token,
        token_range: Option<Range<usize>>,
        name: &str,
    ) {
        let Some(token_range) = token_range else {
            self.unplaced.push(UnplacedShellUse::Read {
                name: name.to_owned(),
            });
            return;
        };
        match name_range(text, token, &token_range, name) {
            Some(byte_range) => self.reads.push(ShellVariableOccurrence {
                name: name.to_owned(),
                byte_range,
            }),
            None => self
                .reads_without_a_name_span
                .push(ShellVariableOccurrence {
                    name: name.to_owned(),
                    byte_range: token_range,
                }),
        }
    }

    fn add_assignment(&mut self, name: &str, byte_range: Option<Range<usize>>) {
        match byte_range {
            Some(byte_range) => self.assignments.push(ShellVariableOccurrence {
                name: name.to_owned(),
                byte_range,
            }),
            None => self.unplaced.push(UnplacedShellUse::Assignment {
                name: name.to_owned(),
            }),
        }
    }

    fn add_read_by_computed_name(
        &mut self,
        byte_range: Option<Range<usize>>,
        read: impl FnOnce(Range<usize>) -> ShellReadByComputedName,
    ) {
        match byte_range {
            Some(byte_range) => self.reads_by_computed_name.push(read(byte_range)),
            None => self.unplaced.push(UnplacedShellUse::ReadByComputedName),
        }
    }
}

enum CommandEffect<'token> {
    ReadsVariablesByName(String),
    ListsVariables(String),
    Unsets { word: &'token Token, name: String },
    UnsetsAComputedName { word: &'token Token },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellParseFailure {
    pub byte_range: Range<usize>,
    pub code: u32,
    pub description: String,
}

pub fn shell_variable_uses(
    text: &str,
    dialect: ShellDialect,
) -> Result<ShellVariableUses, ShellParseFailure> {
    let masked = text_with_masked_templates(text);
    let shell = shell_of(dialect);
    let (root, positions) = parsed_shell_script(&masked, shell)?;
    let parameters = make_parameters_ext(root, positions, Some(shell), None, Some(false));
    let positions = &parameters.token_positions;
    let mut uses = ShellVariableUses::default();
    for event in &parameters.variable_flow {
        match event {
            StackData::Reference(_, token, name) if !name.is_empty() => {
                uses.add_reference(
                    &masked,
                    token,
                    byte_range_of(&masked, positions, token),
                    name,
                );
            }
            StackData::Assignment(base, token, name, _) if !name.is_empty() => {
                let byte_range = byte_range_of(&masked, positions, token)
                    .or_else(|| byte_range_of(&masked, positions, base));
                uses.add_assignment(name, byte_range);
            }
            StackData::Reference(..)
            | StackData::Assignment(..)
            | StackData::StackScope(_)
            | StackData::StackScopeEnd => {}
        }
    }
    parameters.root.visit_preorder(&mut |token| {
        let byte_range = byte_range_of(&masked, positions, token);
        if let InnerToken::T_SimpleCommand { words, .. } = token.inner() {
            for effect in command_effects(words) {
                match effect {
                    CommandEffect::ReadsVariablesByName(command) => {
                        uses.add_read_by_computed_name(byte_range.clone(), |byte_range| {
                            ShellReadByComputedName::CommandReadingVariablesByName {
                                command,
                                byte_range,
                            }
                        });
                    }
                    CommandEffect::ListsVariables(command) => {
                        uses.add_read_by_computed_name(byte_range.clone(), |byte_range| {
                            ShellReadByComputedName::VariableListing {
                                command,
                                byte_range,
                            }
                        });
                    }
                    CommandEffect::Unsets { word, name } => {
                        uses.add_assignment(&name, byte_range_of(&masked, positions, word));
                    }
                    CommandEffect::UnsetsAComputedName { word } => {
                        uses.add_read_by_computed_name(
                            byte_range_of(&masked, positions, word),
                            |byte_range| ShellReadByComputedName::UnsetOfAComputedName {
                                byte_range,
                            },
                        );
                    }
                }
            }
        } else if let InnerToken::T_DollarBraced { braced: true, .. } = token.inner() {
            let indirect = byte_range.as_ref().map(|byte_range| {
                masked
                    .get(byte_range.clone())
                    .is_some_and(|expansion| expansion.starts_with("${!"))
            });
            match indirect {
                Some(true) | None => uses.add_read_by_computed_name(byte_range, |byte_range| {
                    ShellReadByComputedName::IndirectExpansion { byte_range }
                }),
                Some(false) => {}
            }
        }
    });
    Ok(uses)
}

fn command_effects(words: &[Token]) -> Vec<CommandEffect<'_>> {
    let literals: Vec<Option<String>> = words.iter().map(get_literal_string).collect();
    let Some(command_index) = literals.iter().position(|literal| {
        literal
            .as_deref()
            .is_none_or(|word| !COMMAND_PREFIXES.contains(&word))
    }) else {
        return Vec::new();
    };
    let Some(Some(command)) = literals.get(command_index) else {
        return Vec::new();
    };
    let arguments = literals.get(command_index + 1..).unwrap_or_default();
    if COMMANDS_READING_VARIABLES_BY_NAME.contains(&command.as_str()) {
        return vec![CommandEffect::ReadsVariablesByName(command.clone())];
    }
    let lists_with_p = COMMANDS_LISTING_VARIABLES_WITH_P.contains(&command.as_str())
        && arguments.iter().flatten().any(|argument| {
            argument
                .strip_prefix('-')
                .is_some_and(|flags| !flags.starts_with('-') && flags.contains('p'))
        });
    if lists_with_p || (command == "set" && arguments.is_empty()) {
        return vec![CommandEffect::ListsVariables(command.clone())];
    }
    if command != "unset" {
        return Vec::new();
    }
    words
        .iter()
        .zip(literals.iter())
        .skip(command_index + 1)
        .filter(|(_, literal)| !literal.as_deref().is_some_and(|word| word.starts_with('-')))
        .map(|(word, literal)| match literal {
            Some(name) => CommandEffect::Unsets {
                word,
                name: name.clone(),
            },
            None => CommandEffect::UnsetsAComputedName { word },
        })
        .collect()
}

pub(crate) fn parsed_shell_script(
    text: &str,
    shell: Shell,
) -> Result<(Token, PositionMap), ShellParseFailure> {
    let parsed = parse_script_with("", text, true, Some(shell));
    let failure = parsed
        .notes
        .iter()
        .find(|note| note.severity == Severity::ErrorC);
    let Some(root) = parsed.root.filter(|_| failure.is_none()) else {
        let note = failure.or(parsed.notes.first());
        let start = note
            .and_then(|note| byte_offset_of(text, &note.start))
            .unwrap_or_default();
        let end = note
            .and_then(|note| byte_offset_of(text, &note.end))
            .unwrap_or(start)
            .max(start);
        return Err(ShellParseFailure {
            byte_range: start..end,
            code: note
                .and_then(|note| u32::try_from(note.code).ok())
                .unwrap_or_default(),
            description: note.map(|note| note.message.clone()).unwrap_or_default(),
        });
    };
    Ok((root, parsed.positions))
}

pub(crate) fn shell_of(dialect: ShellDialect) -> Shell {
    match dialect {
        ShellDialect::Bash => Shell::Bash,
        ShellDialect::Sh => Shell::Sh,
    }
}

fn byte_range_of(text: &str, positions: &PositionMap, token: &Token) -> Option<Range<usize>> {
    let (start, end) = positions.get(&token.id)?;
    let start = byte_offset_of(text, start)?;
    let end = byte_offset_of(text, end)?.max(start);
    Some(start..end)
}

fn name_range(
    text: &str,
    token: &Token,
    token_range: &Range<usize>,
    name: &str,
) -> Option<Range<usize>> {
    let offset = if let InnerToken::TA_Variable { .. } = token.inner() {
        0
    } else if let InnerToken::T_DollarBraced { braced, .. } = token.inner() {
        let inner = text.get(token_range.start + 2..token_range.end)?;
        match (
            braced,
            inner.starts_with(['#', '!']) && !inner.starts_with(name),
        ) {
            (false, _) => 1,
            (true, true) => 3,
            (true, false) => 2,
        }
    } else {
        return None;
    };
    let start = token_range.start + offset;
    let range = start..start + name.len();
    (range.end <= token_range.end && text.get(range.clone()) == Some(name)).then_some(range)
}

fn text_with_masked_templates(text: &str) -> String {
    let mut masked = String::with_capacity(text.len());
    let mut copied_until = 0;
    for location in scan_template_expressions(text).terminated_expressions {
        let range =
            location.delimited_span.start().to_usize()..location.delimited_span.end().to_usize();
        masked.push_str(text.get(copied_until..range.start).unwrap_or_default());
        let template = text.get(range.clone()).unwrap_or_default();
        masked.extend(template.chars().flat_map(|character| match character {
            '\n' | '\r' => vec![character],
            other => vec!['_'; other.len_utf8()],
        }));
        copied_until = range.end;
    }
    masked.push_str(text.get(copied_until..).unwrap_or_default());
    masked
}

#[cfg(test)]
mod tests {
    use super::*;
    use indoc::indoc;

    fn uses_of(text: &str) -> ShellVariableUses {
        shell_variable_uses(text, ShellDialect::Bash).unwrap()
    }

    fn read_texts<'text>(
        text: &'text str,
        uses: &ShellVariableUses,
        name: &str,
    ) -> Vec<(&'text str, usize)> {
        uses.reads
            .iter()
            .filter(|read| read.name == name)
            .map(|read| (&text[read.byte_range.clone()], read.byte_range.start))
            .collect()
    }

    #[test]
    fn parameter_expansions_arithmetic_and_here_documents_name_the_variable() {
        let text = indoc! {r#"
            echo "$HEAD_REF" "${HEAD_REF#renovate/}" "${#HEAD_REF}" "${HEAD_REF:-x}"
            echo $(( HEAD_REF + 1 ))
            cat <<EOF
            ${HEAD_REF}
            EOF
        "#};
        let uses = uses_of(text);
        let starts: Vec<usize> = read_texts(text, &uses, "HEAD_REF")
            .into_iter()
            .map(|(name, start)| {
                assert_eq!(name, "HEAD_REF");
                start
            })
            .collect();
        let expected: Vec<usize> = text
            .match_indices("HEAD_REF")
            .map(|(start, _)| start)
            .collect();
        assert_eq!(starts, expected);
        assert!(uses.reads_without_a_name_span.is_empty());
        assert!(uses.assignments.is_empty());
        assert!(uses.reads_by_computed_name.is_empty());
    }

    #[test]
    fn single_quotes_comments_quoted_here_documents_and_jq_programs_are_text() {
        let text = indoc! {r#"
            echo '$HEAD_REF'
            # $HEAD_REF
            cat <<'EOF'
            $HEAD_REF
            EOF
            jq -n '$ENV.HEAD_REF | $HEAD_REF'
            echo "\$HEAD_REF"
        "#};
        let uses = uses_of(text);
        assert_eq!(read_texts(text, &uses, "HEAD_REF"), []);
        assert!(uses.reads_without_a_name_span.is_empty());
    }

    #[test]
    fn templates_are_masked_without_moving_the_reads_after_them() {
        let text = "echo \"${{ github.head_ref }}\" \"$HEAD_REF\"\n";
        let uses = uses_of(text);
        assert_eq!(
            read_texts(text, &uses, "HEAD_REF"),
            [("HEAD_REF", text.find("HEAD_REF\"").unwrap())]
        );
    }

    #[test]
    fn assignments_declarations_reads_and_unset_are_assignments() {
        for script in [
            "HEAD_REF=x\n",
            "f() { local HEAD_REF; }\n",
            "read -r HEAD_REF\n",
            "export HEAD_REF=x\n",
            ": \"${HEAD_REF:=x}\"\n",
            "(( HEAD_REF++ ))\n",
            "unset HEAD_REF\n",
            "unset -v HEAD_REF\n",
            "HEAD_REF+=x\n",
        ] {
            let uses = uses_of(script);
            assert!(
                uses.assignments
                    .iter()
                    .any(|assignment| assignment.name == "HEAD_REF"),
                "{script:?}: {uses:?}"
            );
        }
    }

    #[test]
    fn indirect_expansions_and_commands_that_read_names_are_reported() {
        let kinds = |script: &str| -> Vec<ShellReadByComputedName> {
            uses_of(script).reads_by_computed_name
        };
        assert!(matches!(
            kinds("echo \"${!name}\"\n").as_slice(),
            [ShellReadByComputedName::IndirectExpansion { byte_range }] if *byte_range == (6..14)
        ));
        assert!(matches!(
            kinds("echo \"${!HEAD*}\"\n").as_slice(),
            [ShellReadByComputedName::IndirectExpansion { .. }]
        ));
        for command in ["eval", "printenv", "env", "envsubst"] {
            let script = format!("{command} x\n");
            assert_eq!(
                kinds(&script),
                [ShellReadByComputedName::CommandReadingVariablesByName {
                    command: command.to_owned(),
                    byte_range: 0..script.len() - 1,
                }]
            );
        }
        assert_eq!(
            kinds("builtin declare -p\n"),
            [ShellReadByComputedName::VariableListing {
                command: "declare".to_owned(),
                byte_range: 0..18,
            }]
        );
        assert_eq!(
            kinds("set\n"),
            [ShellReadByComputedName::VariableListing {
                command: "set".to_owned(),
                byte_range: 0..3,
            }]
        );
        assert_eq!(
            kinds(indoc! {r#"
                set -e
                declare -x A=1
                echo env
                builtin
                "$run" env
            "#}),
            []
        );
    }

    #[test]
    fn an_unset_of_a_computed_name_is_a_read_by_computed_name() {
        let uses = uses_of("unset -v \"$name\" HEAD_REF\n");
        assert_eq!(
            uses.reads_by_computed_name,
            [ShellReadByComputedName::UnsetOfAComputedName { byte_range: 9..16 }]
        );
        assert_eq!(
            uses.assignments,
            [ShellVariableOccurrence {
                name: "HEAD_REF".to_owned(),
                byte_range: 17..25,
            }]
        );
    }

    #[test]
    fn a_use_without_a_source_position_is_kept_as_unplaced() {
        let text = "echo \"$HEAD_REF\"\n";
        let parsed = parse_script_with("", text, true, Some(Shell::Bash));
        let root = parsed.root.unwrap();
        let mut uses = ShellVariableUses::default();
        uses.add_reference(text, &root, None, "HEAD_REF");
        uses.add_assignment("HEAD_REF", None);
        uses.add_read_by_computed_name(None, |byte_range| {
            ShellReadByComputedName::IndirectExpansion { byte_range }
        });
        assert_eq!(
            uses,
            ShellVariableUses {
                unplaced: vec![
                    UnplacedShellUse::Read {
                        name: "HEAD_REF".to_owned()
                    },
                    UnplacedShellUse::Assignment {
                        name: "HEAD_REF".to_owned()
                    },
                    UnplacedShellUse::ReadByComputedName,
                ],
                ..ShellVariableUses::default()
            }
        );
    }

    #[test]
    fn a_test_of_a_name_and_an_append_are_reads_without_a_name_span() {
        let occurrence = |byte_range| {
            vec![ShellVariableOccurrence {
                name: "HEAD_REF".to_owned(),
                byte_range,
            }]
        };
        assert_eq!(
            uses_of("[[ -v HEAD_REF ]]\n").reads_without_a_name_span,
            occurrence(6..14)
        );
        assert_eq!(
            uses_of("HEAD_REF+=x\n").reads_without_a_name_span,
            occurrence(0..8)
        );
    }

    #[test]
    fn an_indirect_expansion_reads_the_variable_that_holds_the_name() {
        let text = "echo \"${!HEAD_REF}\"\n";
        let uses = uses_of(text);
        assert_eq!(read_texts(text, &uses, "HEAD_REF"), [("HEAD_REF", 9)]);
    }

    #[test]
    fn a_script_that_does_not_parse_names_the_place() {
        let script = indoc! {r#"
            echo "$HEAD_REF
            if x; then
        "#};
        let failure = shell_variable_uses(script, ShellDialect::Sh).unwrap_err();
        assert_eq!(
            failure,
            ShellParseFailure {
                byte_range: 5..5,
                code: 1073,
                description: "Couldn't parse this double quoted string. Fix to allow more checks."
                    .to_owned(),
            }
        );
    }
}
