//! Value flow across selected executions. An edge describes a dependency,
//! including its availability at that boundary. Trace also retains withheld
//! and skipped paths so a missing output can be explained.
use crate::*;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// Supplied by the service or runner. An empty job output or one matching a
/// masked secret is withheld even when the producing command ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Export {
    Published,
    Withheld(Suppression),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Suppression {
    Empty,
    Masked,
    FailedEvaluation,
    Credential(Withheld),
}

/// Availability on one edge, before considering its upstream dependencies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvailabilityAtRead {
    Available,
    Possible,
    Skipped,
    Pending,
    Absent,
    Unobserved,
    Withheld(Suppression),
}

impl From<CredentialStatus> for AvailabilityAtRead {
    fn from(status: CredentialStatus) -> Self {
        match status {
            CredentialStatus::Available => Self::Available,
            CredentialStatus::Absent => Self::Absent,
            CredentialStatus::Unobserved => Self::Unobserved,
            CredentialStatus::Withheld(reason) => Self::Withheld(Suppression::Credential(reason)),
        }
    }
}

impl AvailabilityAtRead {
    fn under(self, applies: Match) -> Self {
        match (applies, self) {
            (Match::No, _) => Self::Skipped,
            (Match::Maybe, Self::Available) => Self::Possible,
            _ => self,
        }
    }
}

/// A typed edge in the supplied scenarios. Inspect the expression for
/// transformations and the source operation for timing and source locations.
#[derive(Debug)]
pub struct FlowEdge {
    pub source: ValueAt,
    pub destination: ValueAt,
    pub delivery: AvailabilityAtRead,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FlowError {
    MissingCaller(JobRunId),
    UnboundCaller(JobRunId),
    InvalidSupplier(ReferenceId, JobRunId),
    DuplicateRun(JobRunId),
}

/// A borrowed view over concrete runs. A reusable call identifies the exact
/// attempt of its invoking job. Matrix suppliers stay separate until the
/// caller records which completion won.
#[derive(Debug)]
pub struct DataFlow<'a> {
    facts: &'a Facts,
    declarations: Declarations<'a>,
    runs: BTreeMap<JobRunId, JobInstance<'a>>,
    operations: BTreeMap<OperationId, AtStep<'a>>,
    edges: Vec<FlowEdge>,
    incoming: BTreeMap<ValueAt, Vec<usize>>,
    outgoing: BTreeMap<ValueAt, Vec<usize>>,
}

impl<'a> DataFlow<'a> {
    pub fn new(
        facts: &'a Facts,
        runs: impl IntoIterator<Item = JobInstance<'a>>,
    ) -> Result<Self, FlowError> {
        Self::with_declarations(facts, runs, Declarations::default())
    }
    /// Retain conditional links supplied by an analyzer and index resolved overlays.
    pub fn with_declarations(
        facts: &'a Facts,
        runs: impl IntoIterator<Item = JobInstance<'a>>,
        declarations: Declarations<'a>,
    ) -> Result<Self, FlowError> {
        let mut graph = Self {
            facts,
            declarations,
            runs: BTreeMap::new(),
            operations: BTreeMap::new(),
            edges: vec![],
            incoming: BTreeMap::new(),
            outgoing: BTreeMap::new(),
        };
        for run in runs {
            if graph.runs.insert(run.run_id(), run).is_some() {
                return Err(FlowError::DuplicateRun(run.run_id()));
            }
            graph.declarations.add_workflow(run.workflow());
            if let Some(target) = run.workflow_resolution().and_then(Resolution::target) {
                graph.declarations.add_workflow(target)
            }
            if let Some(execution) = run.execution(facts) {
                for op in execution.timeline().operations() {
                    graph.declarations.add_operation(&op);
                    graph.operations.insert(op.id(), op);
                }
            }
        }
        let mut edges = vec![];
        for run in graph.runs.values().copied() {
            if let Some(caller) = run.scenario().caller {
                let parent = caller
                    .instance()
                    .ok_or(FlowError::UnboundCaller(run.run_id()))?;
                if !graph.runs.contains_key(&parent.run_id()) {
                    return Err(FlowError::MissingCaller(parent.run_id()));
                }
            }
            graph.job_edges(run, &mut edges)?;
        }
        for step in graph.operations.values() {
            graph.step_edges(step, &mut edges)?;
        }
        for (destination, derivations) in facts.provenance.derivations() {
            if graph.delivery(destination).is_none() {
                continue;
            }
            for edge in derivations {
                let Some(delivery) = graph.delivery(&edge.source) else {
                    continue;
                };
                let applies = edge
                    .when
                    .as_ref()
                    .map_or(Match::Yes, |p| graph.matches(destination, p));
                edges.push(FlowEdge {
                    source: edge.source.clone(),
                    destination: destination.clone(),
                    delivery: delivery.under(applies),
                });
            }
        }
        for (i, edge) in edges.iter().enumerate() {
            graph
                .incoming
                .entry(edge.destination.clone())
                .or_default()
                .push(i);
            graph
                .outgoing
                .entry(edge.source.clone())
                .or_default()
                .push(i);
        }
        graph.edges = edges;
        Ok(graph)
    }
    fn secret(&self, id: Id<ScopedSecret>) -> Option<(JobInstance<'a>, &'a ScopedSecret)> {
        self.runs.values().find_map(|run| {
            run.attempt()
                .credentials
                .by_id(id)
                .map(|secret| (*run, secret))
        })
    }

    fn scenario(&self, id: ScenarioId) -> Option<&'a Scenario<'a>> {
        self.runs
            .values()
            .map(|run| run.scenario())
            .find(|s| s.id() == id)
    }

    /// Missing endpoints belong to runs outside this graph.
    fn delivery(&self, value: &ValueAt) -> Option<AvailabilityAtRead> {
        match value {
            ValueAt::Expression(op, _)
            | ValueAt::OperationBinding(op, _)
            | ValueAt::ActionBinding(op, _)
            | ValueAt::ActionInput(op, _)
            | ValueAt::Effect(op, _)
            | ValueAt::Output(op, _)
            | ValueAt::Command(CommandRunId { operation: op, .. }) => {
                self.operation(op)?;
            }
            ValueAt::JobExpression(id, _) | ValueAt::Binding(id, _) | ValueAt::Input(id, _) => {
                self.run(*id)?;
            }
            ValueAt::SecretDeclaration(id, secret) => {
                let run = self.run(*id)?;
                return (self.declarations.secret_owner(*secret) == Some(run.workflow().key()))
                    .then_some(AvailabilityAtRead::Unobserved);
            }
            ValueAt::Token(id, credential) => {
                return Some(
                    self.run(*id)?
                        .attempt()
                        .credentials
                        .status(*credential)
                        .into(),
                );
            }
            ValueAt::EventField(id, _) => {
                self.scenario(*id)?;
            }
            ValueAt::Secret(id) => return Some(self.secret(*id)?.1.availability.into()),
        }
        Some(AvailabilityAtRead::Available)
    }
    /// Actual invocations, including actions resolved only in a checkout.
    pub fn action_callers(&self, action: ActionId) -> impl Iterator<Item = &AtStep<'a>> {
        self.operations.values().filter(move |step| {
            step.site().stage == Stage::Main
                && step.site().action().is_some_and(|a| a.key() == action)
        })
    }
    pub fn workflow_callers(
        &self,
        workflow: WorkflowId,
    ) -> impl Iterator<Item = JobInstance<'a>> + '_ {
        self.runs.values().copied().filter(move |run| {
            run.invocation()
                .ok()
                .and_then(Caller::target)
                .is_some_and(|w| w.key() == workflow)
        })
    }
    fn matches(&self, value: &ValueAt, p: &Predicate) -> Match {
        match value {
            ValueAt::Expression(op, expr) => self.operation(op).map_or(Match::Maybe, |step| {
                let in_target = self.declarations.targets_action(step, *expr);
                step.execution()
                    .instance()
                    .matches_expression(Some(step), in_target, p)
            }),
            ValueAt::JobExpression(id, expr) => self.run(*id).map_or(Match::Maybe, |run| {
                let in_target = run
                    .workflow_resolution()
                    .and_then(Resolution::target)
                    .is_some_and(|w| {
                        self.declarations
                            .expression_owners(*expr)
                            .contains(&DeclarationOwner::Workflow(w.key()))
                    });
                run.matches_expression(None, in_target, p)
            }),
            ValueAt::OperationBinding(op, _)
            | ValueAt::ActionBinding(op, _)
            | ValueAt::ActionInput(op, _)
            | ValueAt::Effect(op, _)
            | ValueAt::Output(op, _)
            | ValueAt::Command(CommandRunId { operation: op, .. }) => {
                self.operation(op).map_or(Match::Maybe, |s| {
                    s.execution().scenario().matches_at(p, s.site())
                })
            }
            ValueAt::Binding(id, _)
            | ValueAt::SecretDeclaration(id, _)
            | ValueAt::Input(id, _)
            | ValueAt::Token(id, _) => self.run(*id).map_or(Match::Maybe, |run| {
                run.scenario().matches_job(p, run.job().key())
            }),
            ValueAt::EventField(id, _) => self.scenario(*id).map_or(Match::Maybe, |s| s.matches(p)),
            ValueAt::Secret(id) => self.secret(*id).map_or(Match::Maybe, |(run, _)| {
                run.scenario().matches_job(p, run.job().key())
            }),
        }
    }
    pub fn declarations(&self) -> &Declarations<'a> {
        &self.declarations
    }
    pub fn run(&self, id: JobRunId) -> Option<JobInstance<'a>> {
        self.runs.get(&id).copied()
    }
    pub fn operation(&self, id: &OperationId) -> Option<&AtStep<'a>> {
        self.operations.get(id)
    }
    pub fn provenance(&self) -> &'a Provenance {
        &self.facts.provenance
    }
    pub fn effect(&self, value: &ValueAt) -> Option<&'a Change> {
        let ValueAt::Effect(site, key) = value else {
            return None;
        };
        self.facts
            .stage_effects(self.operation(site)?.step(), site.stage)?
            .iter()
            .find(|c| c.operation.key() == *key)
    }
    pub fn sources<'s>(&'s self, value: &'s ValueAt) -> impl Iterator<Item = &'s FlowEdge> {
        self.incoming
            .get(value)
            .into_iter()
            .flatten()
            .map(|&i| &self.edges[i])
    }
    pub fn consumers<'s>(&'s self, value: &'s ValueAt) -> impl Iterator<Item = &'s FlowEdge> {
        self.outgoing
            .get(value)
            .into_iter()
            .flatten()
            .map(|&i| &self.edges[i])
    }
    /// Follows authored dependencies, including all alternatives, once per edge.
    /// The delivery status explains whether a value could cross that edge.
    pub fn trace(&self, value: &ValueAt) -> Vec<&FlowEdge> {
        self.walk(value, false)
    }
    pub fn downstream(&self, value: &ValueAt) -> Vec<&FlowEdge> {
        self.walk(value, true)
    }
    fn walk(&self, value: &ValueAt, forward: bool) -> Vec<&FlowEdge> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![value];
        let mut result = vec![];
        while let Some(node) = stack.pop() {
            if !seen.insert(node) {
                continue;
            }
            let index = if forward {
                &self.outgoing
            } else {
                &self.incoming
            };
            for &i in index.get(node).into_iter().flatten() {
                let edge = &self.edges[i];
                stack.push(if forward {
                    &edge.destination
                } else {
                    &edge.source
                });
                result.push(edge);
            }
        }
        result
    }

    fn job_edges(&self, run: JobInstance<'a>, edges: &mut Vec<FlowEdge>) -> Result<(), FlowError> {
        let id = run.run_id();
        let owner = DeclarationOwner::Job(run.job().key());
        for expr in self
            .declarations
            .index
            .by_owner
            .get(&owner)
            .into_iter()
            .flatten()
        {
            self.read(run, None, expr, false, edges)?;
        }
        let bindings = self
            .declarations
            .index
            .bindings_by_owner
            .get(&owner)
            .into_iter()
            .flatten()
            .copied();
        let workflow_env = match &run.workflow().env {
            Some(Setting::Literal(map)) => Some(map),
            Some(Setting::Expression(root)) => {
                for expr in root.walk() {
                    self.read(run, None, expr, false, edges)?;
                }
                None
            }
            None => None,
        };
        let mut visited = BTreeSet::new();
        for entry in workflow_env.into_iter().flat_map(entries) {
            for root in entry_roots(entry) {
                for expr in root.walk() {
                    if visited.insert(expr.key()) {
                        self.read(run, None, expr, false, edges)?;
                    }
                }
            }
        }
        for binding in bindings.chain(workflow_env.into_iter().flat_map(entries)) {
            bind_entry(
                binding,
                ValueAt::Binding(id, binding.key()),
                |e| ValueAt::JobExpression(id, e),
                edges,
            );
        }
        if let JobKind::Call { workflow, .. } = &run.job().kind
            && let Some(contract) = run
                .workflow_resolution()
                .and_then(Resolution::target)
                .and_then(Workflow::contract)
        {
            for input in &contract.inputs {
                for argument in candidates(&workflow.inputs, &input.id.value) {
                    let key = ValueAt::Binding(id, argument.key());
                    edges.push(FlowEdge {
                        source: key,
                        destination: ValueAt::Input(id, input.key()),
                        delivery: binding_delivery(argument),
                    });
                }
            }
            for output in &contract.outputs {
                if let Some(value) = output.binding.value.value() {
                    bind(
                        value,
                        ValueAt::Binding(id, output.binding.key()),
                        |e| ValueAt::JobExpression(id, e),
                        edges,
                    );
                    for root in roots(value) {
                        for expr in root.walk() {
                            self.read(run, None, expr, true, edges)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn step_edges(&self, step: &AtStep<'a>, edges: &mut Vec<FlowEdge>) -> Result<(), FlowError> {
        let run = step.execution().instance();
        if step.site().stage == Stage::Main {
            for expr in self
                .declarations
                .index
                .by_owner
                .get(&DeclarationOwner::Step(step.step().key()))
                .into_iter()
                .flatten()
            {
                self.read(run, Some(step), expr, false, edges)?;
            }
            if let Some(Setting::Literal(map)) = step.step().options().and_then(|o| o.env.as_ref())
            {
                for entry in entries(map) {
                    bind_entry(
                        entry,
                        ValueAt::OperationBinding(step.id(), entry.key()),
                        |e| ValueAt::Expression(step.id(), e),
                        edges,
                    );
                }
            }
            if let StepKind::Uses { action, .. } = &step.step().kind {
                for argument in action.inputs.literal().into_iter().flat_map(entries) {
                    bind_entry(
                        argument,
                        ValueAt::ActionBinding(step.id(), argument.key()),
                        |e| ValueAt::Expression(step.id(), e),
                        edges,
                    );
                }
                if let Some(target) = step.site().action() {
                    for input in &target.inputs {
                        match &action.inputs {
                            Setting::Expression(expr) => edges.push(FlowEdge {
                                source: ValueAt::Expression(step.id(), expr.key()),
                                destination: ValueAt::ActionInput(step.id(), input.key()),
                                delivery: AvailabilityAtRead::Possible.under(step.applies()),
                            }),
                            Setting::Literal(map) => {
                                for arg in candidates(map, &input.id.value) {
                                    edges.push(FlowEdge {
                                        source: ValueAt::ActionBinding(step.id(), arg.key()),
                                        destination: ValueAt::ActionInput(step.id(), input.key()),
                                        delivery: binding_delivery(arg).under(step.applies()),
                                    });
                                }
                            }
                        }
                    }
                    if let ActionKind::Composite { outputs, .. } = &target.runs {
                        for output in outputs {
                            if let Some(value) = output.binding.value.value() {
                                bind(
                                    value,
                                    ValueAt::ActionBinding(step.id(), output.binding.key()),
                                    |e| ValueAt::Expression(step.id(), e),
                                    edges,
                                );
                                for root in roots(value) {
                                    for expr in root.walk() {
                                        self.read(run, Some(step), expr, true, edges)?;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        } else if let Some(condition) = step.site().hook().and_then(|h| h.condition.as_ref()) {
            for expr in condition.walk() {
                self.read(run, Some(step), expr, true, edges)?;
            }
        }
        if let Some(script) = step.script_facts() {
            let applicability: BTreeMap<_, _> =
                step.commands().map(|c| (c.id.command, c.applies)).collect();
            for transfer in &script.flow {
                if matches!(transfer.transfer, Transfer::Substitution | Transfer::Pipe) {
                    let command = |command| {
                        ValueAt::Command(CommandRunId {
                            operation: step.id(),
                            command,
                        })
                    };
                    edges.push(FlowEdge {
                        source: command(transfer.from),
                        destination: command(transfer.to),
                        delivery: AvailabilityAtRead::Available.under(
                            applicability
                                .get(&transfer.from)
                                .copied()
                                .unwrap_or(Match::Maybe)
                                .and(
                                    applicability
                                        .get(&transfer.to)
                                        .copied()
                                        .unwrap_or(Match::Maybe),
                                ),
                        ),
                    });
                }
            }
        }
        for command in step.commands() {
            for read in &command.declaration.reads {
                if let Accessed::Expression(expr) = read {
                    edges.push(FlowEdge {
                        source: ValueAt::Expression(step.id(), expr.key()),
                        destination: ValueAt::Command(command.id.clone()),
                        delivery: AvailabilityAtRead::Available.under(command.applies),
                    });
                }
            }
        }
        for effect in step.effects() {
            if let Some(command) = effect.command_id() {
                edges.push(FlowEdge {
                    source: ValueAt::Command(command),
                    destination: effect.value_id(),
                    delivery: AvailabilityAtRead::Available.under(effect.applies),
                });
            }
        }
        Ok(())
    }
    fn read(
        &self,
        run: JobInstance<'a>,
        step: Option<&AtStep<'a>>,
        expr: &Expression,
        export_site: bool,
        edges: &mut Vec<FlowEdge>,
    ) -> Result<(), FlowError> {
        let key = |id| {
            step.map_or_else(
                || ValueAt::JobExpression(run.run_id(), id),
                |s| ValueAt::Expression(s.id(), id),
            )
        };
        tree_edge(expr, key, edges);
        let destination = key(expr.key());
        let mut path = step.map(|s| s.id().callers).unwrap_or_default();
        if export_site && let Some(s) = step {
            path.push(s.step().key())
        }
        let reader = if export_site { None } else { step };
        let mut links = self.declarations.targets(expr.key()).peekable();
        if links.peek().is_some() {
            let reference = expr.reads().next().map(Located::key);
            let selected = reference.and_then(|id| {
                run.attempt()
                    .suppliers
                    .get(&id)
                    .map(|supplier| (id, *supplier))
            });
            let mut matched_supplier = false;
            for link in links {
                let applies = link
                    .when
                    .as_ref()
                    .map_or(Match::Yes, |p| run.matches_expression(step, export_site, p));
                if applies == Match::No {
                    continue;
                }
                let start = edges.len();
                match &link.target {
                    ReadTarget::StepOutput(r) => {
                        self.step_output(run, &path, r, reader, destination.clone(), edges)
                    }
                    ReadTarget::JobOutput(r) | ReadTarget::WorkflowJobOutput(r) => {
                        if selected.is_some_and(|(_, id)| id.instance.job != r.job) {
                            continue;
                        }
                        self.job_output(
                            run,
                            r,
                            matches!(link.target, ReadTarget::WorkflowJobOutput(_)),
                            reference,
                            destination.clone(),
                            edges,
                        )?;
                        matched_supplier = true;
                    }
                    ReadTarget::Input(id) => {
                        if let Some(source) = self.input_source(run, step, export_site, *id) {
                            edges.push(FlowEdge {
                                source,
                                destination: destination.clone(),
                                delivery: AvailabilityAtRead::Available,
                            });
                        }
                    }
                    ReadTarget::Secret(id) => {
                        if self.declarations.secret_owner(*id) == Some(run.workflow().key())
                            && let Some(secret) = self.declarations.secret(*id)
                        {
                            secret_edge(
                                run,
                                &secret.id.value,
                                Some(*id),
                                destination.clone(),
                                edges,
                            )
                        }
                    }
                    ReadTarget::Configuration(id)
                    | ReadTarget::Environment(id)
                    | ReadTarget::Matrix(id) => {
                        if let Some(source) = self.declarations.binding_source(run, step, *id) {
                            edges.push(FlowEdge {
                                source,
                                destination: destination.clone(),
                                delivery: AvailabilityAtRead::Available,
                            });
                        }
                    }
                }
                for edge in &mut edges[start..] {
                    edge.delivery = edge.delivery.under(applies);
                }
            }
            if !matched_supplier && let Some((id, supplier)) = selected {
                return Err(FlowError::InvalidSupplier(id, supplier));
            }
            return Ok(());
        }
        let Expr::Read(read) = expr.node() else {
            return Ok(());
        };
        match &read.value {
            Read::StepOutput(r) => self.step_output(run, &path, r, reader, destination, edges),
            Read::Input(name) => {
                for (id, (decl, _)) in &self.declarations.index.inputs {
                    let key = match decl {
                        InputDeclaration::Action(d) => &d.id.value,
                        InputDeclaration::Dispatch(d) => &d.id.value,
                        InputDeclaration::Workflow(d) => &d.id.value,
                    };
                    if key.eq_ignore_ascii_case(name)
                        && let Some(source) = self.input_source(run, step, export_site, *id)
                    {
                        edges.push(FlowEdge {
                            source,
                            destination: destination.clone(),
                            delivery: AvailabilityAtRead::Available,
                        });
                    }
                }
            }
            Read::Secret(name) => {
                let declaration = run
                    .workflow()
                    .contract()
                    .and_then(|contract| {
                        contract
                            .secrets
                            .iter()
                            .find(|s| s.id.value.eq_ignore_ascii_case(name))
                    })
                    .map(Secret::key);
                secret_edge(run, name, declaration, destination, edges)
            }
            Read::JobOutput(reference) | Read::WorkflowJobOutput(reference) => {
                let export = matches!(read.value, Read::WorkflowJobOutput(_));
                self.job_output(run, reference, export, Some(read.key()), destination, edges)?;
            }
            Read::Context(_)
            | Read::Env(_)
            | Read::Variable(_)
            | Read::Matrix(_)
            | Read::WorkflowJobResult(_)
            | Read::StepOutcome(_)
            | Read::StepConclusion(_)
            | Read::JobResult(_)
            | Read::Unresolved { .. } => {}
        }
        Ok(())
    }

    fn input_source(
        &self,
        run: JobInstance<'a>,
        step: Option<&AtStep<'a>>,
        in_target: bool,
        id: InputId,
    ) -> Option<ValueAt> {
        let owner = self.declarations.input_owner(id)?;
        if let Some(step) = step
            && (in_target || !step.site().callers.is_empty())
        {
            let mut op = step.id();
            op.stage = Stage::Main;
            if !in_target {
                op.step = op.callers.pop()?;
            }
            let action = self.operation(&op)?.site().action()?;
            return (owner == DeclarationOwner::Action(action.key()))
                .then_some(ValueAt::ActionInput(op, id));
        }
        let (workflow, caller) = if in_target {
            (run.workflow_resolution()?.target()?, Some(run.run_id()))
        } else {
            (run.workflow(), caller_id(run))
        };
        if owner != DeclarationOwner::Workflow(workflow.key()) {
            return None;
        }
        match self.declarations.input(id)? {
            InputDeclaration::Dispatch(_) if caller.is_none() => {
                Some(ValueAt::Input(run.run_id(), id))
            }
            InputDeclaration::Workflow(_) => Some(ValueAt::Input(caller?, id)),
            InputDeclaration::Action(_) | InputDeclaration::Dispatch(_) => None,
        }
    }

    fn job_output(
        &self,
        run: JobInstance<'a>,
        reference: &JobOutputRef,
        export: bool,
        read: Option<ReferenceId>,
        destination: ValueAt,
        edges: &mut Vec<FlowEdge>,
    ) -> Result<(), FlowError> {
        let scope = if export {
            Some(run.run_id())
        } else {
            caller_id(run)
        };
        let workflow = if export {
            run.workflow_resolution().and_then(Resolution::target)
        } else {
            Some(run.workflow())
        };
        let declared = export
            || run
                .workflow()
                .dependencies(run.job().key())
                .any(|j| j.key() == reference.job);
        let suppliers: Vec<_> = self
            .runs
            .values()
            .copied()
            .filter(|s| {
                declared
                    && s.job().key() == reference.job
                    && Some(s.workflow().key()) == workflow.map(Workflow::key)
                    && caller_id(*s) == scope
                    && (scope.is_some() || s.scenario().root_run == run.scenario().root_run)
            })
            .collect();
        let selected = read.and_then(|id| run.attempt().suppliers.get(&id));
        if let (Some(read), Some(&id)) = (read, selected)
            && !suppliers.iter().any(|s| {
                s.run_id() == id
                    && s.output_candidates(&reference.name).iter().any(|binding| {
                        matches!(
                            delivery(*s, binding),
                            AvailabilityAtRead::Available | AvailabilityAtRead::Possible
                        )
                    })
            })
        {
            return Err(FlowError::InvalidSupplier(read, id));
        }
        let many = suppliers.len() > 1;
        for producer in suppliers {
            if selected.is_some_and(|id| *id != producer.run_id()) {
                continue;
            }
            for binding in producer.output_candidates(&reference.name) {
                let mut delivery = delivery(producer, binding);
                if many && selected.is_none() {
                    delivery = delivery.under(Match::Maybe)
                }
                edges.push(FlowEdge {
                    source: ValueAt::Binding(producer.run_id(), binding.key()),
                    destination: destination.clone(),
                    delivery,
                });
            }
        }
        Ok(())
    }

    fn step_output(
        &self,
        run: JobInstance<'a>,
        path: &[StepId],
        reference: &StepOutputRef,
        reader: Option<&AtStep<'a>>,
        destination: ValueAt,
        edges: &mut Vec<FlowEdge>,
    ) {
        let producer = OperationId {
            job: run.run_id(),
            callers: path.to_vec(),
            step: reference.step,
            stage: Stage::Main,
        };
        let Some(op) = self.operation(&producer) else {
            return;
        };
        let status = if op.applies() == Match::No {
            AvailabilityAtRead::Skipped
        } else if let Some(reader) = reader {
            reader
                .published_before(&producer)
                .map_or(AvailabilityAtRead::Pending, |m| {
                    AvailabilityAtRead::Available.under(m)
                })
        } else {
            AvailabilityAtRead::Available.under(op.applies())
        };
        let selected = op.select_output(&reference.name);
        if let Some(OutputDeclaration::Composite(binding)) = selected.declaration {
            edges.push(FlowEdge {
                source: ValueAt::ActionBinding(producer, binding.key()),
                destination,
                delivery: status,
            });
            return;
        }
        let writes = selected.writes;
        let blocked = matches!(
            status,
            AvailabilityAtRead::Pending | AvailabilityAtRead::Skipped
        );
        for effect in &writes {
            let delivery = if blocked {
                status
            } else if effect.applies == Match::No {
                AvailabilityAtRead::Absent
            } else {
                status.under(effect.applies)
            };
            edges.push(FlowEdge {
                source: effect.value_id(),
                destination: destination.clone(),
                delivery,
            });
        }
        if writes.is_empty() {
            let delivery = if blocked {
                status
            } else if selected.unobserved {
                AvailabilityAtRead::Unobserved
            } else {
                AvailabilityAtRead::Absent
            };
            edges.push(FlowEdge {
                source: ValueAt::Output(producer, reference.name.clone()),
                destination,
                delivery,
            });
        }
    }
}

fn secret_edge(
    run: JobInstance<'_>,
    name: &str,
    declaration: Option<SecretId>,
    destination: ValueAt,
    edges: &mut Vec<FlowEdge>,
) {
    let credentials = &run.attempt().credentials;
    let (source, delivery) = if let Some(secret) = credentials
        .secret(name)
        .or_else(|| credentials.sources(name).next())
    {
        (
            ValueAt::Secret(secret.key()),
            AvailabilityAtRead::from(secret.availability),
        )
    } else if let Some(id) = declaration {
        (
            ValueAt::SecretDeclaration(run.run_id(), id),
            AvailabilityAtRead::Unobserved,
        )
    } else {
        return;
    };
    edges.push(FlowEdge {
        source,
        destination,
        delivery,
    });
}

fn entry_roots(entry: &Located<Entry>) -> Vec<&Expression> {
    match &entry.value {
        Entry::Insert(expr) => vec![expr],
        Entry::Computed { key, value } => std::iter::once(key).chain(roots(value)).collect(),
        Entry::Set { value, .. } => roots(value),
        Entry::InsertMapping(_) => vec![],
    }
}

fn bind_entry(
    entry: &Located<Entry>,
    destination: ValueAt,
    key: impl Fn(ExpressionId) -> ValueAt,
    edges: &mut Vec<FlowEdge>,
) {
    for root in entry_roots(entry) {
        edges.push(FlowEdge {
            source: key(root.key()),
            destination: destination.clone(),
            delivery: AvailabilityAtRead::Available,
        });
    }
}

fn caller_id(run: JobInstance<'_>) -> Option<JobRunId> {
    run.scenario().caller?.instance().map(JobInstance::run_id)
}
fn binding_delivery(entry: &Located<Entry>) -> AvailabilityAtRead {
    if matches!(entry.value, Entry::Set { .. }) {
        AvailabilityAtRead::Available
    } else {
        AvailabilityAtRead::Possible
    }
}
fn delivery(run: JobInstance<'_>, binding: &Located<Entry>) -> AvailabilityAtRead {
    if !run.can_start() {
        return AvailabilityAtRead::Skipped;
    }
    match run.attempt().exports.get(&binding.key()) {
        Some(Export::Published) => AvailabilityAtRead::Available,
        Some(&Export::Withheld(reason)) => AvailabilityAtRead::Withheld(reason),
        None if matches!(binding.value.value(), Some(Value::String(s)) if s.is_empty())
            && matches!(run.job().kind, JobKind::Steps(_)) =>
        {
            AvailabilityAtRead::Withheld(Suppression::Empty)
        }
        None => AvailabilityAtRead::Possible,
    }
}

/// Keep transformations between a leaf read and the binding that consumes
/// the result. No evaluation or short-circuiting is assumed here.
fn bind(
    value: &Value,
    destination: ValueAt,
    key: impl Fn(ExpressionId) -> ValueAt,
    edges: &mut Vec<FlowEdge>,
) {
    for root in roots(value) {
        edges.push(FlowEdge {
            source: key(root.key()),
            destination: destination.clone(),
            delivery: AvailabilityAtRead::Available,
        });
    }
}
fn tree_edge(expr: &Expression, key: impl Fn(ExpressionId) -> ValueAt, edges: &mut Vec<FlowEdge>) {
    let mut add = |child: &Expression, delivery| {
        edges.push(FlowEdge {
            source: key(child.key()),
            destination: key(expr.key()),
            delivery,
        })
    };
    match expr.node() {
        Expr::Not(base) | Expr::Property { base, .. } | Expr::Filter(base) => {
            add(base, AvailabilityAtRead::Available)
        }
        Expr::Binary {
            left,
            operator,
            right,
        } => {
            add(left, AvailabilityAtRead::Available);
            add(
                right,
                if matches!(operator, Binary::And | Binary::Or) {
                    AvailabilityAtRead::Possible
                } else {
                    AvailabilityAtRead::Available
                },
            );
        }
        Expr::Index { base, index } => {
            add(base, AvailabilityAtRead::Available);
            add(index, AvailabilityAtRead::Available);
        }
        Expr::Call {
            function,
            arguments,
        } => {
            for arg in arguments {
                add(
                    arg,
                    if *function == Function::Case {
                        AvailabilityAtRead::Possible
                    } else {
                        AvailabilityAtRead::Available
                    },
                )
            }
        }
        Expr::UnresolvedCall { arguments, .. } => {
            for argument in arguments {
                add(argument, AvailabilityAtRead::Possible);
            }
        }
        Expr::Literal(_) | Expr::Read(_) | Expr::Invalid(_) => {}
    }
}

fn roots(value: &Value) -> Vec<&Expression> {
    let mut stack = vec![value];
    let mut roots = vec![];
    while let Some(value) = stack.pop() {
        match value {
            Value::Expression(e) => roots.push(e),
            Value::Template(parts) => roots.extend(parts.iter().filter_map(|p| {
                if let Part::Expression(e) = p {
                    Some(e)
                } else {
                    None
                }
            })),
            Value::Array(values) => stack.extend(values),
            Value::Object(map) => stack.extend(map.values()),
            Value::Null
            | Value::Runtime
            | Value::Boolean(_)
            | Value::Number(_)
            | Value::String(_) => {}
        }
    }
    roots
}
