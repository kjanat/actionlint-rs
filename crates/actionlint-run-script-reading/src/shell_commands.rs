use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::ops::Range;

use actionlint_project_model::step_shells::ShellDialect;
use shuck_ast::{
    Assignment, BinaryOp, Command, CompoundCommand, DeclClause, DeclOperand, ForCommand,
    RedirectKind, RedirectTarget, Span, Stmt, Word, normalize_command, static_word_text,
};

use crate::run_script_variables::{
    COMMANDS_RUNNING_THEIR_OPERAND, RunScriptReadingFailure, byte_range, command_operand,
    parse_shell_script,
};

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

/// What a command can read from its standard input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellCommandInput {
    /// The commands in this part of the script print into a pipe that the command reads.
    Pipe {
        byte_range_of_the_printing_commands: Range<usize>,
    },
    /// The word after `<<<` or the body of a here-document.
    Text {
        byte_range: Range<usize>,
        expands_variables: bool,
    },
    /// The word after `<`.
    File(ShellCommandWord),
}

/// One command, with the program that a wrapper such as `exec`, `sudo`, `env` or `timeout` runs
/// as its first word. A command that only assigns variables has no words. The header of a `for`
/// loop is such a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellCommand {
    pub byte_range: Range<usize>,
    pub words: Vec<ShellCommandWord>,
    pub assignments: Vec<ShellCommandAssignment>,
    /// The inputs of the command and of the groups and loops around it.
    pub standard_input: Vec<ShellCommandInput>,
    /// The files after `>` and `>>` that receive the standard output of the command or of a group
    /// or loop around it.
    pub output_files: Vec<ShellCommandWord>,
}

/// The commands of a bash or sh script in source order, those in functions and command
/// substitutions included.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShellCommands {
    pub commands: Vec<ShellCommand>,
    pub function_names: BTreeSet<String>,
}

impl ShellCommands {
    /// The commands in a part of the script, without those in a substitution inside one of them.
    pub fn commands_directly_in(&self, part: &Range<usize>) -> Vec<&ShellCommand> {
        indexes_of_commands_directly_in(&self.commands, part)
            .into_iter()
            .map(|index| &self.commands[index])
            .collect()
    }

    /// The commands of the substitutions in a word, an assignment or a here-document, without
    /// those in a substitution inside one of them.
    pub fn commands_in_the_substitutions_of(&self, text: &Range<usize>) -> Vec<&ShellCommand> {
        let after_a_command_of_the_whole_text = self
            .commands
            .partition_point(|command| command.byte_range.start <= text.start);
        indexes_of_commands_directly_in(&self.commands[after_a_command_of_the_whole_text..], text)
            .into_iter()
            .map(|index| &self.commands[after_a_command_of_the_whole_text + index])
            .collect()
    }
}

fn indexes_of_commands_directly_in(commands: &[ShellCommand], part: &Range<usize>) -> Vec<usize> {
    let first = commands.partition_point(|command| command.byte_range.start < part.start);
    let mut end_of_the_outer_command = part.start;
    let mut found = Vec::new();
    for (index, command) in commands.iter().enumerate().skip(first) {
        if command.byte_range.start >= part.end {
            break;
        }
        if command.byte_range.start >= end_of_the_outer_command
            && command.byte_range.end <= part.end
        {
            end_of_the_outer_command = command.byte_range.end;
            found.push(index);
        }
    }
    found
}

pub fn read_shell_commands(
    script: &str,
    dialect: ShellDialect,
) -> Result<ShellCommands, RunScriptReadingFailure> {
    let parsed = parse_shell_script(script, dialect)?;
    let mut commands = parsed.commands;
    commands.sort_by_key(|command| (command.byte_range.start, Reverse(command.byte_range.end)));
    connect_commands(&mut commands, parsed.statement_connections);
    for word in commands.iter_mut().flat_map(words_of_a_command) {
        let holds_a_template = parsed.template_ranges.iter().any(|template| {
            template.start < word.byte_range.end && word.byte_range.start < template.end
        });
        if holds_a_template {
            word.static_text = None;
        }
    }
    Ok(ShellCommands {
        commands,
        function_names: parsed.function_names,
    })
}

fn words_of_a_command(command: &mut ShellCommand) -> impl Iterator<Item = &mut ShellCommandWord> {
    let input_files = command
        .standard_input
        .iter_mut()
        .filter_map(|input| match input {
            ShellCommandInput::File(file) => Some(file),
            ShellCommandInput::Pipe { .. } | ShellCommandInput::Text { .. } => None,
        });
    command
        .words
        .iter_mut()
        .chain(input_files)
        .chain(&mut command.output_files)
}

/// A pipe or a redirection of a statement, which holds for every command in the statement.
pub(crate) struct StatementConnection {
    byte_range_of_the_statement: Range<usize>,
    connection: ConnectionOfACommand,
}

enum ConnectionOfACommand {
    Input(ShellCommandInput),
    OutputFile(ShellCommandWord),
}

pub(crate) fn connections_of_statement(statement: &Stmt, source: &str) -> Vec<StatementConnection> {
    let mut connections: Vec<StatementConnection> = statement
        .redirects
        .iter()
        .filter_map(|redirect| {
            let connection = match (&redirect.target, redirect.kind) {
                (RedirectTarget::Heredoc(here_document), _) => {
                    ConnectionOfACommand::Input(ShellCommandInput::Text {
                        byte_range: byte_range(here_document.body.span),
                        expands_variables: here_document.delimiter.expands_body,
                    })
                }
                (RedirectTarget::Word(word), RedirectKind::HereString) => {
                    ConnectionOfACommand::Input(ShellCommandInput::Text {
                        byte_range: byte_range(word.span),
                        expands_variables: true,
                    })
                }
                (RedirectTarget::Word(word), RedirectKind::Input | RedirectKind::ReadWrite) => {
                    ConnectionOfACommand::Input(ShellCommandInput::File(shell_command_word(
                        word, source,
                    )))
                }
                (
                    RedirectTarget::Word(word),
                    RedirectKind::Output
                    | RedirectKind::Clobber
                    | RedirectKind::Append
                    | RedirectKind::OutputBoth,
                ) if redirect.fd.is_none_or(|descriptor| descriptor == 1) => {
                    ConnectionOfACommand::OutputFile(shell_command_word(word, source))
                }
                (RedirectTarget::Word(_), _) => return None,
            };
            Some(StatementConnection {
                byte_range_of_the_statement: byte_range(statement.span),
                connection,
            })
        })
        .collect();
    if let Command::Binary(binary) = &statement.command
        && let BinaryOp::Pipe | BinaryOp::PipeAll = binary.op
    {
        let last_printing = if let Command::Binary(earlier) = &binary.left.command
            && let BinaryOp::Pipe | BinaryOp::PipeAll = earlier.op
        {
            &earlier.right
        } else {
            &binary.left
        };
        let first_byte = last_printing.span.start.offset();
        let before_the_pipe = binary.op_span.start.offset();
        connections.push(StatementConnection {
            byte_range_of_the_statement: byte_range(binary.right.span),
            connection: ConnectionOfACommand::Input(ShellCommandInput::Pipe {
                byte_range_of_the_printing_commands: first_byte
                    ..first_byte + source[first_byte..before_the_pipe].trim_end().len(),
            }),
        });
    }
    connections
}

/// Of the pipes around a command only the innermost reaches it.
fn connect_commands(commands: &mut [ShellCommand], mut connections: Vec<StatementConnection>) {
    connections.sort_by_key(|connection| connection.byte_range_of_the_statement.len());
    for StatementConnection {
        byte_range_of_the_statement,
        connection,
    } in connections
    {
        for index in indexes_of_commands_directly_in(commands, &byte_range_of_the_statement) {
            let command = &mut commands[index];
            match &connection {
                ConnectionOfACommand::Input(input) => {
                    let is_a_pipe =
                        |input: &ShellCommandInput| matches!(input, ShellCommandInput::Pipe { .. });
                    if !(is_a_pipe(input) && command.standard_input.iter().any(is_a_pipe)) {
                        command.standard_input.push(input.clone());
                    }
                }
                ConnectionOfACommand::OutputFile(file) => command.output_files.push(file.clone()),
            }
        }
    }
}

pub(crate) fn shell_command_of(command: &Command, source: &str) -> Option<ShellCommand> {
    let (before_the_command, written): (&[Assignment], Vec<Range<usize>>) = match command {
        Command::Simple(simple) => (
            &simple.assignments,
            std::iter::once(&simple.name)
                .chain(&simple.args)
                .map(|word| byte_range(word.span))
                .collect(),
        ),
        Command::Decl(declaration) => (
            &declaration.assignments,
            std::iter::once(declaration.variant_span)
                .chain(declaration.operands.iter().map(span_of_an_operand))
                .map(byte_range)
                .collect(),
        ),
        Command::Compound(CompoundCommand::For(for_loop)) => {
            return header_of_a_for_loop(for_loop);
        }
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
    let written: Vec<Range<usize>> = written
        .into_iter()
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
        standard_input: Vec::new(),
        output_files: Vec::new(),
    })
}

fn span_of_an_operand(operand: &DeclOperand) -> Span {
    match operand {
        DeclOperand::Flag(word) | DeclOperand::Dynamic(word) => word.span,
        DeclOperand::Name(reference) => reference.span,
        DeclOperand::Assignment(assignment) => assignment.span,
    }
}

fn header_of_a_for_loop(for_loop: &ForCommand) -> Option<ShellCommand> {
    let values = for_loop.words.as_ref()?;
    let byte_range = byte_range(values.first()?.span).start..byte_range(values.last()?.span).end;
    let assignments = for_loop
        .targets
        .iter()
        .filter_map(|target| target.name.as_ref())
        .map(|name| ShellCommandAssignment {
            name: name.as_str().to_owned(),
            byte_range: byte_range.clone(),
        })
        .collect();
    Some(ShellCommand {
        byte_range,
        words: Vec::new(),
        assignments,
        standard_input: Vec::new(),
        output_files: Vec::new(),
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
