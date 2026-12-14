use std::ops::Range;

use actionlint_expression_syntax::scan_template_expressions;
use rshellcheck_core::analyzer_lib::{StackData, make_parameters_ext};
use rshellcheck_core::ast::{InnerToken, Token};
use rshellcheck_core::ast_lib::get_literal_string;
use rshellcheck_core::interface::{ExtendedAnalysisMode, PositionMap};
use rshellcheck_core::parser::parse_script_with;
use rshellcheck_core::{Severity, Shell};

use crate::shell_dialect::ShellDialect;
use crate::shellcheck_positions::byte_offset_of;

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
    let parameters = make_parameters_ext(
        root,
        positions,
        Some(shell),
        None,
        Some(ExtendedAnalysisMode::None),
    );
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
                let byte_range = [token, base].into_iter().find_map(|placed| {
                    let token_range = byte_range_of(&masked, positions, placed)?;
                    Some(name_range(&masked, placed, &token_range, name).unwrap_or(token_range))
                });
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
        similar_asserts::assert_eq!(
            actual: read_texts(text, &uses, "HEAD_REF"),
            expected: text
                .match_indices("HEAD_REF")
                .map(|(start, name)| (name, start))
                .collect::<Vec<_>>()
        );
        similar_asserts::assert_eq!(
            actual: (
                uses.reads_without_a_name_span,
                uses.assignments,
                uses.reads_by_computed_name,
            ),
            expected: (vec![], vec![], vec![])
        );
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
        similar_asserts::assert_eq!(actual: read_texts(text, &uses, "HEAD_REF"), expected: []);
        similar_asserts::assert_eq!(actual: uses.reads_without_a_name_span, expected: []);
    }

    #[test]
    fn templates_are_masked_without_moving_the_reads_after_them() {
        let text = "echo \"${{ github.head_ref }}\" \"$HEAD_REF\"\n";
        let uses = uses_of(text);
        similar_asserts::assert_eq!(
            actual: read_texts(text, &uses, "HEAD_REF"),
            expected: [("HEAD_REF", text.find("HEAD_REF\"").unwrap())]
        );
    }

    #[test]
    fn assignments_declarations_reads_and_unset_are_assignments() {
        let scripts = [
            "HEAD_REF=x\n",
            "f() { local HEAD_REF; }\n",
            "read -r HEAD_REF\n",
            "export HEAD_REF=x\n",
            ": \"${HEAD_REF:=x}\"\n",
            "(( HEAD_REF++ ))\n",
            "unset HEAD_REF\n",
            "unset -v HEAD_REF\n",
            "HEAD_REF+=x\n",
        ];
        let assigned: Vec<_> = scripts
            .into_iter()
            .map(|script| {
                let names: Vec<(String, &str)> = uses_of(script)
                    .assignments
                    .into_iter()
                    .map(|assignment| (assignment.name, &script[assignment.byte_range]))
                    .collect();
                (script, names)
            })
            .collect();
        let head_ref = |text| vec![("HEAD_REF".to_owned(), text)];
        similar_asserts::assert_eq!(
            actual: assigned,
            expected: [
                (scripts[0], head_ref("HEAD_REF")),
                (scripts[1], head_ref("HEAD_REF")),
                (scripts[2], head_ref("HEAD_REF")),
                (scripts[3], head_ref("HEAD_REF")),
                (scripts[4], head_ref("HEAD_REF")),
                (scripts[5], head_ref("HEAD_REF")),
                (scripts[6], head_ref("HEAD_REF")),
                (scripts[7], head_ref("HEAD_REF")),
                (scripts[8], head_ref("HEAD_REF")),
            ]
        );
    }

    #[test]
    fn a_read_and_an_assignment_cover_only_the_variable_name() {
        let scripts = [
            "echo \"$HEAD_REF\"\n",
            "HEAD_REF=x\n",
            ": \"${HEAD_REF:=x}\"\n",
            ": \"${HEAD_REF=x}\"\n",
        ];
        let before_and_under = |script: &'static str, occurrences: Vec<ShellVariableOccurrence>| {
            occurrences
                .into_iter()
                .map(|occurrence| {
                    (
                        &script[..occurrence.byte_range.start],
                        &script[occurrence.byte_range],
                    )
                })
                .collect::<Vec<_>>()
        };
        let actual: Vec<_> = scripts
            .into_iter()
            .map(|script| {
                let uses = uses_of(script);
                (
                    script,
                    before_and_under(script, uses.reads),
                    before_and_under(script, uses.assignments),
                )
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: actual,
            expected: [
                (scripts[0], vec![("echo \"$", "HEAD_REF")], vec![]),
                (scripts[1], vec![], vec![("", "HEAD_REF")]),
                (scripts[2], vec![(": \"${", "HEAD_REF")], vec![(": \"${", "HEAD_REF")]),
                (scripts[3], vec![(": \"${", "HEAD_REF")], vec![(": \"${", "HEAD_REF")]),
            ]
        );
    }

    fn computed_name_reads(script: &str) -> Vec<(&'static str, Option<String>, &str)> {
        uses_of(script)
            .reads_by_computed_name
            .into_iter()
            .map(|read| match read {
                ShellReadByComputedName::IndirectExpansion { byte_range } => {
                    ("indirect expansion", None, &script[byte_range])
                }
                ShellReadByComputedName::CommandReadingVariablesByName {
                    command,
                    byte_range,
                } => (
                    "command reading variables by name",
                    Some(command),
                    &script[byte_range],
                ),
                ShellReadByComputedName::VariableListing {
                    command,
                    byte_range,
                } => ("variable listing", Some(command), &script[byte_range]),
                ShellReadByComputedName::UnsetOfAComputedName { byte_range } => {
                    ("unset of a computed name", None, &script[byte_range])
                }
            })
            .collect()
    }

    #[test]
    fn indirect_expansions_and_commands_that_read_names_are_reported() {
        let scripts = [
            "echo \"${!name}\"\n",
            "echo \"${!HEAD*}\"\n",
            "eval x\n",
            "printenv x\n",
            "env x\n",
            "envsubst x\n",
            "builtin declare -p\n",
            "set\n",
            indoc! {r#"
                set -e
                declare -x A=1
                echo env
                builtin
                "$run" env
            "#},
        ];
        let reads: Vec<_> = scripts
            .into_iter()
            .map(|script| (script, computed_name_reads(script)))
            .collect();
        similar_asserts::assert_eq!(
            actual: reads,
            expected: [
                (
                    scripts[0],
                    vec![("indirect expansion", None, "${!name}")]
                ),
                (
                    scripts[1],
                    vec![("indirect expansion", None, "${!HEAD*}")]
                ),
                (
                    scripts[2],
                    vec![(
                        "command reading variables by name",
                        Some("eval".to_owned()),
                        "eval x"
                    )]
                ),
                (
                    scripts[3],
                    vec![(
                        "command reading variables by name",
                        Some("printenv".to_owned()),
                        "printenv x"
                    )]
                ),
                (
                    scripts[4],
                    vec![(
                        "command reading variables by name",
                        Some("env".to_owned()),
                        "env x"
                    )]
                ),
                (
                    scripts[5],
                    vec![(
                        "command reading variables by name",
                        Some("envsubst".to_owned()),
                        "envsubst x"
                    )]
                ),
                (
                    scripts[6],
                    vec![(
                        "variable listing",
                        Some("declare".to_owned()),
                        "builtin declare -p"
                    )]
                ),
                (
                    scripts[7],
                    vec![("variable listing", Some("set".to_owned()), "set")]
                ),
                (scripts[8], vec![]),
            ]
        );
    }

    #[test]
    fn an_unset_of_a_computed_name_is_a_read_by_computed_name() {
        let script = "unset -v \"$name\" HEAD_REF\n";
        let assignments: Vec<(String, &str)> = uses_of(script)
            .assignments
            .into_iter()
            .map(|assignment| (assignment.name, &script[assignment.byte_range]))
            .collect();
        similar_asserts::assert_eq!(
            actual: (computed_name_reads(script), assignments),
            expected: (
                vec![("unset of a computed name", None, "\"$name\"")],
                vec![("HEAD_REF".to_owned(), "HEAD_REF")],
            )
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
        similar_asserts::assert_eq!(
            actual: uses,
            expected: ShellVariableUses {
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
        let scripts = ["[[ -v HEAD_REF ]]\n", "HEAD_REF+=x\n"];
        let reads: Vec<_> = scripts
            .into_iter()
            .map(|script| {
                let reads: Vec<(String, &str)> = uses_of(script)
                    .reads_without_a_name_span
                    .into_iter()
                    .map(|read| (read.name, &script[read.byte_range]))
                    .collect();
                (script, reads)
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: reads,
            expected: [
                (scripts[0], vec![("HEAD_REF".to_owned(), "HEAD_REF")]),
                (scripts[1], vec![("HEAD_REF".to_owned(), "HEAD_REF")]),
            ]
        );
    }

    #[test]
    fn an_indirect_expansion_reads_the_variable_that_holds_the_name() {
        let text = "echo \"${!HEAD_REF}\"\n";
        let uses = uses_of(text);
        similar_asserts::assert_eq!(
            actual: read_texts(text, &uses, "HEAD_REF"),
            expected: [("HEAD_REF", text.find("HEAD_REF").unwrap())]
        );
    }

    #[test]
    fn a_script_that_does_not_parse_names_the_place() {
        let script = indoc! {r#"
            echo "$HEAD_REF
            if x; then
        "#};
        let failure = shell_variable_uses(script, ShellDialect::Sh).unwrap_err();
        similar_asserts::assert_eq!(
            actual: (
                failure.code,
                &script[failure.byte_range.clone()],
                &script[failure.byte_range.start..],
            ),
            expected: (
                1073,
                "",
                indoc! {r#"
                    "$HEAD_REF
                    if x; then
                "#},
            )
        );
    }
}
