use crate::*;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Linux,
    MacOs,
    Windows,
}

impl Os {
    pub fn runner_name(self) -> &'static str {
        match self {
            Self::Linux => "Linux",
            Self::MacOs => "macOS",
            Self::Windows => "Windows",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hosting {
    GitHub,
    SelfHosted,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Runner<'a> {
    pub os: Option<Os>,
    pub hosting: Option<Hosting>,
    pub arch: Option<Architecture>,
    pub profile: Option<&'a RunnerProfile>,
    pub workspace: Option<&'a str>,
}

/// Supplied axes and any unresolved insertions. A missing axis in a row
/// without insertions is absent. A present runtime cell has unknown content.
#[derive(Debug, Default)]
pub struct MatrixRow {
    pub cells: BTreeMap<String, Value>,
    pub insertions: Vec<ExpressionId>,
}
impl<const N: usize> From<[(String, Value); N]> for MatrixRow {
    fn from(cells: [(String, Value); N]) -> Self {
        Self {
            cells: cells.into(),
            insertions: vec![],
        }
    }
}
impl MatrixRow {
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.cells
            .iter()
            .find(|(axis, _)| axis.eq_ignore_ascii_case(key))
            .map(|(_, value)| value)
    }
}

/// A concrete reusable workflow invocation, including the caller's permissions.
#[derive(Clone, Copy, Debug)]
pub struct Caller<'a> {
    invocation: Option<(JobInstance<'a>, &'a Workflow)>,
    workflow: &'a Workflow,
    job: &'a Job,
    pub trust_boundary: Option<TrustBoundary>,
    parent: Option<&'a Caller<'a>>,
}

impl Workflow {
    pub fn caller(&self, id: &str) -> Option<Caller<'_>> {
        let job = self.job(id)?;
        matches!(job.kind, JobKind::Call { .. }).then_some(Caller {
            invocation: None,
            workflow: self,
            trust_boundary: None,
            parent: None,
            job,
        })
    }
}

impl<'a> Caller<'a> {
    pub(crate) fn from_instance(instance: JobInstance<'a>, target: &'a Workflow) -> Self {
        Self {
            invocation: Some((instance, target)),
            workflow: instance.workflow(),
            job: instance.job(),
            trust_boundary: None,
            parent: instance.scenario().caller.as_ref(),
        }
    }
    pub fn instance(self) -> Option<JobInstance<'a>> {
        self.invocation.map(|pair| pair.0)
    }
    pub fn target(self) -> Option<&'a Workflow> {
        if let Some((_, target)) = self.invocation {
            return Some(target);
        }
        let JobKind::Call { workflow, .. } = &self.job.kind else {
            return None;
        };
        workflow.target()
    }
    pub fn input(self, name: &str) -> Option<Argument<'a, InputType>> {
        let JobKind::Call { workflow, .. } = &self.job.kind else {
            return None;
        };
        crate::declaration::argument(&self.target()?.contract()?.inputs, &workflow.inputs, name)
    }
    /// Resolve explicit or inherited secrets using this execution's contract.
    pub fn secret(self, name: &str) -> Option<SecretBinding<'a>> {
        let mut binding = self.job.secret(name)?;
        binding.declaration = self
            .target()?
            .contract()?
            .secrets
            .iter()
            .find(|s| s.id.value.eq_ignore_ascii_case(name));
        Some(binding)
    }
    /// Connect another invocation only if the parent's call resolves to this workflow.
    pub fn via(mut self, parent: &'a Caller<'a>) -> Option<Self> {
        if self.invocation.is_some()
            || parent.target()?.key() != self.workflow.key()
            || parent.chain().any(|ancestor| {
                self.target()
                    .is_some_and(|t| t.key() == ancestor.workflow.key())
            })
        {
            return None;
        }
        self.parent = Some(parent);
        Some(self)
    }

    pub fn chain(self) -> impl Iterator<Item = Self> {
        std::iter::successors(Some(self), |site| site.parent.copied())
    }

    pub fn workflow(self) -> &'a Workflow {
        self.workflow
    }
    pub fn job(self) -> &'a Job {
        self.job
    }
}

/// A partial assignment. Omitted dimensions leave matching facts conditional.
/// One row describes one combination, so correlated axes stay together.
#[derive(Debug, Default)]
pub struct Scenario<'a> {
    /// Share this identity between the matrix rows and dependent jobs of
    /// one root workflow run. A fresh scenario starts an independent run.
    pub root_run: WorkflowRunId,
    /// The observed state of the initiating workflow, shared by its callees.
    pub run_state: WorkflowRunState,
    pub expansion: Expansion,
    pub attempts: Attempts,
    pub event: Option<&'a Event<'a>>,
    pub inputs: BTreeMap<String, Value>,
    pub configuration: BTreeMap<String, Value>,
    pub runner: Runner<'a>,
    /// Per-operation resolutions to a common path, including mounts.
    pub resolved_paths: BTreeMap<OperationId, BTreeMap<FilePath, FilePath>>,
    pub shell_invocations: BTreeMap<OperationId, ShellResolution>,
    pub matrix: Option<&'a MatrixRow>,
    pub caller: Option<Caller<'a>>,
    pub debug: Option<bool>,
    /// Assertions true across all instances, distinct from observations in an attempt.
    pub conditions: Vec<(&'a Expression, bool)>,
}

/// Attach a predicate to a fact once, then inspect it under several scenarios.
#[derive(Debug, Clone, PartialEq)]
pub enum Predicate {
    Os(Os),
    Hosting(Hosting),
    Event(EventKind),
    Activity(Activity),
    FromFork,
    Input { name: String, value: Value },
    Job(JobId),
    Configuration { name: String, value: Value },
    Need { job: JobId, status: Status },
    Instance(ScenarioId),
    Matrix { key: String, value: Value },
    Caller(JobId),
    ActionPath(Vec<StepId>),
    Debug(bool),
    Condition(Expression),
    CommandSucceeds(CommandId),
    Not(Box<Predicate>),
    All(Vec<Predicate>),
    Any(Vec<Predicate>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Match {
    Yes,
    No,
    Maybe,
}

impl Match {
    pub(crate) fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::No, _) | (_, Self::No) => Self::No,
            (Self::Yes, Self::Yes) => Self::Yes,
            _ => Self::Maybe,
        }
    }

    fn invert(self) -> Self {
        match self {
            Self::Yes => Self::No,
            Self::No => Self::Yes,
            Self::Maybe => Self::Maybe,
        }
    }
}

impl From<Option<bool>> for Match {
    fn from(value: Option<bool>) -> Self {
        match value {
            Some(true) => Self::Yes,
            Some(false) => Self::No,
            None => Self::Maybe,
        }
    }
}

impl Scenario<'_> {
    pub fn condition(&self, expression: &Expression) -> Match {
        self.conditions
            .iter()
            .find(|(expr, _)| expr.key() == expression.key())
            .map(|(_, value)| *value)
            .into()
    }

    pub fn matches(&self, predicate: &Predicate) -> Match {
        self.evaluate(predicate, None, None, None)
    }

    pub fn matches_at(&self, predicate: &Predicate, site: &Site<'_>) -> Match {
        self.evaluate(predicate, Some(site.job.instance.job), Some(site), None)
    }
    pub fn matches_job(&self, predicate: &Predicate, job: JobId) -> Match {
        self.evaluate(predicate, Some(job), None, None)
    }
    pub(crate) fn condition_at(&self, e: &Expression, id: &OperationId) -> Match {
        self.attempt(id.job.instance.job)
            .conditions
            .get(&(id.clone(), e.key()))
            .copied()
            .map_or_else(|| self.condition(e), |b| Some(b).into())
    }
    /// Resolve an inner input against its immediate composite invocation.
    /// The caller can distinguish a default from a computed argument.
    pub fn composite_input<'a>(
        &'a self,
        site: &Site<'a>,
        name: &str,
    ) -> Option<Argument<'a, ActionInput>> {
        let caller = site.callers.last()?;
        let StepKind::Uses { action, .. } = &caller.kind else {
            return None;
        };
        let mut id = site.id();
        id.step = id.callers.pop()?;
        id.stage = Stage::Main;
        let target = self
            .attempt(id.job.instance.job)
            .actions
            .get(&id)
            .unwrap_or(&action.resolution)
            .target()?;
        crate::declaration::action_argument(&target.inputs, &action.inputs, name)
    }
    fn evaluate(
        &self,
        predicate: &Predicate,
        owner: Option<JobId>,
        site: Option<&Site<'_>>,
        invocation: Option<JobInstance<'_>>,
    ) -> Match {
        match predicate {
            Predicate::Os(os) => self.runner.os.map(|o| o == *os),
            Predicate::Hosting(hosting) => self.runner.hosting.map(|h| h == *hosting),
            Predicate::Event(event) => self.event.map(|e| e.kind == *event),
            Predicate::Matrix { key, value } => self.matrix.and_then(|row| match row.get(key) {
                Some(cell) => matches_value(cell, value),
                None if row.insertions.is_empty() => Some(false),
                None => None,
            }),
            Predicate::Job(id) => owner.map(|job| job == *id),
            Predicate::Input { name, value } => {
                if let Some(run) = invocation {
                    match site {
                        Some(site) => site
                            .input(name)
                            .and_then(|input| matches_value(&input.value(), value)),
                        None => run
                            .invocation()
                            .ok()
                            .and_then(|c| c.input(name))
                            .and_then(|input| matches_value(&input.value(), value)),
                    }
                } else if let Some(site) = site
                    && !site.callers.is_empty()
                {
                    self.composite_input(site, name)
                        .and_then(|input| matches_value(&input.value(), value))
                } else {
                    self.inputs
                        .iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case(name))
                        .and_then(|(_, v)| matches_value(v, value))
                }
            }
            Predicate::Configuration { name, value } => self
                .configuration
                .get(name)
                .and_then(|v| matches_value(v, value)),
            Predicate::Instance(id) => Some(*id == self.id()),
            Predicate::FromFork => self
                .event
                .and_then(|e| e.source.as_ref())
                .map(|s| matches!(s, ContributionSource::Fork(_))),
            Predicate::Activity(a) => self.event.and_then(|e| e.activity).map(|v| v == *a),
            Predicate::Need { job, status } => owner
                .and_then(|id| self.attempt(id).dependencies.get(job))
                .map(|s| s == status),
            Predicate::ActionPath(path) => {
                site.map(|s| s.callers.iter().map(|s| s.key()).eq(path.iter().copied()))
            }
            Predicate::Caller(site) => self.caller.map(|caller| caller.job.key() == *site),
            Predicate::Debug(debug) => self.debug.map(|d| d == *debug),
            Predicate::CommandSucceeds(command) => site.and_then(|s| {
                self.attempt(s.job.instance.job)
                    .command_success(&s.id(), *command)
            }),
            Predicate::Condition(expr) => {
                return site.map_or_else(
                    || self.condition(expr),
                    |s| self.condition_at(expr, &s.id()),
                );
            }
            Predicate::Not(p) => return self.evaluate(p, owner, site, invocation).invert(),
            Predicate::All(ps) => {
                return ps.iter().fold(Match::Yes, |m, p| {
                    m.and(self.evaluate(p, owner, site, invocation))
                });
            }
            Predicate::Any(ps) => {
                return ps
                    .iter()
                    .fold(Match::Yes, |m, p| {
                        m.and(self.evaluate(p, owner, site, invocation).invert())
                    })
                    .invert();
            }
        }
        .into()
    }

    pub(crate) fn matches_name(&self, left: &str, right: &str) -> Match {
        if left == right {
            Match::Yes
        } else if left.eq_ignore_ascii_case(right) {
            self.matches(&Predicate::Os(Os::Windows))
        } else {
            Match::No
        }
    }
}

impl JobInstance<'_> {
    /// A call's arguments see the enclosing inputs. Expressions authored by the
    /// selected action or reusable workflow see the inputs supplied to the call.
    pub(crate) fn matches_expression(
        self,
        operation: Option<&AtStep<'_>>,
        in_target: bool,
        predicate: &Predicate,
    ) -> Match {
        self.scenario().evaluate(
            predicate,
            Some(self.job().key()),
            operation.map(AtStep::site),
            in_target.then_some(self),
        )
    }
}

fn matches_value(a: &Value, b: &Value) -> Option<bool> {
    match (a, b) {
        (Value::Runtime | Value::Expression(_) | Value::Template(_), _)
        | (_, Value::Runtime | Value::Expression(_) | Value::Template(_)) => None,
        (Value::Array(items), Value::Array(other)) if items.len() == other.len() => {
            compare_fields(items.iter().zip(other))
        }
        (Value::Object(items), Value::Object(other)) if items.keys().eq(other.keys()) => {
            compare_fields(items.values().zip(other.values()))
        }
        _ => Some(a == b),
    }
}
fn compare_fields<'a>(items: impl Iterator<Item = (&'a Value, &'a Value)>) -> Option<bool> {
    let mut result = Some(true);
    for (a, b) in items {
        match matches_value(a, b) {
            Some(false) => return Some(false),
            None => result = None,
            Some(true) => {}
        }
    }
    result
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct WorkflowRunId(Id<Self>);
impl Default for WorkflowRunId {
    fn default() -> Self {
        Self(Id::fresh())
    }
}
impl<'a> Caller<'a> {
    /// Bind one callee scenario to this invocation and its initiating event.
    pub fn scenario(self) -> Option<Scenario<'a>> {
        let parent = self.instance()?.scenario();
        let inputs = self
            .target()?
            .contract()?
            .inputs
            .iter()
            .filter_map(|input| {
                Some((input.id.value.clone(), self.input(&input.id.value)?.value()))
            })
            .collect();
        Some(Scenario {
            inputs,
            root_run: parent.root_run,
            run_state: parent.run_state,
            event: parent.event,
            caller: Some(self),
            ..Scenario::default()
        })
    }
}

impl From<&Text> for Value {
    fn from(text: &Text) -> Self {
        match text {
            Text::Literal(s) => Self::String(s.clone()),
            Text::Expression(e) => Self::Expression(e.clone()),
            Text::Template(parts) => Self::Template(parts.clone()),
        }
    }
}

impl Argument<'_, InputType> {
    /// An unresolved insert may supply the input even when a default exists.
    pub fn value(&self) -> Value {
        if !self.is_absent() {
            return self.supplied_value().cloned().unwrap_or(Value::Runtime);
        }
        match &self.declaration.kind {
            InputType::Boolean(Some(default)) => match &default.value {
                Setting::Literal(b) => Value::Boolean(*b),
                Setting::Expression(e) => Value::Expression(e.clone()),
            },
            InputType::Number(Some(default)) => match &default.value {
                Setting::Literal(n) => Value::Number(*n),
                Setting::Expression(e) => Value::Expression(e.clone()),
            },
            InputType::String(Some(default)) => Value::from(&default.value),
            _ if self.declaration.required.as_ref().is_some_and(|r| r.value) => Value::Runtime,
            InputType::Boolean(None) => Value::Boolean(false),
            InputType::Number(None) => Value::Number(0.0),
            InputType::String(None) => Value::String(String::new()),
        }
    }
}

impl Argument<'_, ActionInput> {
    pub fn value(&self) -> Value {
        if !self.is_absent() {
            return self.supplied_value().cloned().unwrap_or(Value::Runtime);
        }
        self.declaration
            .kind
            .default
            .as_ref()
            .map_or_else(|| Value::String(String::new()), |d| Value::from(&d.value))
    }
}
