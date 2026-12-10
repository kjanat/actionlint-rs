use std::ops::Range;

use actionlint_expression_syntax::scan_template_expressions;
use rshellcheck_core::ast::{Dashed, InnerToken, Quoted, Token};
use rshellcheck_core::interface::PositionMap;

use actionlint_plugin_sdk::types::ShellDialect;

use crate::runner_file_writes::RunnerFile;
use crate::shell_script_parsing::{ShellScriptFailsToParse, parsed_shell_script, shell_of};
use crate::shellcheck_diagnosis::byte_offset_of;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StandardOutputLine {
    pub text: String,
    pub byte_range: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StandardOutputRest {
    Nothing,
    OutputOutsideTheLiteralForms,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LiteralStandardOutput {
    HoldsATemplate,
    Lines {
        lines: Vec<StandardOutputLine>,
        rest: StandardOutputRest,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OutputFragment {
    text: String,
    byte_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunnerFileWrite {
    pub(crate) file: RunnerFile,
    pub(crate) text: String,
    pub(crate) appends: bool,
    pub(crate) destination_byte_range: Range<usize>,
}

pub(crate) struct StatementOutput {
    standard_output: Vec<OutputFragment>,
    pub(crate) writes: Vec<RunnerFileWrite>,
}

pub(crate) enum LiteralStatementsEnd {
    EndOfTheScript,
    Exit,
    StatementOutsideTheLiteralForms,
}

pub(crate) enum LiteralStatements {
    HoldsATemplate,
    Evaluated {
        statements: Vec<StatementOutput>,
        end: LiteralStatementsEnd,
    },
}

struct Evaluator<'text> {
    text: &'text str,
    positions: &'text PositionMap,
}

pub(crate) fn literal_standard_output(
    text: &str,
    dialect: ShellDialect,
) -> Result<LiteralStandardOutput, ShellScriptFailsToParse> {
    let (statements, end) = match literal_statements(text, dialect)? {
        LiteralStatements::HoldsATemplate => return Ok(LiteralStandardOutput::HoldsATemplate),
        LiteralStatements::Evaluated { statements, end } => (statements, end),
    };
    let rest = match end {
        LiteralStatementsEnd::EndOfTheScript | LiteralStatementsEnd::Exit => {
            StandardOutputRest::Nothing
        }
        LiteralStatementsEnd::StatementOutsideTheLiteralForms => {
            StandardOutputRest::OutputOutsideTheLiteralForms
        }
    };
    let fragments: Vec<OutputFragment> = statements
        .into_iter()
        .flat_map(|statement| statement.standard_output)
        .collect();
    Ok(LiteralStandardOutput::Lines {
        lines: standard_output_lines(&fragments, rest),
        rest,
    })
}

/// The runner reads the output of a step in lines that end at a line feed, a carriage return,
/// or both together.
///
/// - [`literalOutputLines` in `stdout.go`, line 348][output-lines]
///
/// [output-lines]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/scripts/stdout.go#L348
fn standard_output_lines(
    fragments: &[OutputFragment],
    rest: StandardOutputRest,
) -> Vec<StandardOutputLine> {
    let mut lines = Vec::new();
    let mut pending: Option<StandardOutputLine> = None;
    let mut after_carriage_return = false;
    for fragment in fragments {
        let mut text = fragment.text.as_str();
        while !text.is_empty() {
            if after_carriage_return {
                after_carriage_return = false;
                if let Some(after_line_feed) = text.strip_prefix('\n') {
                    text = after_line_feed;
                    continue;
                }
            }
            let line = pending.get_or_insert_with(|| StandardOutputLine {
                text: String::new(),
                byte_range: fragment.byte_range.clone(),
            });
            let Some(end) = text.find(['\r', '\n']) else {
                line.text.push_str(text);
                break;
            };
            line.text.push_str(&text[..end]);
            lines.extend(pending.take());
            after_carriage_return = text[end..].starts_with('\r');
            text = &text[end + 1..];
        }
    }
    match rest {
        StandardOutputRest::Nothing => lines.extend(pending),
        StandardOutputRest::OutputOutsideTheLiteralForms => {}
    }
    lines
}

pub(crate) fn literal_statements(
    text: &str,
    dialect: ShellDialect,
) -> Result<LiteralStatements, ShellScriptFailsToParse> {
    if !scan_template_expressions(text)
        .terminated_expressions
        .is_empty()
    {
        return Ok(LiteralStatements::HoldsATemplate);
    }
    let (root, positions) = parsed_shell_script(text, shell_of(dialect))?;
    let evaluator = Evaluator {
        text,
        positions: &positions,
    };
    let mut statements = Vec::new();
    for statement in script_statements(&root) {
        if is_literal_exit(statement) {
            return Ok(LiteralStatements::Evaluated {
                statements,
                end: LiteralStatementsEnd::Exit,
            });
        }
        let Some(output) = evaluator.statement(statement, None) else {
            return Ok(LiteralStatements::Evaluated {
                statements,
                end: LiteralStatementsEnd::StatementOutsideTheLiteralForms,
            });
        };
        statements.push(output);
    }
    Ok(LiteralStatements::Evaluated {
        statements,
        end: LiteralStatementsEnd::EndOfTheScript,
    })
}

fn script_statements(root: &Token) -> Vec<&Token> {
    let mut token = root;
    while let InnerToken::T_Annotation {
        token: annotated, ..
    } = token.inner()
    {
        token = annotated;
    }
    if let InnerToken::T_Script { commands, .. } = token.inner() {
        commands.iter().collect()
    } else {
        vec![token]
    }
}

fn is_literal_exit(statement: &Token) -> bool {
    let mut token = statement;
    loop {
        if let InnerToken::T_Annotation { token: inner, .. } = token.inner() {
            token = inner;
        } else if let InnerToken::T_Pipeline { commands, .. } = token.inner()
            && let [command] = commands.as_slice()
        {
            token = command;
        } else if let InnerToken::T_Redirecting { redirs, cmd } = token.inner()
            && redirs.is_empty()
        {
            token = cmd;
        } else {
            break;
        }
    }
    let InnerToken::T_SimpleCommand { assignments, words } = token.inner() else {
        return false;
    };
    let Some((name, arguments)) = words.split_first() else {
        return false;
    };
    assignments.is_empty()
        && literal_word(name).is_some_and(|name| name == "exit")
        && match arguments {
            [] => true,
            [status] => literal_word(status).is_some_and(|status| {
                !status.is_empty() && status.bytes().all(|byte| byte.is_ascii_digit())
            }),
            [_, _, ..] => false,
        }
}

fn text_of(fragments: &[OutputFragment]) -> String {
    fragments
        .iter()
        .map(|fragment| fragment.text.as_str())
        .collect()
}

impl Evaluator<'_> {
    fn byte_range_of(&self, token: &Token) -> Option<Range<usize>> {
        let (start, end) = self.positions.get(&token.id)?;
        let start = byte_offset_of(self.text, start)?;
        let end = byte_offset_of(self.text, end)?.max(start);
        Some(start..end)
    }

    fn statement(
        &self,
        token: &Token,
        input: Option<&[OutputFragment]>,
    ) -> Option<StatementOutput> {
        if let InnerToken::T_Annotation { token, .. } = token.inner() {
            self.statement(token, input)
        } else if let InnerToken::T_Pipeline { commands, .. } = token.inner() {
            self.pipeline(commands, input)
        } else if let InnerToken::T_Redirecting { redirs, cmd } = token.inner() {
            self.redirected(redirs, cmd, input)
        } else {
            None
        }
    }

    fn pipeline(
        &self,
        commands: &[Token],
        input: Option<&[OutputFragment]>,
    ) -> Option<StatementOutput> {
        let (last, earlier) = commands.split_last()?;
        let mut piped: Option<Vec<OutputFragment>> = input.map(<[OutputFragment]>::to_vec);
        for command in earlier {
            let output = self.statement(command, piped.as_deref())?;
            if !output.writes.is_empty() {
                return None;
            }
            piped = Some(output.standard_output);
        }
        self.statement(last, piped.as_deref())
    }

    fn redirected(
        &self,
        redirections: &[Token],
        command: &Token,
        input: Option<&[OutputFragment]>,
    ) -> Option<StatementOutput> {
        let mut input = input.map(<[OutputFragment]>::to_vec);
        let mut destination: Option<(RunnerFile, bool, Range<usize>)> = None;
        for redirection in redirections {
            let InnerToken::T_FdRedirect { fd, target } = redirection.inner() else {
                return None;
            };
            if let InnerToken::T_HereDoc {
                dashed: Dashed::Undashed,
                quoted,
                body,
                ..
            } = target.inner()
            {
                if !(fd.is_empty() || fd == "0") {
                    return None;
                }
                input = Some(vec![OutputFragment {
                    text: literal_here_document(*quoted, body)?,
                    byte_range: self.byte_range_of(redirection)?,
                }]);
            } else if let InnerToken::T_IoFile { op, file } = target.inner() {
                let appends = if let InnerToken::T_DGREAT = op.inner() {
                    true
                } else if let InnerToken::T_Greater = op.inner() {
                    false
                } else {
                    return None;
                };
                if !(fd.is_empty() || fd == "1") || destination.is_some() {
                    return None;
                }
                let runner_file = runner_file_of_word(file)?;
                destination = Some((runner_file, appends, self.byte_range_of(file)?));
            } else {
                return None;
            }
        }
        let output = if let InnerToken::T_SimpleCommand { assignments, words } = command.inner() {
            if !assignments.is_empty() {
                return None;
            }
            self.simple_command(words, input.as_deref())?
        } else if let InnerToken::T_BraceGroup(statements) = command.inner() {
            if input.is_some() {
                return None;
            }
            let mut group = StatementOutput {
                standard_output: Vec::new(),
                writes: Vec::new(),
            };
            for statement in statements {
                let output = self.statement(statement, None)?;
                group.standard_output.extend(output.standard_output);
                group.writes.extend(output.writes);
            }
            group
        } else {
            return None;
        };
        let Some((file, appends, destination_byte_range)) = destination else {
            return Some(output);
        };
        if !output.writes.is_empty() {
            return None;
        }
        Some(StatementOutput {
            standard_output: Vec::new(),
            writes: vec![RunnerFileWrite {
                file,
                text: text_of(&output.standard_output),
                appends,
                destination_byte_range,
            }],
        })
    }

    fn simple_command(
        &self,
        words: &[Token],
        input: Option<&[OutputFragment]>,
    ) -> Option<StatementOutput> {
        let (name, arguments) = words.split_first()?;
        let name_byte_range = self.byte_range_of(name)?;
        let name = literal_word(name)?;
        let printed = |standard_output: Vec<OutputFragment>| StatementOutput {
            standard_output,
            writes: Vec::new(),
        };
        if name == "tee" {
            let input = input?;
            let (appends, arguments) = match arguments.split_first() {
                Some((first, rest))
                    if literal_word(first)
                        .is_some_and(|word| word == "-a" || word == "--append") =>
                {
                    (true, rest)
                }
                Some(_) | None => (false, arguments),
            };
            return match arguments {
                [] => Some(printed(input.to_vec())),
                [destination] => Some(StatementOutput {
                    standard_output: input.to_vec(),
                    writes: vec![RunnerFileWrite {
                        file: runner_file_of_word(destination)?,
                        text: text_of(input),
                        appends,
                        destination_byte_range: self.byte_range_of(destination)?,
                    }],
                }),
                [_, _, ..] => None,
            };
        }
        let values: Vec<String> = arguments.iter().map(literal_word).collect::<Option<_>>()?;
        let arguments_byte_range = match (arguments.first(), arguments.last()) {
            (Some(first), Some(last)) => {
                self.byte_range_of(first)?.start..self.byte_range_of(last)?.end
            }
            (None, _) | (_, None) => name_byte_range,
        };
        let fragment = |text: String| {
            vec![OutputFragment {
                text,
                byte_range: arguments_byte_range.clone(),
            }]
        };
        match name.as_str() {
            ":" | "true" => values.is_empty().then(|| printed(Vec::new())),
            "set" => prints_nothing_under_set_options(&values).then(|| printed(Vec::new())),
            "cat" => values
                .is_empty()
                .then(|| input.map(|input| printed(input.to_vec())))
                .flatten(),
            "echo" => {
                let takes_an_option = values.first().is_some_and(|first| first.starts_with('-'));
                let has_a_backslash = values.iter().any(|value| value.contains('\\'));
                (!takes_an_option && !has_a_backslash)
                    .then(|| printed(fragment(format!("{}\n", values.join(" ")))))
            }
            "printf" => literal_printf(&values).map(|text| printed(fragment(text))),
            _ => None,
        }
    }
}

/// `set` without arguments prints every shell variable. The options `e`, `u`, `x`, `errexit`,
/// `nounset`, `pipefail` and `xtrace` print nothing on standard output and leave the following
/// commands to run.
///
/// - [`set` in the Bash manual][bash-set]
///
/// [bash-set]: https://www.gnu.org/software/bash/manual/html_node/The-Set-Builtin.html
fn prints_nothing_under_set_options(values: &[String]) -> bool {
    let mut values = values.iter();
    let mut has_an_option = false;
    while let Some(value) = values.next() {
        has_an_option = true;
        let Some(letters) = value.strip_prefix('-').or_else(|| value.strip_prefix('+')) else {
            return false;
        };
        let (flags, names_an_option) = match letters.strip_suffix('o') {
            Some(flags) => (flags, true),
            None => (letters, false),
        };
        if !flags.chars().all(|letter| "eux".contains(letter)) {
            return false;
        }
        if names_an_option {
            let Some(name) = values.next() else {
                return false;
            };
            if !["errexit", "nounset", "pipefail", "xtrace"].contains(&name.as_str()) {
                return false;
            }
        } else if flags.is_empty() {
            return false;
        }
    }
    has_an_option
}

/// Bash and POSIX sh repeat these formats for each argument, and print a lone format with its
/// escapes replaced.
///
/// - [`output_file.go`, line 258][literal-printf]
///
/// [literal-printf]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/scripts/output_file.go#L258
fn literal_printf(values: &[String]) -> Option<String> {
    let (format, arguments) = values.split_first()?;
    if format.starts_with('-') {
        return None;
    }
    match (format.as_str(), arguments.is_empty()) {
        (_, true) => printf_format_without_arguments(format),
        ("%s", false) => Some(arguments.concat()),
        ("%s\\n", false) => Some(format!("{}\n", arguments.join("\n"))),
        (_, false) => None,
    }
}

fn printf_format_without_arguments(format: &str) -> Option<String> {
    let mut output = String::new();
    let mut characters = format.chars();
    while let Some(character) = characters.next() {
        let replacement = match character {
            '%' => match characters.next()? {
                '%' => '%',
                _ => return None,
            },
            '\\' => match characters.next()? {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                '\\' => '\\',
                _ => return None,
            },
            other => other,
        };
        output.push(replacement);
    }
    Some(output)
}

fn literal_here_document(quoted: Quoted, body: &[Token]) -> Option<String> {
    let mut text = String::new();
    for part in body {
        let InnerToken::T_Literal(literal) = part.inner() else {
            return None;
        };
        if quoted == Quoted::Unquoted && literal.contains('\\') {
            return None;
        }
        text.push_str(literal);
    }
    Some(text)
}

fn literal_word(word: &Token) -> Option<String> {
    let InnerToken::T_NormalWord(parts) = word.inner() else {
        return None;
    };
    let mut text = String::new();
    for (index, part) in parts.iter().enumerate() {
        if let InnerToken::T_Literal(literal) = part.inner() {
            let expands = literal.contains('\\') || (index == 0 && literal.starts_with('~'));
            if expands {
                return None;
            }
            text.push_str(literal);
        } else if let InnerToken::T_SingleQuoted(quoted) = part.inner() {
            text.push_str(quoted);
        } else if let InnerToken::T_DoubleQuoted(inner) = part.inner() {
            for inner_part in inner {
                let InnerToken::T_Literal(literal) = inner_part.inner() else {
                    return None;
                };
                if literal.contains('\\') {
                    return None;
                }
                text.push_str(literal);
            }
        } else {
            return None;
        }
    }
    Some(text)
}

fn runner_file_of_word(word: &Token) -> Option<RunnerFile> {
    let InnerToken::T_NormalWord(parts) = word.inner() else {
        return None;
    };
    let [quoted] = parts.as_slice() else {
        return None;
    };
    let InnerToken::T_DoubleQuoted(inner) = quoted.inner() else {
        return None;
    };
    let [expansion] = inner.as_slice() else {
        return None;
    };
    let InnerToken::T_DollarBraced { op, .. } = expansion.inner() else {
        return None;
    };
    let name = literal_word(op)?;
    RunnerFile::ALL
        .into_iter()
        .find(|file| file.variable_name() == name)
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::*;

    fn output_of(text: &str) -> LiteralStandardOutput {
        literal_standard_output(text, ShellDialect::Bash).unwrap()
    }

    fn printed_lines(script: &str) -> (Vec<(String, &str)>, StandardOutputRest) {
        let LiteralStandardOutput::Lines { lines, rest } = output_of(script) else {
            panic!("{script:?} holds a template");
        };
        let lines = lines
            .into_iter()
            .map(|line| (line.text, &script[line.byte_range]))
            .collect();
        (lines, rest)
    }

    fn line<'script>(text: &str, source: &'script str) -> (String, &'script str) {
        (text.to_owned(), source)
    }

    #[test]
    fn literal_commands_print_lines_at_their_arguments() {
        let script = indoc! {r#"
            set -euo pipefail
            echo "::notice::a" 'b'
            printf 'c'
            echo d
            echo e=1 >> "$GITHUB_OUTPUT"
            echo f | tee -a "$GITHUB_ENV"
            { echo g; }
        "#};
        similar_asserts::assert_eq!(
            actual: printed_lines(script),
            expected: (
                vec![
                    line("::notice::a b", r#""::notice::a" 'b'"#),
                    line("cd", "'c'"),
                    line("f", "f"),
                    line("g", "g"),
                ],
                StandardOutputRest::Nothing,
            )
        );
    }

    #[test]
    fn carriage_returns_and_line_feeds_end_lines() {
        let argument = r"'a\r\nb\rc'";
        similar_asserts::assert_eq!(
            actual: printed_lines("printf 'a\\r\\nb\\rc'\n"),
            expected: (
                vec![line("a", argument), line("b", argument), line("c", argument)],
                StandardOutputRest::Nothing,
            )
        );
    }

    #[test]
    fn a_here_document_prints_through_cat() {
        let script = indoc! {r#"
            cat <<'EOF'
            ::warning::$x
            EOF
        "#};
        similar_asserts::assert_eq!(
            actual: printed_lines(script),
            expected: (
                vec![line("::warning::$x", "<<'EOF'")],
                StandardOutputRest::Nothing,
            )
        );
    }

    #[test]
    fn exit_ends_the_output_and_other_statements_end_the_literal_forms() {
        let scripts = [
            indoc! {"
                echo a
                exit 0
                echo b
            "},
            indoc! {"
                echo a
                printf b
                make
                echo c
            "},
            "set\n",
            "set -n\n",
            "set -v\n",
            "set -o noexec\n",
            "set -o\n",
            "exit $status\n",
            "exit 1 2\n",
            "exit 0 >&2\n",
        ];
        let printed: Vec<_> = scripts
            .into_iter()
            .map(|script| (script, printed_lines(script)))
            .collect();
        let unknown_output = (vec![], StandardOutputRest::OutputOutsideTheLiteralForms);
        similar_asserts::assert_eq!(
            actual: printed,
            expected: [
                (scripts[0], (vec![line("a", "a")], StandardOutputRest::Nothing)),
                (
                    scripts[1],
                    (
                        vec![line("a", "a")],
                        StandardOutputRest::OutputOutsideTheLiteralForms
                    )
                ),
                (scripts[2], unknown_output.clone()),
                (scripts[3], unknown_output.clone()),
                (scripts[4], unknown_output.clone()),
                (scripts[5], unknown_output.clone()),
                (scripts[6], unknown_output.clone()),
                (scripts[7], unknown_output.clone()),
                (scripts[8], unknown_output.clone()),
                (scripts[9], unknown_output),
            ]
        );
        similar_asserts::assert_eq!(
            actual: output_of("echo '${{ inputs.a }}'\n"),
            expected: LiteralStandardOutput::HoldsATemplate
        );
        similar_asserts::assert_eq!(
            actual: literal_standard_output("echo \"a\n", ShellDialect::Sh),
            expected: Err(ShellScriptFailsToParse)
        );
    }

    #[test]
    fn printf_formats_replace_their_escapes_or_end_the_literal_forms() {
        let printed = |arguments: &[&str]| {
            literal_printf(
                &arguments
                    .iter()
                    .map(|argument| (*argument).to_owned())
                    .collect::<Vec<_>>(),
            )
        };
        similar_asserts::assert_eq!(
            actual: printed(&["a\\tb\\r\\\\%%\\n"]),
            expected: Some("a\tb\r\\%\n".to_owned())
        );
        similar_asserts::assert_eq!(actual: printed(&["%s", "a", "b"]), expected: Some("ab".to_owned()));
        similar_asserts::assert_eq!(
            actual: printed(&["%s\\n", "a", "b"]),
            expected: Some(
                indoc! {"
                a
                b
            "}
                .to_owned()
            )
        );
        for arguments in [
            &["%d", "1"][..],
            &["-v", "x"],
            &["%"],
            &["%d"],
            &["\\"],
            &["\\x"],
            &[],
        ] {
            similar_asserts::assert_eq!(actual: printed(arguments), expected: None, "{arguments:?}");
        }
    }
}
