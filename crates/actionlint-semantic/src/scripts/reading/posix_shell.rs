use std::ops::Range;

use crate::shells::ShellDialect;
use shuck_ast::BinaryOp;
use shuck_ast::BuiltinCommand;
use shuck_ast::Command;
use shuck_ast::CompoundCommand;
use shuck_ast::DeclOperand;
use shuck_ast::Heredoc;
use shuck_ast::HeredocBodyPart;
use shuck_ast::LiteralText;
use shuck_ast::Redirect;
use shuck_ast::RedirectKind;
use shuck_ast::RedirectTarget;
use shuck_ast::Stmt;
use shuck_ast::StmtSeq;
use shuck_ast::Word;
use shuck_ast::WordPart;
use shuck_ast::WordPartNode;
use shuck_ast::normalize_command;

use super::EnvironmentVariableAccess;
use super::RunnerFile;
use super::RunnerFileWriteMode;
use super::ScriptReading;
use super::UnlistedEnvironmentReadForm;
use super::WrittenLiteral;
use super::WrittenText;
use crate::scripts::variables::ComputedNameUse;
use crate::scripts::variables::ParsedShellScript;
use crate::scripts::variables::RunScriptReadingFailure;
use crate::scripts::variables::ShellVariablePlaceKind;
use crate::scripts::variables::byte_range;
use crate::scripts::variables::declaration_lists_variables;
use crate::scripts::variables::parse_shell_script;
use crate::scripts::variables::runs_shell_on_command_text;
use crate::scripts::variables::templates_in_range;

pub(crate) fn read(text: &str, dialect: ShellDialect, errexit: bool) -> ScriptReading {
    let mut reading = ScriptReading::default();
    let script = match parse_shell_script(text, dialect) {
        Ok(script) => script,
        Err(failure) => {
            let byte_range = failure.byte_range().clone();
            let form = match failure {
                RunScriptReadingFailure::ShellSyntaxError { message, .. } => {
                    UnlistedEnvironmentReadForm::ScriptFailsToParse { message }
                }
                RunScriptReadingFailure::UnclosedOpeningBracesPastLimit { .. } => {
                    UnlistedEnvironmentReadForm::UnclosedOpeningBracesPastTheReadingLimit
                }
            };
            reading.unlisted(form, byte_range);
            return reading;
        }
    };
    record_variables(&script, &mut reading);
    let mut evaluator = ShellCommandEvaluator {
        script: &script,
        dialect,
        reading: &mut reading,
        depth: 0,
        aliases: std::collections::HashMap::new(),
    };
    evaluator.evaluate_sequence(&script.parsed.file.body, &[], Execution::Always);
    super::shell_flow::analyze(&script, &mut reading, errexit);
    reading
}

fn record_variables(script: &ParsedShellScript, reading: &mut ScriptReading) {
    for place in &script.variables.places {
        let access = match place.kind {
            ShellVariablePlaceKind::Read => EnvironmentVariableAccess::Read,
            ShellVariablePlaceKind::Assignment => EnvironmentVariableAccess::Set,
            ShellVariablePlaceKind::NameInAnotherForm => EnvironmentVariableAccess::OtherForm,
        };
        reading.mention(&place.name, place.byte_range.clone(), access);
    }
    for computed in &script.variables.computed_name_uses {
        let form = match &computed.computed_name_use {
            ComputedNameUse::IndirectExpansion => UnlistedEnvironmentReadForm::IndirectExpansion,
            ComputedNameUse::NamesWithPrefix(prefix) => {
                UnlistedEnvironmentReadForm::NamesWithPrefix(prefix.clone())
            }
            ComputedNameUse::EvaluatedCode(_) => UnlistedEnvironmentReadForm::EvaluatedCode,
            ComputedNameUse::CommandReadingVariablesByName(_) => {
                UnlistedEnvironmentReadForm::ComputedName
            }
            ComputedNameUse::VariableListing(_) => {
                UnlistedEnvironmentReadForm::EnvironmentListingCommand
            }
            ComputedNameUse::UnsetOfAComputedName => {
                UnlistedEnvironmentReadForm::UnsetOfAComputedName
            }
            ComputedNameUse::AssignmentToAComputedName(builtin) => {
                UnlistedEnvironmentReadForm::AssignmentToAComputedName(builtin.clone())
            }
        };
        reading.unlisted(form, computed.byte_range.clone());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Execution {
    Always,
    Conditionally,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroupRuns {
    WhereItStands,
    InASubshell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RedirectionOperator {
    Output,
    Append,
    OutputDuplicate,
    BothOutputs,
    BothOutputsAppended,
    Input,
    InputDuplicate,
    HereDocument,
    HereString,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ShellWord {
    literal: Option<WrittenLiteral>,
    range: Range<usize>,
}

fn push_static_parts(parts: &[WordPartNode], source: &str, literal: &mut WrittenLiteral) -> bool {
    for part in parts {
        match &part.kind {
            WordPart::Literal(LiteralText::Source) => {
                if literal.push_copied(source, byte_range(part.span)).is_none() {
                    return false;
                }
            }
            WordPart::Literal(text) => literal.push_decoded(text.as_str(source, part.span)),
            WordPart::SingleQuoted { value, .. } if value.is_source_backed() => {
                if literal
                    .push_copied(source, byte_range(value.span()))
                    .is_none()
                {
                    return false;
                }
            }
            WordPart::SingleQuoted { value, .. } => literal.push_decoded(value.slice(source)),
            WordPart::DoubleQuoted { parts, .. } => {
                if !push_static_parts(parts, source, literal) {
                    return false;
                }
            }
            WordPart::ZshQualifiedGlob(_)
            | WordPart::Variable(_)
            | WordPart::CommandSubstitution { .. }
            | WordPart::ArithmeticExpansion { .. }
            | WordPart::Parameter(_)
            | WordPart::ParameterExpansion { .. }
            | WordPart::Length(_)
            | WordPart::ArrayAccess(_)
            | WordPart::ArrayLength(_)
            | WordPart::ArrayIndices(_)
            | WordPart::Substring { .. }
            | WordPart::ArraySlice { .. }
            | WordPart::IndirectExpansion { .. }
            | WordPart::PrefixMatch { .. }
            | WordPart::ProcessSubstitution { .. }
            | WordPart::Transformation { .. } => return false,
        }
    }
    true
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Redirection {
    operator: RedirectionOperator,
    file_descriptor: Option<i32>,
    target: Option<ShellWord>,
    here_document: Option<ShellWord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CommandKind {
    Named,
    Declaration { lists_variables: bool },
    Exit,
    BuiltinWithoutOutput,
    AssignmentsOnly { substitutes_a_command: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ShellCommand {
    kind: CommandKind,
    name: ShellWord,
    arguments: Vec<ShellWord>,
    redirections: Vec<Redirection>,
    evaluates_code: bool,
}

impl ShellCommand {
    fn name(&self) -> Option<&str> {
        match self.kind {
            CommandKind::Named | CommandKind::Declaration { .. } => self.name.literal.as_deref(),
            CommandKind::Exit
            | CommandKind::BuiltinWithoutOutput
            | CommandKind::AssignmentsOnly { .. } => None,
        }
    }

    fn range(&self) -> Range<usize> {
        self.name.range.start
            ..self
                .arguments
                .last()
                .map_or(self.name.range.end, |argument| argument.range.end)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CommandOutput {
    Nothing,
    Text(WrittenText, Range<usize>),
    EndsScript,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum OutputDestination {
    StandardOutput,
    RunnerFile(RunnerFile, RunnerFileWriteMode, Range<usize>),
    Elsewhere,
}

const MOST_NESTED_STATEMENTS: usize = 256;

/// Commands that read, print or test the files that they name and leave their text as it is.
const COMMANDS_THAT_LEAVE_THEIR_FILE_ARGUMENTS: [&str; 51] = [
    "cat",
    "grep",
    "egrep",
    "fgrep",
    "rg",
    "head",
    "tail",
    "wc",
    "test",
    "[",
    "[[",
    "echo",
    "printf",
    "ls",
    "stat",
    "file",
    "less",
    "more",
    "diff",
    "cmp",
    "md5sum",
    "sha1sum",
    "sha256sum",
    "sha512sum",
    "source",
    ".",
    "touch",
    "realpath",
    "readlink",
    "basename",
    "dirname",
    "export",
    "local",
    "declare",
    "readonly",
    "unset",
    "cd",
    "true",
    ":",
    "jq",
    "cut",
    "tr",
    "uniq",
    "column",
    "xxd",
    "od",
    "hexdump",
    "nl",
    "tac",
    "chmod",
    "wait",
];

const SILENT_BUILTINS: [&str; 16] = [
    "set", "shopt", "export", "readonly", "local", "declare", "typeset", "unset", "cd", ":",
    "true", "shift", "trap", "umask", "source", ".",
];

struct ShellCommandEvaluator<'script, 'reading> {
    script: &'script ParsedShellScript,
    dialect: ShellDialect,
    reading: &'reading mut ScriptReading,
    depth: usize,
    aliases: std::collections::HashMap<String, RunnerFile>,
}

impl<'script> ShellCommandEvaluator<'script, '_> {
    fn source(&self) -> &'script str {
        &self.script.source
    }

    fn declares_function(&self, name: &str) -> bool {
        self.script.function_names.contains(name)
    }

    fn holds_template(&self, range: &Range<usize>) -> bool {
        !templates_in_range(&self.script.template_ranges, range).is_empty()
    }

    fn word(&self, word: &Word) -> ShellWord {
        let range = byte_range(word.span);
        let expands_braces = word.brace_syntax.iter().any(|brace| brace.expands());
        let literal = if self.holds_template(&range) || expands_braces {
            None
        } else {
            let mut literal = WrittenLiteral::default();
            push_static_parts(&word.parts, self.source(), &mut literal).then_some(literal)
        };
        ShellWord { literal, range }
    }

    fn here_document_body(&self, here_document: &Heredoc) -> ShellWord {
        let range = byte_range(here_document.body.span);
        let mut text = Some(WrittenLiteral::default());
        for part in &here_document.body.parts {
            let HeredocBodyPart::Literal(literal) = &part.kind else {
                text = None;
                break;
            };
            if let Some(text) = &mut text {
                match literal {
                    LiteralText::Source => {
                        if text
                            .push_copied(self.source(), byte_range(part.span))
                            .is_none()
                        {
                            return ShellWord {
                                literal: None,
                                range,
                            };
                        }
                    }
                    LiteralText::Owned(_) | LiteralText::CookedSource(_) => {
                        text.push_decoded(literal.as_str(self.source(), part.span));
                    }
                }
            }
        }
        ShellWord {
            literal: text.filter(|_| !self.holds_template(&range)),
            range,
        }
    }

    fn redirection(&self, redirect: &Redirect) -> Redirection {
        let operator = match redirect.kind {
            RedirectKind::Output | RedirectKind::Clobber => RedirectionOperator::Output,
            RedirectKind::Append => RedirectionOperator::Append,
            RedirectKind::Input | RedirectKind::ReadWrite => RedirectionOperator::Input,
            RedirectKind::HereDoc | RedirectKind::HereDocStrip => RedirectionOperator::HereDocument,
            RedirectKind::HereString => RedirectionOperator::HereString,
            RedirectKind::DupOutput => RedirectionOperator::OutputDuplicate,
            RedirectKind::DupInput => RedirectionOperator::InputDuplicate,
            RedirectKind::OutputBoth => RedirectionOperator::BothOutputs,
        };
        let (target, here_document) = match &redirect.target {
            RedirectTarget::Word(word) => (Some(self.word(word)), None),
            RedirectTarget::Heredoc(here_document) => {
                (None, Some(self.here_document_body(here_document)))
            }
        };
        Redirection {
            operator,
            file_descriptor: redirect.fd,
            target,
            here_document,
        }
    }

    fn redirections(&self, statement: &Stmt) -> Vec<Redirection> {
        statement
            .redirects
            .iter()
            .map(|redirect| self.redirection(redirect))
            .collect()
    }

    fn shell_command(&self, statement: &Stmt) -> Option<ShellCommand> {
        let redirections = self.redirections(statement);
        let normalized = normalize_command(&statement.command, self.source());
        let evaluates_code = normalized.effective_or_literal_name().is_some_and(|name| {
            name == "eval"
                || runs_shell_on_command_text(self.source(), name, normalized.body_args())
        });
        let command = match &statement.command {
            Command::Simple(simple) => {
                let name = self.word(&simple.name);
                let kind = if name.literal.as_deref() == Some("") && simple.args.is_empty() {
                    CommandKind::AssignmentsOnly {
                        substitutes_a_command: simple.assignments.iter().any(|assignment| {
                            let text = &self.source()[byte_range(assignment.span)];
                            text.contains("$(") || text.contains('`')
                        }),
                    }
                } else {
                    CommandKind::Named
                };
                ShellCommand {
                    kind,
                    name,
                    arguments: simple.args.iter().map(|word| self.word(word)).collect(),
                    redirections,
                    evaluates_code,
                }
            }
            Command::Decl(declaration) => ShellCommand {
                kind: CommandKind::Declaration {
                    lists_variables: declaration_lists_variables(
                        self.source(),
                        &declaration.operands,
                    ),
                },
                name: ShellWord {
                    literal: Some(WrittenLiteral::decoded(declaration.variant.as_str())),
                    range: byte_range(declaration.variant_span),
                },
                arguments: declaration
                    .operands
                    .iter()
                    .map(|operand| match operand {
                        DeclOperand::Flag(word) | DeclOperand::Dynamic(word) => self.word(word),
                        DeclOperand::Name(reference) => ShellWord {
                            literal: Some(WrittenLiteral::decoded(reference.name.as_str())),
                            range: byte_range(reference.span),
                        },
                        DeclOperand::Assignment(assignment) => ShellWord {
                            literal: None,
                            range: byte_range(assignment.span),
                        },
                    })
                    .collect(),
                redirections,
                evaluates_code,
            },
            Command::Builtin(builtin) => {
                let (kind, span) = match builtin {
                    BuiltinCommand::Exit(exit) => (CommandKind::Exit, exit.span),
                    BuiltinCommand::Return(command) => {
                        (CommandKind::BuiltinWithoutOutput, command.span)
                    }
                    BuiltinCommand::Break(command) => {
                        (CommandKind::BuiltinWithoutOutput, command.span)
                    }
                    BuiltinCommand::Continue(command) => {
                        (CommandKind::BuiltinWithoutOutput, command.span)
                    }
                };
                ShellCommand {
                    kind,
                    name: ShellWord {
                        literal: None,
                        range: byte_range(span),
                    },
                    arguments: Vec::new(),
                    redirections,
                    evaluates_code,
                }
            }
            Command::Binary(_)
            | Command::Compound(_)
            | Command::Function(_)
            | Command::AnonymousFunction(_) => return None,
        };
        Some(command)
    }

    /// Returns whether the script goes on after the sequence.
    fn evaluate_sequence(
        &mut self,
        sequence: &StmtSeq,
        outer: &[Redirection],
        execution: Execution,
    ) -> bool {
        for statement in &sequence.stmts {
            if !self.evaluate_statement(statement, outer, execution)
                && execution == Execution::Always
            {
                return false;
            }
        }
        true
    }

    fn evaluate_statement(
        &mut self,
        statement: &Stmt,
        outer: &[Redirection],
        execution: Execution,
    ) -> bool {
        if self.depth >= MOST_NESTED_STATEMENTS {
            self.reading.unlisted(
                UnlistedEnvironmentReadForm::NestingDeeperThanTheReaderFollows,
                byte_range(statement.span),
            );
            for file in RunnerFile::ALL {
                self.reading.write_runner_file(
                    file,
                    RunnerFileWriteMode::Append,
                    WrittenText::Unknown,
                    byte_range(statement.span),
                );
            }
            return true;
        }
        self.depth += 1;
        let goes_on = self.evaluate_statement_at_this_depth(statement, outer, execution);
        self.depth -= 1;
        goes_on
    }

    fn evaluate_statement_at_this_depth(
        &mut self,
        statement: &Stmt,
        outer: &[Redirection],
        execution: Execution,
    ) -> bool {
        let Command::Binary(binary) = &statement.command else {
            return self.evaluate_pipeline(&[statement], outer, execution);
        };
        if matches!(binary.op, BinaryOp::And | BinaryOp::Or) {
            self.evaluate_statement(&binary.left, outer, Execution::Conditionally);
            self.evaluate_statement(&binary.right, outer, Execution::Conditionally);
            return true;
        }
        let mut statements = Vec::new();
        pipeline_statements(statement, &mut statements);
        self.evaluate_pipeline(&statements, outer, execution)
    }

    fn evaluate_pipeline(
        &mut self,
        statements: &[&Stmt],
        outer: &[Redirection],
        execution: Execution,
    ) -> bool {
        match statements {
            [statement] => self.evaluate_single(statement, outer, execution),
            [producer, tee] => match (self.shell_command(producer), self.shell_command(tee)) {
                (Some(producer), Some(tee))
                    if tee.name() == Some("tee") && !self.declares_function("tee") =>
                {
                    self.evaluate_tee(&producer, &tee, statements, outer, execution);
                    true
                }
                (Some(_) | None, Some(_) | None) => {
                    self.evaluate_general_pipeline(statements, outer, execution);
                    true
                }
            },
            statements => {
                self.evaluate_general_pipeline(statements, outer, execution);
                true
            }
        }
    }

    fn evaluate_single(
        &mut self,
        statement: &Stmt,
        outer: &[Redirection],
        execution: Execution,
    ) -> bool {
        if let Command::Simple(simple) = &statement.command
            && simple.name.span.start == simple.name.span.end
        {
            for assignment in &simple.assignments {
                let target = assignment.target.name.to_string();
                let file = match &assignment.value {
                    shuck_ast::AssignmentValue::Scalar(word) if !assignment.append => {
                        self.file_of(&self.word(word))
                    }
                    shuck_ast::AssignmentValue::Scalar(_)
                    | shuck_ast::AssignmentValue::Compound(_) => None,
                };
                if let Some(file) = file {
                    self.aliases.insert(target, file);
                } else {
                    self.aliases.remove(&target);
                }
            }
        }
        if let Some(command) = self.shell_command(statement) {
            return self.evaluate_simple(&command, outer, execution);
        }
        match &statement.command {
            Command::Compound(CompoundCommand::BraceGroup(sequence)) => self.evaluate_group(
                sequence,
                statement,
                outer,
                execution,
                GroupRuns::WhereItStands,
            ),
            Command::Compound(CompoundCommand::Subshell(sequence)) => self.evaluate_group(
                sequence,
                statement,
                outer,
                execution,
                GroupRuns::InASubshell,
            ),
            Command::Compound(CompoundCommand::Time(time)) => {
                let combined = self.combine_redirections(statement, outer, execution);
                time.command
                    .as_deref()
                    .is_none_or(|timed| self.evaluate_statement(timed, &combined, execution))
            }
            Command::Compound(compound) => {
                let combined = self.combine_redirections(statement, outer, execution);
                for sequence in sequences_of(compound) {
                    self.evaluate_sequence(sequence, &combined, Execution::Conditionally);
                }
                for nested in statements_of(compound) {
                    self.evaluate_statement(nested, &combined, Execution::Conditionally);
                }
                true
            }
            Command::Function(function) => {
                self.evaluate_statement(&function.body, outer, Execution::Conditionally);
                true
            }
            Command::AnonymousFunction(function) => {
                self.evaluate_statement(&function.body, outer, Execution::Conditionally);
                true
            }
            Command::Binary(_) => self.evaluate_statement(statement, outer, execution),
            Command::Simple(_) | Command::Decl(_) | Command::Builtin(_) => true,
        }
    }

    fn combine_redirections(
        &mut self,
        statement: &Stmt,
        outer: &[Redirection],
        execution: Execution,
    ) -> Vec<Redirection> {
        let redirections = self.redirections(statement);
        self.open_truncated_files(&redirections, None, execution);
        let mut combined = outer.to_vec();
        combined.extend(redirections.iter().map(switch_to_append));
        combined
    }

    fn evaluate_group(
        &mut self,
        sequence: &StmtSeq,
        statement: &Stmt,
        outer: &[Redirection],
        execution: Execution,
        runs: GroupRuns,
    ) -> bool {
        let combined = self.combine_redirections(statement, outer, execution);
        let goes_on = self.evaluate_sequence(sequence, &combined, execution);
        goes_on || runs == GroupRuns::InASubshell
    }

    fn evaluate_tee(
        &mut self,
        producer: &ShellCommand,
        tee: &ShellCommand,
        statements: &[&Stmt],
        outer: &[Redirection],
        execution: Execution,
    ) {
        self.write_through_evaluated_code(producer);
        self.write_through_evaluated_code(tee);
        self.write_through_file_arguments(producer);
        let (produced, range) = match self.output_of(producer) {
            CommandOutput::Text(text, range) => (text, range),
            CommandOutput::Nothing | CommandOutput::EndsScript => (
                WrittenText::Literal(WrittenLiteral::default()),
                self.pipeline_range(statements),
            ),
        };
        let reads_other_input = tee.redirections.iter().any(|redirection| {
            matches!(
                redirection.operator,
                RedirectionOperator::Input
                    | RedirectionOperator::InputDuplicate
                    | RedirectionOperator::HereDocument
                    | RedirectionOperator::HereString
            ) && redirection
                .file_descriptor
                .is_none_or(|descriptor| descriptor == 0)
        });
        let produced = if reads_other_input {
            WrittenText::Unknown
        } else {
            text_under(execution, produced)
        };
        let producer_target = self.own_runner_file_target(&producer.redirections);
        self.open_truncated_files(&producer.redirections, producer_target.as_ref(), execution);
        let text = match self.destination(&producer.redirections) {
            Some(destination) => {
                self.deliver(destination, produced, range.clone());
                text_under(execution, WrittenText::Literal(WrittenLiteral::default()))
            }
            None => produced,
        };
        let mut appends = false;
        let mut tee_targets = Vec::new();
        for argument in &tee.arguments {
            match argument.literal.as_deref() {
                Some("-a" | "--append") => appends = true,
                Some(option) if option.starts_with('-') => {}
                Some(_) | None => tee_targets.push(argument.clone()),
            }
        }
        for target in tee_targets {
            if let Some(file) = self.file_of(&target) {
                self.reading.write_runner_file(
                    file,
                    if appends {
                        RunnerFileWriteMode::Append
                    } else {
                        RunnerFileWriteMode::Truncate
                    },
                    text.clone(),
                    target.range.clone(),
                );
            }
        }
        let tee_target = self.own_runner_file_target(&tee.redirections);
        self.open_truncated_files(&tee.redirections, tee_target.as_ref(), execution);
        if text != WrittenText::Literal(WrittenLiteral::default()) {
            self.route(text, range, &tee.redirections, outer);
        }
    }

    fn evaluate_general_pipeline(
        &mut self,
        statements: &[&Stmt],
        outer: &[Redirection],
        execution: Execution,
    ) {
        for statement in statements {
            if let Some(command) = self.shell_command(statement) {
                self.write_through_evaluated_code(&command);
                self.write_through_file_arguments(&command);
            }
        }
        let last_redirections = statements
            .last()
            .map(|statement| self.redirections(statement))
            .unwrap_or_default();
        let last_target = self.own_runner_file_target(&last_redirections);
        for (position, statement) in statements.iter().enumerate() {
            let redirections = self.redirections(statement);
            let receiving_target = if position + 1 == statements.len() {
                last_target.clone()
            } else {
                let own = self.destination(&redirections);
                let target = self.own_runner_file_target(&redirections);
                if let Some(destination) = own {
                    self.deliver(
                        destination,
                        WrittenText::Unknown,
                        self.pipeline_range(std::slice::from_ref(statement)),
                    );
                }
                target
            };
            self.open_truncated_files(&redirections, receiving_target.as_ref(), execution);
        }
        let range = self.pipeline_range(statements);
        self.route(WrittenText::Unknown, range, &last_redirections, outer);
    }

    fn pipeline_range(&self, statements: &[&Stmt]) -> Range<usize> {
        statements
            .iter()
            .find_map(|statement| self.shell_command(statement))
            .map_or(0..0, |command| command.name.range)
    }

    fn evaluate_simple(
        &mut self,
        command: &ShellCommand,
        outer: &[Redirection],
        execution: Execution,
    ) -> bool {
        self.write_through_evaluated_code(command);
        self.write_through_file_arguments(command);
        self.write_through_exec_redirections(command);
        if command.name() == Some("set") && enables_noexec(&command.arguments) {
            return false;
        }
        let output = self.output_of(command);
        let receiving_target = match output {
            CommandOutput::Text(..) => self.own_runner_file_target(&command.redirections),
            CommandOutput::Nothing | CommandOutput::EndsScript => None,
        };
        self.open_truncated_files(&command.redirections, receiving_target.as_ref(), execution);
        match output {
            CommandOutput::Nothing => true,
            CommandOutput::EndsScript => false,
            CommandOutput::Text(text, range) => {
                if execution == Execution::Conditionally
                    && let Some(OutputDestination::RunnerFile(
                        RunnerFile::Environment,
                        mode,
                        target,
                    )) = self
                        .destination(&command.redirections)
                        .or_else(|| self.destination(outer))
                {
                    self.reading
                        .write_runner_file(RunnerFile::Environment, mode, text, target);
                    if let Some(write) = self.reading.runner_file_writes.last_mut() {
                        write.conditional = true;
                    }
                    return true;
                }
                self.route(
                    text_under(execution, text),
                    range,
                    &command.redirections,
                    outer,
                );
                true
            }
        }
    }

    fn route(
        &mut self,
        text: WrittenText,
        range: Range<usize>,
        redirections: &[Redirection],
        outer: &[Redirection],
    ) {
        let destination = match self.destination(redirections) {
            Some(destination) => destination,
            None => self
                .destination(outer)
                .unwrap_or(OutputDestination::StandardOutput),
        };
        self.deliver(destination, text, range);
    }

    fn deliver(&mut self, destination: OutputDestination, text: WrittenText, range: Range<usize>) {
        match destination {
            OutputDestination::StandardOutput => self.reading.print(text, range),
            OutputDestination::RunnerFile(file, mode, target) => {
                self.reading.write_runner_file(file, mode, text, target);
            }
            OutputDestination::Elsewhere => {}
        }
    }

    fn own_runner_file_target(&self, redirections: &[Redirection]) -> Option<Range<usize>> {
        match self.destination(redirections) {
            Some(OutputDestination::RunnerFile(_, _, target)) => Some(target),
            Some(OutputDestination::StandardOutput | OutputDestination::Elsewhere) | None => None,
        }
    }

    /// Bash truncates the file of each `>` and `&>` when it sets up the command, also when the
    /// command writes nothing there.
    fn open_truncated_files(
        &mut self,
        redirections: &[Redirection],
        receiving_target: Option<&Range<usize>>,
        execution: Execution,
    ) {
        for redirection in redirections {
            if !matches!(
                redirection.operator,
                RedirectionOperator::Output | RedirectionOperator::BothOutputs
            ) {
                continue;
            }
            let Some(target) = &redirection.target else {
                continue;
            };
            let Some(file) = self.file_of(target) else {
                continue;
            };
            if receiving_target == Some(&target.range) {
                continue;
            }
            self.reading.write_runner_file(
                file,
                RunnerFileWriteMode::Truncate,
                text_under(execution, WrittenText::Literal(WrittenLiteral::default())),
                target.range.clone(),
            );
        }
    }

    fn file_of(&self, word: &ShellWord) -> Option<RunnerFile> {
        let name = variable_name_of_word(self.source(), word)?;
        RunnerFile::named(name).or_else(|| self.aliases.get(name).copied())
    }

    fn destination(&self, redirections: &[Redirection]) -> Option<OutputDestination> {
        let mut destination = None;
        for redirection in redirections {
            let to_standard_output = matches!(redirection.file_descriptor, None | Some(1));
            let mode = match redirection.operator {
                RedirectionOperator::Output | RedirectionOperator::BothOutputs => {
                    RunnerFileWriteMode::Truncate
                }
                RedirectionOperator::Append | RedirectionOperator::BothOutputsAppended => {
                    RunnerFileWriteMode::Append
                }
                RedirectionOperator::OutputDuplicate if to_standard_output => {
                    destination = Some(OutputDestination::Elsewhere);
                    continue;
                }
                RedirectionOperator::OutputDuplicate
                | RedirectionOperator::Input
                | RedirectionOperator::InputDuplicate
                | RedirectionOperator::HereDocument
                | RedirectionOperator::HereString => continue,
            };
            let both = matches!(
                redirection.operator,
                RedirectionOperator::BothOutputs | RedirectionOperator::BothOutputsAppended
            );
            if !to_standard_output && !both {
                continue;
            }
            destination = Some(
                match redirection
                    .target
                    .as_ref()
                    .and_then(|target| self.file_of(target).zip(Some(target)))
                {
                    Some((file, target)) => {
                        OutputDestination::RunnerFile(file, mode, target.range.clone())
                    }
                    None => OutputDestination::Elsewhere,
                },
            );
        }
        destination
    }

    /// `eval` and a shell that runs command text of this script can write anything to every
    /// runner file.
    fn write_through_evaluated_code(&mut self, command: &ShellCommand) {
        if !command.evaluates_code {
            return;
        }
        for file in RunnerFile::ALL {
            self.reading.write_runner_file(
                file,
                RunnerFileWriteMode::Append,
                WrittenText::Unknown,
                command.range(),
            );
        }
    }

    /// A command outside [`COMMANDS_THAT_LEAVE_THEIR_FILE_ARGUMENTS`] that names a runner file
    /// as an argument, such as `cp`, `sed -i` or `curl -o`, writes unknown text to it.
    fn write_through_file_arguments(&mut self, command: &ShellCommand) {
        let Some(name) = command.name() else {
            return;
        };
        if COMMANDS_THAT_LEAVE_THEIR_FILE_ARGUMENTS.contains(&name) && !self.declares_function(name)
        {
            return;
        }
        for argument in &command.arguments {
            if let Some(file) = self.file_of(argument) {
                self.reading.write_runner_file(
                    file,
                    RunnerFileWriteMode::Append,
                    WrittenText::Unknown,
                    argument.range.clone(),
                );
            }
        }
    }

    /// `exec` without a command keeps its redirections for the rest of the script, so later
    /// commands write through descriptors that the reader does not follow.
    fn write_through_exec_redirections(&mut self, command: &ShellCommand) {
        if command.name() != Some("exec") || !command.arguments.is_empty() {
            return;
        }
        for redirection in &command.redirections {
            let Some(target) = &redirection.target else {
                continue;
            };
            if let Some(file) = self.file_of(target) {
                self.reading.write_runner_file(
                    file,
                    RunnerFileWriteMode::Append,
                    WrittenText::Unknown,
                    target.range.clone(),
                );
            }
        }
    }

    fn output_of(&self, command: &ShellCommand) -> CommandOutput {
        let name_range = command.name.range.clone();
        let unknown = CommandOutput::Text(WrittenText::Unknown, name_range.clone());
        match command.kind {
            CommandKind::AssignmentsOnly {
                substitutes_a_command,
            } => {
                if substitutes_a_command {
                    unknown
                } else {
                    CommandOutput::Nothing
                }
            }
            CommandKind::Exit => CommandOutput::EndsScript,
            CommandKind::BuiltinWithoutOutput => CommandOutput::Nothing,
            CommandKind::Declaration { lists_variables } => {
                if lists_variables {
                    unknown
                } else {
                    CommandOutput::Nothing
                }
            }
            CommandKind::Named => {
                let Some(name) = command.name.literal.as_deref() else {
                    return unknown;
                };
                if self.declares_function(name) {
                    return unknown;
                }
                match name {
                    "echo" => self.echo_output(&command.arguments, &name_range),
                    "printf" => printf_output(&command.arguments, &name_range),
                    "cat" => cat_output(command, &name_range),
                    "exit" => CommandOutput::EndsScript,
                    "set" if command.arguments.is_empty() => unknown,
                    builtin if SILENT_BUILTINS.contains(&builtin) => CommandOutput::Nothing,
                    _ => unknown,
                }
            }
        }
    }

    fn echo_output(&self, arguments: &[ShellWord], name_range: &Range<usize>) -> CommandOutput {
        let mut newline = true;
        let mut escapes = self.dialect == ShellDialect::Sh;
        let mut words = arguments;
        while let Some((first, rest)) = words.split_first() {
            match first.literal.as_deref() {
                Some(option)
                    if option.len() > 1
                        && option.starts_with('-')
                        && option[1..]
                            .chars()
                            .all(|flag| matches!(flag, 'n' | 'e' | 'E')) =>
                {
                    for flag in option[1..].chars() {
                        match flag {
                            'n' => newline = false,
                            'e' => escapes = true,
                            _ => escapes = false,
                        }
                    }
                    words = rest;
                }
                Some(_) | None => break,
            }
        }
        let range = argument_range(words, name_range);
        let mut text = WrittenLiteral::default();
        for (index, word) in words.iter().enumerate() {
            let Some(value) = &word.literal else {
                return CommandOutput::Text(WrittenText::Unknown, range);
            };
            if index > 0 {
                text.push_decoded(" ");
            }
            if !escapes || !value.contains('\\') {
                text.push(value);
                continue;
            }
            match decode_backslash_escapes(value) {
                Some(DecodedEscapes::Complete(decoded)) => text.push_decoded(&decoded),
                Some(DecodedEscapes::OutputStops(decoded)) => {
                    text.push_decoded(&decoded);
                    return CommandOutput::Text(WrittenText::Literal(text), range);
                }
                None => return CommandOutput::Text(WrittenText::Unknown, range),
            }
        }
        if newline {
            text.push_decoded("\n");
        }
        CommandOutput::Text(WrittenText::Literal(text), range)
    }
}

fn pipeline_statements<'statement>(
    statement: &'statement Stmt,
    statements: &mut Vec<&'statement Stmt>,
) {
    if let Command::Binary(binary) = &statement.command
        && matches!(binary.op, BinaryOp::Pipe | BinaryOp::PipeAll)
    {
        pipeline_statements(&binary.left, statements);
        pipeline_statements(&binary.right, statements);
    } else {
        statements.push(statement);
    }
}

pub(super) fn sequences_of(compound: &CompoundCommand) -> Vec<&StmtSeq> {
    match compound {
        CompoundCommand::If(command) => {
            let mut sequences = vec![&command.condition, &command.then_branch];
            for (condition, body) in &command.elif_branches {
                sequences.push(condition);
                sequences.push(body);
            }
            sequences.extend(&command.else_branch);
            sequences
        }
        CompoundCommand::For(command) => vec![&command.body],
        CompoundCommand::Repeat(command) => vec![&command.body],
        CompoundCommand::Foreach(command) => vec![&command.body],
        CompoundCommand::ArithmeticFor(command) => vec![&command.body],
        CompoundCommand::While(command) => vec![&command.condition, &command.body],
        CompoundCommand::Until(command) => vec![&command.condition, &command.body],
        CompoundCommand::Case(command) => command.cases.iter().map(|case| &case.body).collect(),
        CompoundCommand::Select(command) => vec![&command.body],
        CompoundCommand::Subshell(sequence) | CompoundCommand::BraceGroup(sequence) => {
            vec![sequence]
        }
        CompoundCommand::Always(command) => vec![&command.body, &command.always_body],
        CompoundCommand::Arithmetic(_)
        | CompoundCommand::Time(_)
        | CompoundCommand::Conditional(_)
        | CompoundCommand::Coproc(_) => Vec::new(),
    }
}

fn statements_of(compound: &CompoundCommand) -> Vec<&Stmt> {
    match compound {
        CompoundCommand::Coproc(command) => vec![&command.body],
        CompoundCommand::Time(command) => command.command.as_deref().into_iter().collect(),
        CompoundCommand::If(_)
        | CompoundCommand::For(_)
        | CompoundCommand::Repeat(_)
        | CompoundCommand::Foreach(_)
        | CompoundCommand::ArithmeticFor(_)
        | CompoundCommand::While(_)
        | CompoundCommand::Until(_)
        | CompoundCommand::Case(_)
        | CompoundCommand::Select(_)
        | CompoundCommand::Subshell(_)
        | CompoundCommand::BraceGroup(_)
        | CompoundCommand::Arithmetic(_)
        | CompoundCommand::Conditional(_)
        | CompoundCommand::Always(_) => Vec::new(),
    }
}

fn printf_output(arguments: &[ShellWord], name_range: &Range<usize>) -> CommandOutput {
    let range = argument_range(arguments, name_range);
    let unknown = CommandOutput::Text(WrittenText::Unknown, range.clone());
    let Some((format, values)) = arguments.split_first() else {
        return unknown;
    };
    if format
        .literal
        .as_deref()
        .is_some_and(|format| format.starts_with('-'))
    {
        return if format.literal.as_deref() == Some("-v") {
            CommandOutput::Nothing
        } else {
            unknown
        };
    }
    let Some(format) = &format.literal else {
        return unknown;
    };
    let Some(values) = values
        .iter()
        .map(|word| word.literal.clone())
        .collect::<Option<Vec<WrittenLiteral>>>()
    else {
        return unknown;
    };
    match printf_text(format, &values) {
        Some(text) => CommandOutput::Text(WrittenText::Literal(text), range),
        None => unknown,
    }
}

fn cat_output(command: &ShellCommand, name_range: &Range<usize>) -> CommandOutput {
    let reads_standard_input = command
        .arguments
        .iter()
        .all(|word| word.literal.as_deref() == Some("-"));
    let input = command.redirections.iter().rev().find(|redirection| {
        matches!(
            redirection.operator,
            RedirectionOperator::HereDocument
                | RedirectionOperator::HereString
                | RedirectionOperator::Input
                | RedirectionOperator::InputDuplicate
        ) && matches!(redirection.file_descriptor, None | Some(0))
    });
    let unknown = CommandOutput::Text(WrittenText::Unknown, name_range.clone());
    if !reads_standard_input {
        return unknown;
    }
    let Some(input) = input else {
        return unknown;
    };
    match (input.operator, &input.here_document, &input.target) {
        (RedirectionOperator::HereDocument, Some(body), _) => CommandOutput::Text(
            body.literal
                .clone()
                .map_or(WrittenText::Unknown, WrittenText::Literal),
            body.range.clone(),
        ),
        (RedirectionOperator::HereString, _, Some(word)) => CommandOutput::Text(
            word.literal
                .clone()
                .map_or(WrittenText::Unknown, |mut text| {
                    text.push_decoded("\n");
                    WrittenText::Literal(text)
                }),
            word.range.clone(),
        ),
        (RedirectionOperator::Input, _, Some(word))
            if word.literal.as_deref() == Some("/dev/null") =>
        {
            CommandOutput::Nothing
        }
        (
            RedirectionOperator::Output
            | RedirectionOperator::Append
            | RedirectionOperator::OutputDuplicate
            | RedirectionOperator::BothOutputs
            | RedirectionOperator::BothOutputsAppended
            | RedirectionOperator::Input
            | RedirectionOperator::InputDuplicate
            | RedirectionOperator::HereDocument
            | RedirectionOperator::HereString,
            _,
            _,
        ) => unknown,
    }
}

fn switch_to_append(redirection: &Redirection) -> Redirection {
    let operator = match redirection.operator {
        RedirectionOperator::Output => RedirectionOperator::Append,
        RedirectionOperator::BothOutputs => RedirectionOperator::BothOutputsAppended,
        unchanged @ (RedirectionOperator::Append
        | RedirectionOperator::OutputDuplicate
        | RedirectionOperator::BothOutputsAppended
        | RedirectionOperator::Input
        | RedirectionOperator::InputDuplicate
        | RedirectionOperator::HereDocument
        | RedirectionOperator::HereString) => unchanged,
    };
    Redirection {
        operator,
        ..redirection.clone()
    }
}

/// `set -n` and `set -o noexec` make the shell read the rest of the script without running it.
///
/// - [Bash Reference Manual, The Set Builtin][set]
///
/// [set]: https://www.gnu.org/software/bash/manual/html_node/The-Set-Builtin.html
fn enables_noexec(arguments: &[ShellWord]) -> bool {
    arguments.iter().enumerate().any(|(index, word)| {
        let Some(option) = word.literal.as_deref() else {
            return false;
        };
        let short_flags = option
            .strip_prefix('-')
            .filter(|flags| !flags.starts_with('-'));
        short_flags.is_some_and(|flags| flags.contains('n') && !flags.contains('o'))
            || (option == "-o"
                && arguments
                    .get(index + 1)
                    .and_then(|next| next.literal.as_deref())
                    == Some("noexec"))
    })
}

fn text_under(execution: Execution, text: WrittenText) -> WrittenText {
    match execution {
        Execution::Always => text,
        Execution::Conditionally => WrittenText::Unknown,
    }
}

fn argument_range(arguments: &[ShellWord], name_range: &Range<usize>) -> Range<usize> {
    match (arguments.first(), arguments.last()) {
        (Some(first), Some(last)) => first.range.start..last.range.end,
        _ => name_range.clone(),
    }
}

fn variable_name_of_word<'a>(source: &'a str, word: &ShellWord) -> Option<&'a str> {
    let raw = &source[word.range.clone()];
    let unquoted = raw
        .strip_prefix('"')
        .and_then(|inner| inner.strip_suffix('"'))
        .unwrap_or(raw);
    let name = unquoted.strip_prefix('$')?;
    let name = name
        .strip_prefix('{')
        .and_then(|inner| inner.strip_suffix('}'))
        .unwrap_or(name);
    Some(name)
}

enum DecodedEscapes {
    Complete(String),
    /// `\c` in the text of `echo` or of a `printf` `%b` argument ends all output of the command.
    OutputStops(String),
}

fn decode_backslash_escapes(value: &str) -> Option<DecodedEscapes> {
    let mut decoded = String::new();
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            decoded.push(character);
            continue;
        }
        match characters.next() {
            Some('n') => decoded.push('\n'),
            Some('t') => decoded.push('\t'),
            Some('r') => decoded.push('\r'),
            Some('\\') => decoded.push('\\'),
            Some('c') => return Some(DecodedEscapes::OutputStops(decoded)),
            Some(_) => return None,
            None => decoded.push('\\'),
        }
    }
    Some(DecodedEscapes::Complete(decoded))
}

fn printf_text(format: &WrittenLiteral, values: &[WrittenLiteral]) -> Option<WrittenLiteral> {
    let mut text = WrittenLiteral::default();
    let mut remaining = values.iter();
    loop {
        let mut characters = format.char_indices().peekable();
        let mut conversions = 0;
        while let Some((index, character)) = characters.next() {
            match character {
                '\\' => match characters.next().map(|(_, escaped)| escaped) {
                    Some('n') => text.push_decoded("\n"),
                    Some('t') => text.push_decoded("\t"),
                    Some('r') => text.push_decoded("\r"),
                    Some('\\') => text.push_decoded("\\"),
                    Some('"') => text.push_decoded("\""),
                    Some('\'') => text.push_decoded("'"),
                    Some(_) => return None,
                    None => text.push_decoded("\\"),
                },
                '%' => match characters.next().map(|(_, conversion)| conversion) {
                    Some('%') => text.push_decoded("%"),
                    Some('s') => {
                        conversions += 1;
                        if let Some(value) = remaining.next() {
                            text.push(value);
                        }
                    }
                    Some('b') => {
                        conversions += 1;
                        if let Some(value) = remaining.next() {
                            match decode_backslash_escapes(value)? {
                                DecodedEscapes::Complete(decoded) => text.push_decoded(&decoded),
                                DecodedEscapes::OutputStops(decoded) => {
                                    text.push_decoded(&decoded);
                                    return Some(text);
                                }
                            }
                        }
                    }
                    Some(_) | None => return None,
                },
                other => text.push_part_of(format, index..index + other.len_utf8())?,
            }
        }
        if conversions == 0 || remaining.len() == 0 {
            break;
        }
    }
    Some(text)
}
