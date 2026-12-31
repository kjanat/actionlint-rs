//! Supplied provenance edges. A source may be both sensitive and untrusted.
//! No secret value is needed to follow a flow across operations.
use crate::*;
use std::collections::BTreeMap;
use std::collections::BTreeSet;

/// A source occurrence, or one particular execution of that occurrence.
/// An effect key alone would conflate repeated executions of a shared step.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ValueAt {
    EventField(ScenarioId, Vec<String>),
    Secret(Id<ScopedSecret>),
    /// A contract read with no observation of the corresponding scoped secret.
    SecretDeclaration(JobRunId, SecretId),
    Token(JobRunId, Credential),
    Binding(JobRunId, BindingId),
    /// Environment binding at one execution of a step or manifest.
    OperationBinding(OperationId, BindingId),
    ActionBinding(OperationId, BindingId),
    ActionInput(OperationId, InputId),
    Input(JobRunId, InputId),
    Expression(OperationId, ExpressionId),
    JobExpression(JobRunId, ExpressionId),
    Command(CommandRunId),
    Output(OperationId, String),
    Effect(OperationId, Id<Located<Effect>>),
}
impl Applied<'_> {
    pub fn value_id(&self) -> ValueAt {
        ValueAt::Effect(self.producer.id(), self.change.operation.key())
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sensitivity {
    Public,
    Sensitive,
    Undetermined,
}

#[derive(Debug)]
pub struct Evidence {
    pub trust: Trust,
    pub sensitivity: Sensitivity,
    pub source: Option<Span>,
}
/// The condition describes an edge at the destination. An uncertain path
/// retains its individual edges instead of collapsing their causes.
#[derive(Debug)]
pub struct Derivation {
    pub source: ValueAt,
    pub when: Option<Predicate>,
}
#[derive(Default, Debug)]
pub struct Provenance {
    labels: BTreeMap<ValueAt, Evidence>,
    inputs: BTreeMap<ValueAt, Vec<Derivation>>,
}
impl Provenance {
    pub(crate) fn derivations(&self) -> impl Iterator<Item = (&ValueAt, &Vec<Derivation>)> {
        self.inputs.iter()
    }
    pub fn identify(&mut self, value: ValueAt, evidence: Evidence) {
        self.labels.insert(value, evidence);
    }
    pub fn evidence(&self, value: &ValueAt) -> Option<&Evidence> {
        self.labels.get(value)
    }
    pub fn connect(&mut self, source: ValueAt, destination: ValueAt, when: Option<Predicate>) {
        self.inputs
            .entry(destination)
            .or_default()
            .push(Derivation { source, when });
    }
    pub fn inputs(&self, value: &ValueAt) -> &[Derivation] {
        self.inputs.get(value).map_or(&[], Vec::as_slice)
    }
    pub fn consumers<'a>(
        &'a self,
        value: &'a ValueAt,
    ) -> impl Iterator<Item = (&'a ValueAt, &'a Derivation)> {
        self.inputs.iter().flat_map(move |(dest, edges)| {
            edges
                .iter()
                .filter_map(move |e| (&e.source == value).then_some((dest, e)))
        })
    }
    /// Walk each upstream edge once, even for cyclic or partially known flows.
    /// The caller can inspect the conditions on every edge.
    pub fn trace<'a>(
        &'a self,
        value: &'a ValueAt,
    ) -> impl Iterator<Item = (&'a ValueAt, &'a Derivation)> {
        let mut stack = vec![value];
        let mut seen = BTreeSet::new();
        let mut edges = Vec::new();
        while let Some(dest) = stack.pop() {
            if seen.insert(dest) {
                for edge in self.inputs(dest) {
                    edges.push((dest, edge));
                    stack.push(&edge.source);
                }
            }
        }
        edges.into_iter()
    }
}
impl<'a> AtStep<'a> {
    pub fn provenance(&self) -> &'a Provenance {
        &self.execution().facts().provenance
    }
    pub fn targets<'d>(
        &'d self,
        declarations: &'d Declarations<'_>,
        id: ExpressionId,
    ) -> impl Iterator<Item = (&'d ReadBinding, Match)> {
        declarations
            .targets(id)
            .filter_map(|edge| self.applicable(declarations, edge))
    }
    pub fn consumers<'d>(
        &'d self,
        declarations: &'d Declarations<'_>,
        target: ReadTarget,
    ) -> impl Iterator<Item = (&'d ReadBinding, Match)> {
        declarations
            .consumers(target)
            .filter_map(|edge| self.applicable(declarations, edge))
    }
    fn applicable<'d>(
        &self,
        declarations: &Declarations<'_>,
        edge: &'d ReadBinding,
    ) -> Option<(&'d ReadBinding, Match)> {
        let in_target = declarations.targets_action(self, edge.expression);
        let owner = DeclarationOwner::Step(self.step().key());
        if !in_target
            && !declarations
                .expression_owners(edge.expression)
                .contains(&owner)
        {
            return None;
        }
        if let ReadTarget::Environment(id) | ReadTarget::Matrix(id) = &edge.target {
            declarations.binding_source(self.execution().instance(), Some(self), *id)?;
        }
        let applies = edge.when.as_ref().map_or(Match::Yes, |p| {
            self.execution()
                .instance()
                .matches_expression(Some(self), in_target, p)
        });
        (applies != Match::No).then_some((edge, applies))
    }
}
