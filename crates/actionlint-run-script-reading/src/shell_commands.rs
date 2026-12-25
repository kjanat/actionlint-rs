use std::collections::BTreeSet;
use std::ops::Range;

use actionlint_project_model::step_shells::ShellDialect;
use shuck_ast::{Assignment, Command, Word, normalize_command, static_word_text};

use crate::run_script_variables::{RunScriptReadingFailure, byte_range, parse_shell_script};

/// One word of a command. A word with an expansion or a `${{ }}` has no static text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellCommandWord {
    pub static_text: Option<String>,
    pub byte_range: Range<usize>,
}

/// `NAME=value` before a command, on its own, or as an operand of `export` and `declare`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellCommandAssignment {
    pub name: String,
    pub byte_range: Range<usize>,
}

/// One command, with the program that a wrapper such as `exec` or `sudo` runs as its first word.
/// A command that only assigns variables has no words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellCommand {
    pub words: Vec<ShellCommandWord>,
    pub assignments: Vec<ShellCommandAssignment>,
}

/// The commands of a bash or sh script in source order, those in functions and command
/// substitutions included.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShellCommands {
    pub commands: Vec<ShellCommand>,
    pub function_names: BTreeSet<String>,
}

pub fn read_shell_commands(
    script: &str,
    dialect: ShellDialect,
) -> Result<ShellCommands, RunScriptReadingFailure> {
    let parsed = parse_shell_script(script, dialect)?;
    let mut commands = parsed.commands;
    for word in commands.iter_mut().flat_map(|command| &mut command.words) {
        let holds_a_template = parsed.template_ranges.iter().any(|template| {
            template.start < word.byte_range.end && word.byte_range.start < template.end
        });
        if holds_a_template {
            word.static_text = None;
        }
    }
    commands.sort_by_key(start_of_command);
    Ok(ShellCommands {
        commands,
        function_names: parsed.function_names,
    })
}

fn start_of_command(command: &ShellCommand) -> usize {
    let words = command.words.iter().map(|word| word.byte_range.start);
    let assignments = command
        .assignments
        .iter()
        .map(|assignment| assignment.byte_range.start);
    words.chain(assignments).min().unwrap_or_default()
}

pub(crate) fn shell_command_of(command: &Command, source: &str) -> Option<ShellCommand> {
    let before_the_command: &[Assignment] = match command {
        Command::Simple(simple) => &simple.assignments,
        Command::Decl(declaration) => &declaration.assignments,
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
    let assignments: Vec<ShellCommandAssignment> = before_the_command
        .iter()
        .chain(operands)
        .map(|assignment| ShellCommandAssignment {
            name: assignment.target.name.as_str().to_owned(),
            byte_range: byte_range(assignment.span),
        })
        .collect();
    let words = if let Command::Decl(declaration) = command {
        vec![ShellCommandWord {
            static_text: Some(declaration.variant.as_str().to_owned()),
            byte_range: byte_range(declaration.variant_span),
        }]
    } else {
        words_of_the_program(command, &normalized.body_words, source)
    };
    (!words.is_empty() || !assignments.is_empty()).then_some(ShellCommand { words, assignments })
}

/// A command whose first word is an expansion has no program to resolve, and keeps its own words.
fn words_of_the_program(
    command: &Command,
    resolved: &[&Word],
    source: &str,
) -> Vec<ShellCommandWord> {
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
    written
        .into_iter()
        .map(|word| shell_command_word(word, source))
        .filter(|word| !word.byte_range.is_empty())
        .collect()
}

fn shell_command_word(word: &Word, source: &str) -> ShellCommandWord {
    ShellCommandWord {
        static_text: static_word_text(word, source).map(|text| text.into_owned()),
        byte_range: byte_range(word.span),
    }
}
