use std::cmp::Reverse;
use std::ops::Range;

use actionlint_project_model::step_shells::ShellDialect;
use shuck_ast::Assignment;
use shuck_ast::BinaryOp;
use shuck_ast::Command;
use shuck_ast::DeclClause;
use shuck_ast::DeclOperand;
use shuck_ast::RedirectKind;
use shuck_ast::RedirectTarget;
use shuck_ast::Stmt;
use shuck_ast::Word;
use shuck_ast::normalize_command;
use shuck_ast::static_word_text;

use crate::scripts::run_script_variables::COMMANDS_RUNNING_THEIR_OPERAND;
use crate::scripts::run_script_variables::RunScriptReadingFailure;
use crate::scripts::run_script_variables::byte_range;
use crate::scripts::run_script_variables::command_operand;
use crate::scripts::run_script_variables::parse_shell_script;

/// One word of a command. A word with an expansion or a `${{ }}` has no static text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellCommandWord {
    pub static_text: Option<String>,
    pub byte_range: Range<usize>,
}

/// `NAME=value` before a command, on its own, or as an operand of `env`, `export` and `declare`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellCommandAssignment {
    pub name: String,
    pub byte_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellCommandInput {
    /// The command directly before the pipe, when no `<<<` replaces its output.
    Pipe {
        byte_range_of_the_printing_command: Range<usize>,
    },
    /// The word after `<<<`.
    HereString { byte_range: Range<usize> },
}

/// One command, with the program that a wrapper such as `exec`, `sudo`, `env` or `timeout` runs
/// as its first word. A command that only assigns variables has no words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellCommand {
    pub byte_range: Range<usize>,
    pub words: Vec<ShellCommandWord>,
    pub assignments: Vec<ShellCommandAssignment>,
    /// `sudo` or an option of a wrapper, such as `env -u NAME` or `env -C directory`, can take
    /// variables away from the program or change its directory.
    pub a_wrapper_can_change_the_environment: bool,
    pub standard_input: Option<ShellCommandInput>,
}

/// The commands of a bash or sh script in source order, those in functions and command
/// substitutions included.
pub fn read_shell_commands(
    script: &str,
    dialect: ShellDialect,
) -> Result<Vec<ShellCommand>, RunScriptReadingFailure> {
    let parsed = parse_shell_script(script, dialect)?;
    let mut commands = parsed.commands;
    commands.sort_by_key(|command| (command.byte_range.start, Reverse(command.byte_range.end)));
    for InputOfAStatement {
        first_byte_of_the_statement,
        input,
    } in parsed.statement_inputs
    {
        if let Some(command) = commands
            .iter_mut()
            .find(|command| command.byte_range.start == first_byte_of_the_statement)
            && !matches!(
                (&command.standard_input, &input),
                (
                    Some(ShellCommandInput::HereString { .. }),
                    ShellCommandInput::Pipe { .. }
                )
            )
        {
            command.standard_input = Some(input);
        }
    }
    for word in commands.iter_mut().flat_map(|command| &mut command.words) {
        let holds_a_template = parsed.template_ranges.iter().any(|template| {
            template.start < word.byte_range.end && word.byte_range.start < template.end
        });
        if holds_a_template {
            word.static_text = None;
        }
    }
    Ok(commands)
}

/// The input of the first command in a statement.
pub(crate) struct InputOfAStatement {
    first_byte_of_the_statement: usize,
    input: ShellCommandInput,
}

pub(crate) fn inputs_of_a_statement(statement: &Stmt, source: &str) -> Vec<InputOfAStatement> {
    let mut inputs: Vec<InputOfAStatement> = statement
        .redirects
        .iter()
        .filter_map(|redirect| match (&redirect.target, redirect.kind) {
            (RedirectTarget::Word(word), RedirectKind::HereString) => Some(InputOfAStatement {
                first_byte_of_the_statement: byte_range(statement.span).start,
                input: ShellCommandInput::HereString {
                    byte_range: byte_range(word.span),
                },
            }),
            (RedirectTarget::Word(_) | RedirectTarget::Heredoc(_), _) => None,
        })
        .collect();
    if let Command::Binary(binary) = &statement.command
        && let BinaryOp::Pipe | BinaryOp::PipeAll = binary.op
    {
        let printing = if let Command::Binary(earlier) = &binary.left.command
            && let BinaryOp::Pipe | BinaryOp::PipeAll = earlier.op
        {
            &earlier.right
        } else {
            &binary.left
        };
        let first_byte = printing.span.start.offset();
        let before_the_pipe = binary.op_span.start.offset();
        inputs.push(InputOfAStatement {
            first_byte_of_the_statement: byte_range(binary.right.span).start,
            input: ShellCommandInput::Pipe {
                byte_range_of_the_printing_command: first_byte
                    ..first_byte + source[first_byte..before_the_pipe].trim_end().len(),
            },
        });
    }
    inputs
}

pub(crate) fn shell_command_of(command: &Command, source: &str) -> Option<ShellCommand> {
    let (before_the_command, name): (&[Assignment], Range<usize>) = match command {
        Command::Simple(simple) => (&simple.assignments, byte_range(simple.name.span)),
        Command::Decl(declaration) => (
            &declaration.assignments,
            byte_range(declaration.variant_span),
        ),
        Command::Builtin(_)
        | Command::Binary(_)
        | Command::Compound(_)
        | Command::Function(_)
        | Command::AnonymousFunction(_) => return None,
    };
    let normalized = normalize_command(command, source);
    let operands = normalized
        .declaration
        .iter()
        .flat_map(|declaration| declaration.assignment_operands.iter().copied());
    let mut assignments: Vec<ShellCommandAssignment> = before_the_command
        .iter()
        .chain(operands)
        .map(|assignment| ShellCommandAssignment {
            name: assignment.target.name.as_str().to_owned(),
            byte_range: byte_range(assignment.span),
        })
        .collect();
    let words = if let Command::Decl(declaration) = command {
        words_of_a_declaration(declaration)
    } else {
        let (words, assignments_of_env) =
            words_of_the_program(command, &normalized.body_words, source);
        assignments.extend(assignments_of_env);
        words
    };
    if words.is_empty() && assignments.is_empty() {
        return None;
    }
    let a_wrapper_can_change_the_environment = matches!(command, Command::Simple(simple)
        if std::iter::once(&simple.name)
            .chain(&simple.args)
            .take_while(|word| {
                let program = words.first().map(|program| program.byte_range.start);
                Some(byte_range(word.span).start) != program
            })
            .filter_map(|word| static_word_text(word, source))
            .any(|word| matches!(word.as_ref(), "doas" | "sudo") || word.starts_with('-')));
    let written: Vec<Range<usize>> = std::iter::once(name)
        .chain(words.iter().map(|word| word.byte_range.clone()))
        .chain(
            assignments
                .iter()
                .map(|assignment| assignment.byte_range.clone()),
        )
        .filter(|part| !part.is_empty())
        .collect();
    Some(ShellCommand {
        byte_range: written.iter().map(|part| part.start).min()?
            ..written.iter().map(|part| part.end).max()?,
        words,
        assignments,
        a_wrapper_can_change_the_environment,
        standard_input: None,
    })
}

/// The name of the declaration builtin and the variables that it names without a value.
fn words_of_a_declaration(declaration: &DeclClause) -> Vec<ShellCommandWord> {
    let builtin = ShellCommandWord {
        static_text: Some(declaration.variant.as_str().to_owned()),
        byte_range: byte_range(declaration.variant_span),
    };
    let variables = declaration.operands.iter().filter_map(|operand| {
        if let DeclOperand::Name(reference) = operand {
            Some(ShellCommandWord {
                static_text: Some(reference.name.as_str().to_owned()),
                byte_range: byte_range(reference.span),
            })
        } else {
            None
        }
    });
    std::iter::once(builtin).chain(variables).collect()
}

/// The words from the program on that programs such as `timeout` and `env` run in the end, and the
/// variables that `env` sets for it.
///
/// A command whose first word is an expansion has no program to resolve, and keeps its own words.
fn words_of_the_program(
    command: &Command,
    resolved: &[&Word],
    source: &str,
) -> (Vec<ShellCommandWord>, Vec<ShellCommandAssignment>) {
    let written: Vec<&Word> = match command {
        Command::Simple(simple) if resolved.is_empty() => {
            std::iter::once(&simple.name).chain(&simple.args).collect()
        }
        Command::Simple(_)
        | Command::Builtin(_)
        | Command::Decl(_)
        | Command::Binary(_)
        | Command::Compound(_)
        | Command::Function(_)
        | Command::AnonymousFunction(_) => resolved.to_vec(),
    };
    let mut words = written.as_slice();
    let mut assignments = Vec::new();
    while let Some((name, arguments)) = words.split_first()
        && let Some(name) = static_word_text(name, source)
        && let Some(wrapper) = COMMANDS_RUNNING_THEIR_OPERAND
            .iter()
            .find(|wrapper| wrapper.name == name)
        && let Some((_, arguments_of_the_command)) = command_operand(source, wrapper, arguments)
    {
        let (before, from_the_command) =
            arguments.split_at(arguments.len() - arguments_of_the_command.len() - 1);
        if wrapper.assignments_before_the_command {
            assignments.extend(before.iter().filter_map(|word| {
                let byte_range = byte_range(word.span);
                let (name, _) = source.get(byte_range.clone())?.split_once('=')?;
                Some(ShellCommandAssignment {
                    name: name.trim_start_matches(['"', '\'']).to_owned(),
                    byte_range,
                })
            }));
        }
        words = from_the_command;
    }
    let words = words
        .iter()
        .map(|word| shell_command_word(word, source))
        .filter(|word| !word.byte_range.is_empty())
        .collect();
    (words, assignments)
}

fn shell_command_word(word: &Word, source: &str) -> ShellCommandWord {
    ShellCommandWord {
        static_text: static_word_text(word, source).map(|text| text.into_owned()),
        byte_range: byte_range(word.span),
    }
}
