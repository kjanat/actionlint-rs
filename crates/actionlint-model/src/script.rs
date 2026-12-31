//! Facts provided by script readers. Commands describe source occurrences.
//! Their executions are local to an operation, including the composite call path.
use crate::*;
use std::ops::Range;

/// A command occurrence within one operation. All iterations share this identity.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CommandRunId {
    pub operation: OperationId,
    pub command: CommandId,
}

#[derive(Debug)]
pub enum CommandArgument {
    Text(Text),
    Variable(String),
    Capture(CommandId),
    Concat(Vec<CommandArgument>),
    Expansion(Span),
}
impl From<&str> for CommandArgument {
    fn from(value: &str) -> Self {
        Self::Text(value.into())
    }
}

#[derive(Debug)]
pub enum Program {
    Executable {
        name: String,
        resolved: Option<FilePath>,
    },
    Builtin(String),
    Dynamic(CommandArgument),
    Assignment,
    Function(String),
}
#[derive(Debug)]
pub enum Stream {
    File(FilePath),
    Descriptor(u32),
    RunnerFile(RunnerFile),
    HereDocument(Text),
}
#[derive(Debug)]
pub enum Redirect {
    Read(Stream),
    Append(Stream),
    Replace(Stream),
    Close,
}
#[derive(Debug)]
pub struct Redirection {
    pub descriptor: u32,
    pub redirect: Redirect,
}

#[derive(Debug)]
pub enum Accessed {
    Variable(String),
    File(FilePath),
    Expression(Expression),
    RunnerFile(RunnerFile),
    Dynamic(CommandArgument),
}

#[derive(Debug)]
pub struct Assignment {
    pub name: String,
    pub value: CommandArgument,
    pub scope: VariableScope,
}
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum VariableScope {
    Process,
    Shell,
    Exported,
    Local,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Termination {
    Exit(i32),
    Signal(i32),
    Replaced,
    Unknown,
}
/// Index in the supplied execution order of one operation, including other commands.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CommandObservationId {
    pub operation: OperationId,
    pub index: usize,
}

#[derive(Debug)]
pub struct CommandObservation {
    pub id: CommandObservationId,
    pub command: CommandId,
    pub termination: Termination,
}

impl Attempt {
    /// Record one execution, preserving interleaved commands and loop iterations.
    pub fn record_command(
        &mut self,
        run: CommandRunId,
        termination: Termination,
    ) -> CommandObservationId {
        let observations = self
            .command_observations
            .entry(run.operation.clone())
            .or_default();
        let id = CommandObservationId {
            operation: run.operation,
            index: observations.len(),
        };
        observations.push(CommandObservation {
            id: id.clone(),
            command: run.command,
            termination,
        });
        id
    }

    /// A predicate on the source occurrence is definite only for agreeing executions.
    pub(crate) fn command_success(
        &self,
        operation: &OperationId,
        command: CommandId,
    ) -> Option<bool> {
        let mut result = None;
        for observation in self
            .command_observations
            .get(operation)?
            .iter()
            .filter(|o| o.command == command)
        {
            let success = match observation.termination {
                Termination::Exit(code) => code == 0,
                Termination::Signal(_) => false,
                Termination::Replaced | Termination::Unknown => return None,
            };
            if result.is_some_and(|prior| prior != success) {
                return None;
            }
            result = Some(success);
        }
        result
    }
}

#[derive(Debug)]
pub struct Command {
    id: CommandId,
    pub source: Span,
    pub program: Program,
    pub arguments: Vec<CommandArgument>,
    pub assignments: Vec<Assignment>,
    pub reads: Vec<Accessed>,
    pub redirections: Vec<Redirection>,
    pub when: Option<Predicate>,
    pub possible_exits: Vec<Termination>,
}
impl Command {
    pub fn new(source: Span, program: Program) -> Self {
        Self {
            id: CommandId::fresh(),
            source,
            program,
            arguments: vec![],
            assignments: vec![],
            reads: vec![],
            redirections: vec![],
            when: None,
            possible_exits: vec![],
        }
    }
    pub fn key(&self) -> CommandId {
        self.id
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Transfer {
    Next,
    OnSuccess,
    OnFailure,
    Pipe,
    Fork,
    Substitution,
    LoopBack,
}
#[derive(Debug)]
pub struct ControlFlow {
    pub from: CommandId,
    pub to: CommandId,
    pub transfer: Transfer,
}
#[derive(Debug)]
pub enum ScriptOrigin {
    Source(Span),
    Substitution(Expression),
    Runner(ScriptEdit),
}
#[derive(Debug)]
pub struct Segment {
    pub script: Range<usize>,
    pub origin: ScriptOrigin,
}
#[derive(Debug)]
pub struct RenderedScript {
    pub text: String,
    pub segments: Vec<Segment>,
}
/// Multiple renderings can share a command graph and remain conditional.
#[derive(Debug, Default)]
pub struct ScriptFacts {
    pub commands: Vec<Command>,
    pub flow: Vec<ControlFlow>,
    pub renderings: Vec<(Option<Predicate>, RenderedScript)>,
}
impl ScriptFacts {
    pub fn command(&self, id: CommandId) -> Option<&Command> {
        self.commands.iter().find(|c| c.key() == id)
    }
}
#[derive(Debug)]
pub struct CommandRun<'a> {
    pub id: CommandRunId,
    pub declaration: &'a Command,
    pub applies: Match,
}

impl<'a> AtStep<'a> {
    /// Every supplied execution at this site, in observation order.
    pub fn command_observations(&self) -> &'a [CommandObservation] {
        self.execution()
            .instance()
            .attempt()
            .command_observations
            .get(&self.id())
            .map_or(&[], Vec::as_slice)
    }
    pub fn script_facts(&self) -> Option<&'a ScriptFacts> {
        self.execution()
            .facts()
            .script(self.step(), self.site().stage)
    }
    pub fn commands(&self) -> impl Iterator<Item = CommandRun<'a>> + '_ {
        self.script_facts()
            .into_iter()
            .flat_map(|f| &f.commands)
            .map(|command| CommandRun {
                id: CommandRunId {
                    operation: self.id(),
                    command: command.key(),
                },
                declaration: command,
                applies: self
                    .applies()
                    .and(command.when.as_ref().map_or(Match::Yes, |p| {
                        self.execution().scenario().matches_at(p, self.site())
                    })),
            })
    }
    pub fn renderings(&self) -> impl Iterator<Item = (Match, &'a RenderedScript)> + '_ {
        self.script_facts()
            .into_iter()
            .flat_map(|f| &f.renderings)
            .filter_map(|(when, script)| {
                let applies = self.applies().and(when.as_ref().map_or(Match::Yes, |p| {
                    self.execution().scenario().matches_at(p, self.site())
                }));
                (applies != Match::No).then_some((applies, script))
            })
    }
    pub fn command_effects(&self, id: CommandId) -> impl Iterator<Item = Applied<'a>> + '_ {
        self.effects()
            .filter(move |e| e.command.is_some_and(|c| c.key() == id))
    }
}
impl Applied<'_> {
    pub fn command_id(&self) -> Option<CommandRunId> {
        Some(CommandRunId {
            operation: self.producer.id(),
            command: self.command?.key(),
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ScriptError {
    DanglingCommand(CommandId),
    InvalidSegment { rendering: usize, segment: usize },
}

impl Facts {
    /// Check references within the supplied graph without assuming a topological
    /// order. A script can contain loops and multiple commands on one line.
    pub fn validate_script(&self, step: &Step, stage: Stage) -> Result<(), ScriptError> {
        let script = self.script(step, stage);
        let check = |id| {
            if script.is_some_and(|s| s.command(id).is_some()) {
                Ok(())
            } else {
                Err(ScriptError::DanglingCommand(id))
            }
        };
        fn visit(
            arg: &CommandArgument,
            check: &impl Fn(CommandId) -> Result<(), ScriptError>,
        ) -> Result<(), ScriptError> {
            match arg {
                CommandArgument::Capture(id) => check(*id),
                CommandArgument::Concat(parts) => parts.iter().try_for_each(|a| visit(a, check)),
                CommandArgument::Text(_)
                | CommandArgument::Expansion(_)
                | CommandArgument::Variable(_) => Ok(()),
            }
        }
        fn predicate(
            p: &Predicate,
            check: &impl Fn(CommandId) -> Result<(), ScriptError>,
        ) -> Result<(), ScriptError> {
            if let Predicate::CommandSucceeds(id) = p {
                check(*id)?;
            }
            if let Predicate::All(ps) | Predicate::Any(ps) = p {
                for p in ps {
                    predicate(p, check)?;
                }
            }
            if let Predicate::Not(p) = p {
                predicate(p, check)?;
            }
            Ok(())
        }
        for change in self.stage_effects(step, stage).into_iter().flatten() {
            if let Some(id) = change.command {
                check(id)?;
            }
            if let Effect::Process { process, .. } = change.operation.value {
                check(process)?;
            }
            if let Some(p) = &change.when {
                predicate(p, &check)?;
            }
        }
        let Some(script) = script else { return Ok(()) };
        for edge in &script.flow {
            check(edge.from)?;
            check(edge.to)?;
        }
        for command in &script.commands {
            if let Some(p) = &command.when {
                predicate(p, &check)?;
            }
            for arg in &command.arguments {
                visit(arg, &check)?;
            }
            for a in &command.assignments {
                visit(&a.value, &check)?;
            }
            if let Program::Dynamic(arg) = &command.program {
                visit(arg, &check)?;
            }
            for read in &command.reads {
                if let Accessed::Dynamic(arg) = read {
                    visit(arg, &check)?;
                }
            }
        }
        for (rendering, (when, rendered)) in script.renderings.iter().enumerate() {
            if let Some(p) = when {
                predicate(p, &check)?;
            }
            let mut end = 0;
            for (segment, s) in rendered.segments.iter().enumerate() {
                if s.script.start < end || rendered.text.get(s.script.clone()).is_none() {
                    return Err(ScriptError::InvalidSegment { rendering, segment });
                }
                end = s.script.end;
            }
        }
        Ok(())
    }
}
