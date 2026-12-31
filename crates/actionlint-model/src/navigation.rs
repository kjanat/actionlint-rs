use crate::*;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// The lexical owner stays the same when several callers share a step.
#[derive(Debug, Clone, Copy)]
pub enum StepOwner<'a> {
    Job(&'a Workflow, &'a Job),
    Composite(&'a Action),
}

/// A borrowed index of declarations reachable from the supplied entry points.
/// Reaching a shared callee twice records two edges and one declaration.
#[derive(Default, Debug)]
pub struct Declarations<'a> {
    workflows: BTreeMap<WorkflowId, &'a Workflow>,
    actions: BTreeMap<ActionId, &'a Action>,
    jobs: BTreeMap<JobId, (&'a Workflow, &'a Job)>,
    steps: BTreeMap<StepId, (StepOwner<'a>, &'a Step)>,
    workflow_calls: BTreeMap<WorkflowId, Vec<&'a Job>>,
    action_calls: BTreeMap<ActionId, Vec<&'a Step>>,
    resolved_callers: BTreeMap<ActionId, BTreeSet<DeclarationOwner>>,
    documents: BTreeMap<DocumentId, &'a Source>,
    pub(crate) index: crate::occurrences::Index<'a>,
    links: Vec<ReadBinding>,
}

impl<'a> Declarations<'a> {
    pub fn from_workflow(workflow: &'a Workflow) -> Self {
        let mut declarations = Self::default();
        declarations.add_workflow(workflow);
        declarations
    }

    pub fn add_workflow(&mut self, workflow: &'a Workflow) {
        if self.workflows.insert(workflow.key(), workflow).is_some() {
            return;
        }
        self.documents
            .insert(workflow.source.key(), &workflow.source);
        self.index.workflow(workflow);
        for job in &workflow.jobs {
            self.index.job(job);
            self.jobs.insert(job.key(), (workflow, job));
            match &job.kind {
                JobKind::Steps(body) => {
                    self.index_steps(&body.steps, StepOwner::Job(workflow, job))
                }
                JobKind::Call { workflow: call, .. } => {
                    if let Some(target) = call.target() {
                        self.workflow_calls
                            .entry(target.key())
                            .or_default()
                            .push(job);
                        self.add_workflow(target);
                    }
                }
            }
        }
    }

    /// Index the actual caller paths of workspace actions before linking their
    /// expressions to bindings in the caller. Declaration callers remain lexical.
    pub fn add_execution(&mut self, execution: Execution<'a>) {
        self.add_workflow(execution.workflow());
        for operation in execution.timeline().operations() {
            self.add_operation(&operation);
        }
    }

    pub(crate) fn add_operation(&mut self, operation: &AtStep<'a>) {
        let Some(action) = operation.site().action() else {
            return;
        };
        self.add_action(action);
        let owners = self.resolved_callers.entry(action.key()).or_default();
        owners.insert(DeclarationOwner::Workflow(
            operation.execution().workflow().key(),
        ));
        owners.insert(DeclarationOwner::Job(operation.execution().job().key()));
        owners.insert(DeclarationOwner::Step(operation.step().key()));
        owners.extend(
            operation
                .site()
                .callers
                .iter()
                .map(|s| DeclarationOwner::Step(s.key())),
        );
    }

    pub fn add_action(&mut self, action: &'a Action) {
        if self.actions.insert(action.key(), action).is_some() {
            return;
        }
        self.documents.insert(action.source.key(), &action.source);
        self.index.action(action);
        if let ActionKind::Composite { steps, .. } = &action.runs {
            self.index_steps(steps.steps(), StepOwner::Composite(action));
        }
    }

    fn index_steps(&mut self, steps: &'a [Step], owner: StepOwner<'a>) {
        for step in steps {
            self.index.step(step);
            if let StepKind::Run { script, .. } = &step.kind {
                self.add_document(script.span.source());
            }
            self.steps.insert(step.key(), (owner, step));
            match &step.kind {
                StepKind::Parallel(group) => self.index_steps(group.steps(), owner),
                StepKind::Uses { action, .. } => {
                    if let Some(target) = action.target() {
                        self.action_calls
                            .entry(target.key())
                            .or_default()
                            .push(step);
                        self.add_action(target);
                    }
                }
                StepKind::Run { .. }
                | StepKind::Docker { .. }
                | StepKind::Wait(_)
                | StepKind::Cancel(_)
                | StepKind::WaitAll(_)
                | StepKind::Invalid(_) => {}
            }
        }
    }

    pub fn document(&self, key: DocumentId) -> Option<&'a Source> {
        self.documents.get(&key).copied()
    }
    pub fn workflow(&self, key: WorkflowId) -> Option<&'a Workflow> {
        self.workflows.get(&key).copied()
    }
    pub fn action(&self, key: ActionId) -> Option<&'a Action> {
        self.actions.get(&key).copied()
    }
    pub fn job(&self, key: JobId) -> Option<&'a Job> {
        self.jobs.get(&key).map(|p| p.1)
    }
    pub fn step(&self, key: StepId) -> Option<&'a Step> {
        self.steps.get(&key).map(|p| p.1)
    }
    pub fn job_owner(&self, key: JobId) -> Option<&'a Workflow> {
        self.jobs.get(&key).map(|p| p.0)
    }
    pub fn step_owner(&self, key: StepId) -> Option<StepOwner<'a>> {
        self.steps.get(&key).map(|p| p.0)
    }
    pub fn workflow_callers(&self, key: WorkflowId) -> &[&'a Job] {
        self.workflow_calls.get(&key).map_or(&[], Vec::as_slice)
    }
    pub fn action_callers(&self, key: ActionId) -> &[&'a Step] {
        self.action_calls.get(&key).map_or(&[], Vec::as_slice)
    }
}

impl Workflow {
    pub fn job_by_key(&self, key: JobId) -> Option<&Job> {
        self.jobs.iter().find(|job| job.key() == key)
    }

    /// A need cannot refer across workflows, even if an external declaration
    /// bears the same name.
    pub fn dependencies(&self, job: JobId) -> impl Iterator<Item = &Job> {
        self.job_by_key(job)
            .into_iter()
            .flat_map(|job| &job.needs)
            .filter_map(|need| {
                if let Need::Job(key) = need.value {
                    self.job_by_key(key)
                } else {
                    None
                }
            })
    }

    pub fn dependents(&self, job: JobId) -> impl Iterator<Item = &Job> {
        self.jobs.iter().filter(move |candidate| {
            self.dependencies(candidate.key())
                .any(|target| target.key() == job)
        })
    }
}

/// Where an expression, input or binding was authored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeclarationOwner {
    Workflow(WorkflowId),
    Job(JobId),
    Step(StepId),
    Action(ActionId),
    Configuration(DocumentId),
}

/// Identifies the kind of declaration a supplied resolution names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadTarget {
    StepOutput(StepOutputRef),
    JobOutput(JobOutputRef),
    WorkflowJobOutput(JobOutputRef),
    Input(InputId),
    Environment(BindingId),
    Matrix(BindingId),
    Configuration(BindingId),
    Secret(SecretId),
}

#[derive(Debug, Clone, Copy)]
pub enum InputDeclaration<'a> {
    Action(&'a Input<ActionInput>),
    Dispatch(&'a Input<DispatchType>),
    Workflow(&'a Input<InputType>),
}

/// A property or dynamic index can name a different declaration in each
/// scenario. Store every supplied edge, including the condition on that edge.
#[derive(Debug)]
pub struct ReadBinding {
    pub expression: ExpressionId,
    pub target: ReadTarget,
    pub when: Option<Predicate>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LinkError {
    MissingExpression,
    MissingTarget,
    WrongContext,
    WrongOwner,
}

impl<'a> Declarations<'a> {
    /// Adds auxiliary source files, including scripts loaded by an action.
    pub fn add_document(&mut self, source: &'a Source) {
        self.documents.insert(source.key(), source);
    }
    pub fn add_configuration(&mut self, binding: &'a Located<Entry>) {
        self.add_document(binding.span.source());
        self.index.entry(
            DeclarationOwner::Configuration(binding.span.source().key()),
            binding,
            ContextName::Vars,
        );
    }
    pub fn expression(&self, id: ExpressionId) -> Option<&'a Expression> {
        self.index.expressions.get(&id).map(|p| p.0)
    }
    pub fn expression_owners(&self, id: ExpressionId) -> &[DeclarationOwner] {
        self.index.expressions.get(&id).map_or(&[], |p| &p.1)
    }
    pub fn reference(&self, id: ReferenceId) -> Option<&'a Located<Read>> {
        self.index.references.get(&id).map(|p| p.0)
    }
    pub fn reference_expression(&self, id: ReferenceId) -> Option<&'a Expression> {
        self.index.references.get(&id).map(|p| p.1)
    }
    pub fn binding(&self, id: BindingId) -> Option<&'a Located<Entry>> {
        self.index.bindings.get(&id).map(|p| p.0)
    }
    pub fn binding_owner(&self, id: BindingId) -> Option<DeclarationOwner> {
        self.index.bindings.get(&id).map(|p| p.1)
    }
    pub fn input(&self, id: InputId) -> Option<InputDeclaration<'a>> {
        self.index.inputs.get(&id).map(|p| p.0)
    }
    pub fn input_owner(&self, id: InputId) -> Option<DeclarationOwner> {
        self.index.inputs.get(&id).map(|p| p.1)
    }
    pub fn secret(&self, id: SecretId) -> Option<&'a Secret> {
        self.index.secrets.get(&id).map(|p| p.0)
    }
    pub fn secret_owner(&self, id: SecretId) -> Option<WorkflowId> {
        self.index.secrets.get(&id).map(|p| p.1)
    }

    /// Record a resolution established by a caller. The graph rejects dangling
    /// IDs and edges that cross contexts, without resolving names itself.
    pub fn link(
        &mut self,
        expression: ExpressionId,
        target: ReadTarget,
        when: Option<Predicate>,
    ) -> Result<(), LinkError> {
        let expr = self
            .expression(expression)
            .ok_or(LinkError::MissingExpression)?;
        let context = match target {
            ReadTarget::StepOutput(ref output) => {
                self.step(output.step).map(|_| ContextName::Steps)
            }
            ReadTarget::JobOutput(ref output) => self.job(output.job).map(|_| ContextName::Needs),
            ReadTarget::WorkflowJobOutput(ref output) => {
                self.job(output.job).map(|_| ContextName::Jobs)
            }
            ReadTarget::Input(id) => self.input(id).map(|_| ContextName::Inputs),
            ReadTarget::Secret(id) => self.secret(id).map(|_| ContextName::Secrets),
            ReadTarget::Environment(id)
            | ReadTarget::Matrix(id)
            | ReadTarget::Configuration(id) => {
                let (_, _, kind) = self
                    .index
                    .bindings
                    .get(&id)
                    .ok_or(LinkError::MissingTarget)?;
                let expected = match target {
                    ReadTarget::Matrix(_) => ContextName::Matrix,
                    ReadTarget::Environment(_) => ContextName::Env,
                    ReadTarget::Configuration(_) => ContextName::Vars,
                    ReadTarget::Input(_)
                    | ReadTarget::Secret(_)
                    | ReadTarget::StepOutput(_)
                    | ReadTarget::JobOutput(_)
                    | ReadTarget::WorkflowJobOutput(_) => unreachable!(),
                };
                if *kind != Some(expected) {
                    return Err(LinkError::WrongContext);
                }
                Some(expected)
            }
        }
        .ok_or(LinkError::MissingTarget)?;
        if expr.read_context() != Some(context) {
            return Err(LinkError::WrongContext);
        }
        if !self
            .expression_owners(expression)
            .iter()
            .any(|owner| self.visible(*owner, &target))
        {
            return Err(LinkError::WrongOwner);
        }
        if self
            .targets(expression)
            .any(|link| link.target == target && link.when == when)
        {
            return Ok(());
        }
        self.links.push(ReadBinding {
            expression,
            target,
            when,
        });
        Ok(())
    }

    fn container(&self, owner: DeclarationOwner) -> Option<DeclarationOwner> {
        match owner {
            DeclarationOwner::Step(id) => Some(match self.step_owner(id)? {
                StepOwner::Job(_, j) => DeclarationOwner::Job(j.key()),
                StepOwner::Composite(a) => DeclarationOwner::Action(a.key()),
            }),
            DeclarationOwner::Job(id) => {
                Some(DeclarationOwner::Workflow(self.job_owner(id)?.key()))
            }
            DeclarationOwner::Action(_)
            | DeclarationOwner::Workflow(_)
            | DeclarationOwner::Configuration(_) => None,
        }
    }

    fn visible(&self, owner: DeclarationOwner, target: &ReadTarget) -> bool {
        use DeclarationOwner::Action;
        use DeclarationOwner::Job;
        use DeclarationOwner::Step;
        use DeclarationOwner::Workflow;
        let scope = if matches!(owner, Step(_)) {
            self.container(owner)
        } else {
            Some(owner)
        };
        let interface = match scope {
            Some(Job(id)) => self.container(Job(id)),
            _ => scope,
        };
        match target {
            ReadTarget::Configuration(_) => true,
            ReadTarget::StepOutput(r) => self.container(Step(r.step)) == scope,
            ReadTarget::JobOutput(r) => {
                let Some(Job(id)) = scope else { return false };
                self.job_owner(id)
                    .is_some_and(|w| w.dependencies(id).any(|j| j.key() == r.job))
            }
            ReadTarget::WorkflowJobOutput(r) => self.container(Job(r.job)) == Some(owner),
            ReadTarget::Input(id) => self.input_owner(*id) == interface,
            ReadTarget::Secret(id) => self.secret_owner(*id).map(Workflow) == interface,
            ReadTarget::Environment(id) | ReadTarget::Matrix(id) => {
                let Some(binding) = self.binding_owner(*id) else {
                    return false;
                };
                owner == binding
                    || scope == Some(binding)
                    || interface == Some(binding)
                    || matches!(scope, Some(Action(id)) if self.inherited_from(id,binding))
            }
        }
    }

    fn inherited_from(&self, action: ActionId, binding: DeclarationOwner) -> bool {
        let mut pending = vec![action];
        let mut seen = BTreeSet::new();
        while let Some(action) = pending.pop() {
            if !seen.insert(action) {
                continue;
            }
            if self
                .resolved_callers
                .get(&action)
                .is_some_and(|owners| owners.contains(&binding))
            {
                return true;
            }
            for caller in self.action_callers(action) {
                if binding == DeclarationOwner::Step(caller.key()) {
                    return true;
                }
                match self.step_owner(caller.key()) {
                    Some(StepOwner::Job(workflow, job)) => {
                        if binding == DeclarationOwner::Workflow(workflow.key())
                            || binding == DeclarationOwner::Job(job.key())
                        {
                            return true;
                        }
                    }
                    Some(StepOwner::Composite(parent)) => pending.push(parent.key()),
                    None => {}
                }
            }
        }
        false
    }

    pub(crate) fn binding_source(
        &self,
        run: JobInstance<'_>,
        step: Option<&AtStep<'_>>,
        id: BindingId,
    ) -> Option<ValueAt> {
        match self.binding_owner(id)? {
            DeclarationOwner::Step(owner) => {
                let mut op = step?.id();
                op.stage = Stage::Main;
                while op.step != owner {
                    op.step = op.callers.pop()?;
                }
                Some(ValueAt::OperationBinding(op, id))
            }
            DeclarationOwner::Action(owner) if step?.site().action()?.key() == owner => {
                Some(ValueAt::OperationBinding(step?.id(), id))
            }
            DeclarationOwner::Workflow(owner) if run.workflow().key() == owner => {
                Some(ValueAt::Binding(run.run_id(), id))
            }
            DeclarationOwner::Job(owner) if run.job().key() == owner => {
                Some(ValueAt::Binding(run.run_id(), id))
            }
            DeclarationOwner::Configuration(_) => Some(ValueAt::Binding(run.run_id(), id)),
            DeclarationOwner::Action(_)
            | DeclarationOwner::Job(_)
            | DeclarationOwner::Workflow(_) => None,
        }
    }

    pub(crate) fn targets_action(&self, step: &AtStep<'_>, expression: ExpressionId) -> bool {
        step.site().action().is_some_and(|action| {
            self.expression_owners(expression)
                .contains(&DeclarationOwner::Action(action.key()))
        })
    }

    pub fn targets(&self, id: ExpressionId) -> impl Iterator<Item = &ReadBinding> {
        self.links.iter().filter(move |link| link.expression == id)
    }
    pub fn consumers(&self, target: ReadTarget) -> impl Iterator<Item = &ReadBinding> {
        self.links.iter().filter(move |link| link.target == target)
    }
}

impl Expression {
    pub fn read_context(&self) -> Option<ContextName> {
        match self.node() {
            Expr::Index { base, .. } | Expr::Property { base, .. } | Expr::Filter(base) => {
                base.read_context()
            }
            Expr::Read(r) => Some(match &r.value {
                Read::Context(c) | Read::Unresolved { context: c, .. } => *c,
                Read::Env(_) => ContextName::Env,
                Read::Input(_) => ContextName::Inputs,
                Read::Variable(_) => ContextName::Vars,
                Read::Secret(_) => ContextName::Secrets,
                Read::Matrix(_) => ContextName::Matrix,
                Read::StepOutput(_) | Read::StepOutcome(_) | Read::StepConclusion(_) => {
                    ContextName::Steps
                }
                Read::WorkflowJobOutput(_) | Read::WorkflowJobResult(_) => ContextName::Jobs,
                Read::JobOutput(_) | Read::JobResult(_) => ContextName::Needs,
            }),
            Expr::Literal(_)
            | Expr::Not(_)
            | Expr::Binary { .. }
            | Expr::Call { .. }
            | Expr::UnresolvedCall { .. }
            | Expr::Invalid(_) => None,
        }
    }
}
