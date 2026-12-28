use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ops::Range;
use std::rc::Rc;

use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_expressions::constant_evaluation::ConstantValue;
use actionlint_expressions::constant_evaluation::evaluate_constant;
use actionlint_expressions::constants::ConditionTruth;
use actionlint_expressions::constants::constant_truth_of_a_whole_condition;
use actionlint_expressions::expression_problems::ExpressionProblemKind;
use actionlint_expressions::expression_sites::ExpressionSite;
use actionlint_expressions::runner_values::RunnerExpressionValue;
use actionlint_expressions::runner_values::ordinal_ignore_case_key;
use actionlint_expressions::syntax::Expression;
use actionlint_expressions::syntax::ExpressionKind;
use actionlint_expressions::type_inference::ExpressionAnalysis;
use actionlint_expressions::value_types::OtherProperties;
use actionlint_expressions::value_types::ValueType;
use actionlint_workflow::model::ActionExecution;
use actionlint_workflow::model::ActionManifest;
use actionlint_workflow::model::CalledWorkflowSecrets;
use actionlint_workflow::model::ComputedKey;
use actionlint_workflow::model::Condition;
use actionlint_workflow::model::EmbeddedExpression;
use actionlint_workflow::model::EnvironmentVariables;
use actionlint_workflow::model::Job;
use actionlint_workflow::model::JobKind;
use actionlint_workflow::model::MatrixCombination;
use actionlint_workflow::model::ParsedFilterPattern;
use actionlint_workflow::model::Spanned;
use actionlint_workflow::model::Step;
use actionlint_workflow::model::StepExecution;
use actionlint_workflow::model::StepSequenceOwner;
use actionlint_workflow::model::Templated;
use actionlint_workflow::model::TemplatedMapping;
use actionlint_workflow::model::TemplatedMappingEntry;
use actionlint_workflow::model::TextWithSourceMap;
use actionlint_workflow::model::TriggerConfiguration;
use actionlint_workflow::model::TriggerEvent;
use actionlint_workflow::model::TriggerEventName;
use actionlint_workflow::model::TriggerFilterKind;
use actionlint_workflow::model::Workflow;
use actionlint_workflow::model::WorkflowDispatchInputs;
use actionlint_workflow::model_queries::RunnerPlatform;
use actionlint_workflow::model_queries::UndeterminedRunnerPlatform;
use actionlint_workflow::model_queries::runner_knowledge_of_job;

use crate::actions::ActionDeclaration;
use crate::call_graph::workflow_call_configuration;
use crate::documents::DocumentId;
use crate::documents::DocumentRole;
use crate::documents::ProjectDocument;
use crate::expressions::CallGraphAndTypedExpressions;
use crate::expressions::ExpressionMeaning;
use crate::expressions::ExpressionOwner;
use crate::project::Project;
use crate::project_graph::ProjectCallGraph;
use crate::scripts::EnvironmentVariableAccess;
use crate::scripts::RunnerFile;
use crate::scripts::RunnerFileLineEnds;
use crate::scripts::RunnerFileRecordsCompleteness;
use crate::scripts::ScriptReaderChoice;
use crate::scripts::ScriptReaderLanguage;
use crate::scripts::ScriptReading;
use crate::scripts::UnlistedEnvironmentReadForm;
use crate::scripts::distinct_script_reader_choices;
use crate::scripts::parse_runner_file_writes;
use crate::scripts::read_script;
use crate::shells::CustomShells;
use crate::step_sites::StepSite;
use crate::symbols::IncompleteAnalyses;
use crate::symbols::IncompleteAnalysis;
use crate::symbols::NameComparison;
use crate::symbols::NameText;
use crate::symbols::Resolution;
use crate::symbols::ResolutionCondition;
use crate::symbols::ResolutionOutcome;
use crate::symbols::ScopeOwner;
use crate::symbols::Symbol;
use crate::symbols::SymbolId;
use crate::symbols::SymbolKind;
use crate::symbols::SymbolReference;
use crate::symbols::SymbolScope;
use crate::symbols::SymbolTable;
use crate::symbols::SymbolText;
use crate::symbols::UnknownReference;

use crate::uses_sites::UsesLocation;
use crate::uses_sites::UsesResolution;
use crate::uses_sites::UsesSiteId;
use crate::workflow_names::DeclaredWorkflowName;

type MatrixCombinations = Templated<Vec<Templated<MatrixCombination>>>;

fn at(document: &ProjectDocument, span: Span) -> Location {
    Location {
        source: document.source().id(),
        span,
    }
}

fn verbatim(document: &ProjectDocument, span: Option<Span>, name: &str) -> NameText {
    match span {
        Some(span) if !name.is_empty() && document.source().slice(span) == Some(name) => {
            NameText::Verbatim(at(document, span))
        }
        Some(_) | None => NameText::WrittenOtherwise,
    }
}

fn text_of_name(document: &ProjectDocument, name: &Spanned<String>) -> SymbolText {
    SymbolText {
        location: at(document, name.span),
        name: verbatim(document, name.text_span, &name.value),
    }
}

fn scope(kind: SymbolKind, owner: ScopeOwner) -> SymbolScope {
    SymbolScope { kind, owner }
}

fn name_key(kind: SymbolKind, name: &str) -> String {
    match kind {
        SymbolKind::WorkflowName | SymbolKind::EnvironmentVariable => name.to_owned(),
        SymbolKind::Job
        | SymbolKind::Step
        | SymbolKind::JobOutput
        | SymbolKind::StepOutput
        | SymbolKind::WorkflowCallInput
        | SymbolKind::WorkflowDispatchInput
        | SymbolKind::WorkflowSecret
        | SymbolKind::WorkflowOutput
        | SymbolKind::ActionInput
        | SymbolKind::ActionOutput
        | SymbolKind::MatrixKey
        | SymbolKind::ServiceContainer => ordinal_ignore_case_key(name),
    }
}

fn script_location(site: &StepSite<'_>) -> Location {
    let script = if let StepExecution::RunScript(run) = &site.step.execution {
        run.script.as_ref().map(templated_span)
    } else {
        None
    };
    at(site.document, script.unwrap_or(site.step.span))
}

fn blocks_environment_renames(form: &UnlistedEnvironmentReadForm) -> bool {
    match form {
        UnlistedEnvironmentReadForm::WholeEnvironment
        | UnlistedEnvironmentReadForm::EnvironmentListingCommand => false,
        UnlistedEnvironmentReadForm::ComputedName
        | UnlistedEnvironmentReadForm::NamesWithPrefix(_)
        | UnlistedEnvironmentReadForm::EvaluatedCode
        | UnlistedEnvironmentReadForm::IndirectExpansion
        | UnlistedEnvironmentReadForm::UnsetOfAComputedName
        | UnlistedEnvironmentReadForm::AssignmentToAComputedName(_)
        | UnlistedEnvironmentReadForm::NestingDeeperThanTheReaderFollows
        | UnlistedEnvironmentReadForm::ScriptFailsToParse { .. }
        | UnlistedEnvironmentReadForm::UnclosedOpeningBracesPastTheReadingLimit => true,
    }
}

fn file_scope(document: &ProjectDocument, kind: SymbolKind) -> SymbolScope {
    scope(
        kind,
        ScopeOwner::File {
            document: document.id(),
        },
    )
}

fn job_scope(document: &ProjectDocument, kind: SymbolKind, job: &Job) -> SymbolScope {
    scope(
        kind,
        ScopeOwner::Job {
            document: document.id(),
            id: job.id.span,
        },
    )
}

fn job_of(owner: StepSequenceOwner<'_>) -> Option<&Job> {
    match owner {
        StepSequenceOwner::Job { job, .. } => Some(job),
        StepSequenceOwner::CompositeAction { .. } => None,
    }
}

fn steps_scope(document: &ProjectDocument, owner: StepSequenceOwner<'_>) -> SymbolScope {
    match job_of(owner) {
        Some(job) => job_scope(document, SymbolKind::Step, job),
        None => file_scope(document, SymbolKind::Step),
    }
}

fn step_scope(
    document: &ProjectDocument,
    kind: SymbolKind,
    owner: StepSequenceOwner<'_>,
    step: &Step,
) -> SymbolScope {
    scope(
        kind,
        ScopeOwner::Step {
            document: document.id(),
            job: job_of(owner).map(|job| job.id.span),
            step: step.span,
        },
    )
}

fn script_environment_scope(
    document: &ProjectDocument,
    owner: StepSequenceOwner<'_>,
    step: &Step,
) -> SymbolScope {
    scope(
        SymbolKind::EnvironmentVariable,
        ScopeOwner::ScriptOfStep {
            document: document.id(),
            job: job_of(owner).map(|job| job.id.span),
            step: step.span,
        },
    )
}

fn unresolved_callee_scope(
    document: &ProjectDocument,
    kind: SymbolKind,
    uses: Span,
) -> SymbolScope {
    scope(
        kind,
        ScopeOwner::UnresolvedCallee {
            document: document.id(),
            uses,
        },
    )
}

fn jobs_of(workflow: &Workflow) -> impl Iterator<Item = &Job> {
    workflow.jobs.iter().flat_map(|jobs| &jobs.jobs)
}

fn entry_name<V>(entry: &TemplatedMappingEntry<V>) -> Result<&Spanned<String>, Span> {
    match entry {
        TemplatedMappingEntry::Named { name, .. } => Ok(name),
        TemplatedMappingEntry::ComputedName {
            name: ComputedKey::SingleExpression(expression),
            ..
        } => Err(expression.delimited_span),
        TemplatedMappingEntry::ComputedName {
            name: ComputedKey::Interpolated(text),
            ..
        } => Err(text.span),
        TemplatedMappingEntry::Inserted { directive_span, .. } => Err(*directive_span),
    }
}

fn named_entries<V>(
    mapping: &TemplatedMapping<V>,
) -> impl Iterator<Item = Result<&Spanned<String>, Span>> {
    mapping.entries.iter().map(entry_name)
}

fn templated_span<T>(templated: &Templated<T>) -> Span {
    match templated {
        Templated::Literal(literal) => literal.span,
        Templated::SingleExpression(expression) => expression.delimited_span,
        Templated::Interpolated(text) => text.span,
    }
}

fn uses_text_of_job(job: &Job) -> Option<Span> {
    match &job.kind {
        JobKind::ReusableWorkflowCall(call) => call.uses.as_ref().map(|uses| uses.text.span),
        JobKind::StepRunning(_) => None,
    }
}

fn uses_text_of_step(step: &Step) -> Option<Span> {
    match &step.execution {
        StepExecution::UsesAction(uses_step) => uses_step.uses.as_ref().map(|uses| uses.text.span),
        StepExecution::RunScript(_)
        | StepExecution::WaitForBackgroundSteps(_)
        | StepExecution::WaitForAllBackgroundSteps(_)
        | StepExecution::CancelBackgroundStep(_)
        | StepExecution::Ambiguous(_)
        | StepExecution::Undetermined => None,
    }
}

fn same_sequence(left: StepSequenceOwner<'_>, right: StepSequenceOwner<'_>) -> bool {
    match (job_of(left), job_of(right)) {
        (Some(left), Some(right)) => left.id.span == right.id.span,
        (None, None) => true,
        (Some(_), None) | (None, Some(_)) => false,
    }
}

fn always(outcome: ResolutionOutcome) -> Vec<Resolution> {
    vec![Resolution {
        conditions: Vec::new(),
        outcome,
    }]
}

fn declared_or_unresolved(targets: Vec<SymbolId>) -> ResolutionOutcome {
    if targets.is_empty() {
        ResolutionOutcome::Unresolved
    } else {
        ResolutionOutcome::Declarations(targets)
    }
}

fn settled(incomplete: Option<IncompleteAnalyses>, ids: Vec<SymbolId>) -> ResolutionOutcome {
    match incomplete {
        Some(analyses) => ResolutionOutcome::Incomplete {
            analyses,
            otherwise: ids,
        },
        None => ResolutionOutcome::Declarations(ids),
    }
}

fn unsettled(incomplete: Option<IncompleteAnalyses>) -> ResolutionOutcome {
    incomplete.map_or(ResolutionOutcome::Unresolved, |analyses| {
        ResolutionOutcome::Incomplete {
            analyses,
            otherwise: Vec::new(),
        }
    })
}

fn joined(
    incomplete: Option<IncompleteAnalyses>,
    unknown: Option<&IncompleteAnalyses>,
) -> Option<IncompleteAnalyses> {
    match (incomplete, unknown) {
        (Some(mut analyses), Some(unknown)) => {
            analyses.add_all(unknown);
            Some(analyses)
        }
        (incomplete, unknown) => incomplete.or_else(|| unknown.cloned()),
    }
}

fn with_condition(
    mut conditions: Vec<ResolutionCondition>,
    condition: ResolutionCondition,
) -> Vec<ResolutionCondition> {
    conditions.push(condition);
    conditions
}

/// The runner keeps the `env` context in a case-insensitive dictionary on Windows and in a
/// case-sensitive one elsewhere: [`StepsRunner.cs`, lines 101 to 105][env-context].
///
/// [env-context]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Runner.Worker/StepsRunner.cs#L101-L105
fn env_context_comparisons(
    platform: RunnerPlatform,
) -> Vec<(Option<RunnerPlatform>, NameComparison)> {
    match platform {
        RunnerPlatform::Windows => vec![(None, NameComparison::IgnoringCase)],
        RunnerPlatform::MacOsOrLinux => vec![(None, NameComparison::Exact)],
        RunnerPlatform::Undetermined(_) => vec![
            (Some(RunnerPlatform::Windows), NameComparison::IgnoringCase),
            (Some(RunnerPlatform::MacOsOrLinux), NameComparison::Exact),
        ],
    }
}

fn condition_of(step: &Step) -> Option<&Condition> {
    match &step.execution {
        StepExecution::RunScript(run) => run.condition.as_ref(),
        StepExecution::UsesAction(uses_step) => uses_step.condition.as_ref(),
        StepExecution::WaitForBackgroundSteps(_)
        | StepExecution::WaitForAllBackgroundSteps(_)
        | StepExecution::CancelBackgroundStep(_)
        | StepExecution::Ambiguous(_)
        | StepExecution::Undetermined => None,
    }
}

fn uses_location_of(site: &StepSite<'_>) -> Option<UsesLocation> {
    let StepExecution::UsesAction(uses_step) = &site.step.execution else {
        return None;
    };
    uses_step.uses.as_ref().map(|uses| UsesLocation {
        document: site.document.id(),
        span: uses.occurrence_span(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayerRuns {
    Always,
    Never,
    When(Location),
}

fn runs_of(site: &StepSite<'_>) -> LayerRuns {
    let expression = match condition_of(site.step) {
        None | Some(Condition::Empty { .. }) => return LayerRuns::Always,
        Some(Condition::Implicit(expression) | Condition::SingleExpression(expression)) => {
            expression
        }
        Some(Condition::Interpolated(_)) => {
            return LayerRuns::When(at(site.document, site.step.span));
        }
    };
    match constant_truth_of_a_whole_condition(&expression.expression) {
        ConditionTruth::AlwaysTrue => LayerRuns::Always,
        ConditionTruth::AlwaysFalse => LayerRuns::Never,
        ConditionTruth::DecidedAtRuntime => LayerRuns::When(at(site.document, site.step.span)),
    }
}

#[derive(Debug, Clone, Copy)]
struct EnvironmentLayer {
    scope: SymbolScope,
    runs: LayerRuns,
}

#[derive(Debug, Clone)]
struct EnvironmentChain {
    caller: Option<Location>,
    runner: RunnerPlatform,
    layers: Vec<EnvironmentLayer>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnvironmentLookup {
    ScriptVariable,
    EnvContext,
}

#[derive(Debug, Clone, Copy)]
enum SegmentName<'expression> {
    Named { name: &'expression str, span: Span },
    Computed,
}

#[derive(Debug, Clone, Copy)]
struct Segment<'expression> {
    name: SegmentName<'expression>,
    receiver: &'expression Expression,
}

struct ContextChain<'expression> {
    context: String,
    context_span: Span,
    segments: Vec<Segment<'expression>>,
}

fn index_name(index: &Expression) -> SegmentName<'_> {
    let index = index.without_enclosing_parentheses();
    let ExpressionKind::StringLiteral(name) = &index.kind else {
        return SegmentName::Computed;
    };
    match Span::new(
        ByteOffset::new(index.span.start().to_u32() + 1),
        ByteOffset::new(index.span.end().to_u32().saturating_sub(1)),
    ) {
        Some(span) => SegmentName::Named { name, span },
        None => SegmentName::Computed,
    }
}

fn context_chain(expression: &Expression) -> Option<ContextChain<'_>> {
    match &expression.kind {
        ExpressionKind::ContextAccess(identifier) => Some(ContextChain {
            context: identifier.case_insensitive_name(),
            context_span: identifier.span,
            segments: Vec::new(),
        }),
        ExpressionKind::PropertyDereference { receiver, property } => {
            let mut chain = context_chain(receiver)?;
            chain.segments.push(Segment {
                name: SegmentName::Named {
                    name: &property.spelling,
                    span: property.span,
                },
                receiver,
            });
            Some(chain)
        }
        ExpressionKind::IndexAccess { operand, index } => {
            let mut chain = context_chain(operand)?;
            chain.segments.push(Segment {
                name: index_name(index),
                receiver: operand,
            });
            Some(chain)
        }
        ExpressionKind::ObjectFilter { receiver } => {
            let mut chain = context_chain(receiver)?;
            chain.segments.push(Segment {
                name: SegmentName::Computed,
                receiver,
            });
            Some(chain)
        }
        ExpressionKind::Grouping { inner } => context_chain(inner),
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}

fn longest_context_chains(expression: &Expression) -> Vec<ContextChain<'_>> {
    let mut chains = Vec::new();
    let mut unread = vec![expression];
    while let Some(expression) = unread.pop() {
        let Some(chain) = context_chain(expression) else {
            unread.extend(expression.children());
            continue;
        };
        let mut part = expression;
        loop {
            match &part.kind {
                ExpressionKind::PropertyDereference { receiver, .. }
                | ExpressionKind::ObjectFilter { receiver } => part = receiver,
                ExpressionKind::IndexAccess { operand, index } => {
                    unread.push(index);
                    part = operand;
                }
                ExpressionKind::Grouping { inner } => part = inner,
                ExpressionKind::NullLiteral
                | ExpressionKind::BooleanLiteral(_)
                | ExpressionKind::IntegerLiteral(_)
                | ExpressionKind::FloatLiteral(_)
                | ExpressionKind::StringLiteral(_)
                | ExpressionKind::ContextAccess(_)
                | ExpressionKind::FunctionCall { .. }
                | ExpressionKind::LogicalNot { .. }
                | ExpressionKind::Comparison { .. }
                | ExpressionKind::LogicalChain { .. }
                | ExpressionKind::MissingAfterSyntaxError => break,
            }
        }
        chains.push(chain);
    }
    chains
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Availability {
    Available,
    Missing,
    Unknown,
}

struct ExpressionPlace<'project> {
    document: &'project ProjectDocument,
    owner: ExpressionOwner<'project>,
    site: ExpressionSite,
    expression: &'project EmbeddedExpression,
    analysis: Option<&'project ExpressionAnalysis>,
}

impl ExpressionPlace<'_> {
    fn location(&self) -> Location {
        at(self.document, self.expression.delimited_span)
    }

    fn context_is_available(&self, chain: &ContextChain<'_>) -> bool {
        self.analysis.is_none_or(|analysis| {
            !analysis.problems.iter().any(|problem| {
                problem.span == chain.context_span
                    && matches!(
                        problem.kind,
                        ExpressionProblemKind::ContextNotAvailable { .. }
                            | ExpressionProblemKind::UnknownContext { .. }
                    )
            })
        })
    }

    fn availability(&self, segment: &Segment<'_>) -> Availability {
        let SegmentName::Named { name, .. } = segment.name else {
            return Availability::Unknown;
        };
        let Some(analysis) = self.analysis else {
            return Availability::Unknown;
        };
        match analysis.type_of_subexpression(segment.receiver) {
            Some(ValueType::Object(object)) => {
                if object.property(name).is_some() {
                    Availability::Available
                } else {
                    match object.other_properties() {
                        OtherProperties::Typed(_) => Availability::Unknown,
                        OtherProperties::Rejected | OtherProperties::Undocumented => {
                            Availability::Missing
                        }
                    }
                }
            }
            Some(_) | None => Availability::Unknown,
        }
    }

    fn workflow(&self) -> Option<&Workflow> {
        match self.owner {
            ExpressionOwner::Workflow { workflow } | ExpressionOwner::Job { workflow, .. } => {
                Some(workflow)
            }
            ExpressionOwner::Step(site) => match site.owner {
                StepSequenceOwner::Job { workflow, .. } => Some(workflow),
                StepSequenceOwner::CompositeAction { .. } => None,
            },
            ExpressionOwner::ActionManifest { .. } => None,
        }
    }

    fn job(&self) -> Option<&Job> {
        match self.owner {
            ExpressionOwner::Job { job, .. } => Some(job),
            ExpressionOwner::Step(site) => job_of(site.owner),
            ExpressionOwner::Workflow { .. } | ExpressionOwner::ActionManifest { .. } => None,
        }
    }

    fn sequence(&self) -> Option<StepSequenceOwner<'_>> {
        match self.owner {
            ExpressionOwner::Step(site) => Some(site.owner),
            ExpressionOwner::Job { workflow, job } => {
                Some(StepSequenceOwner::Job { workflow, job })
            }
            ExpressionOwner::ActionManifest { manifest } => {
                Some(StepSequenceOwner::CompositeAction { manifest })
            }
            ExpressionOwner::Workflow { .. } => None,
        }
    }
}

struct Reading<'project> {
    project: &'project Project,
    call_graph: &'project ProjectCallGraph<'project>,
    step_sites: Vec<StepSite<'project>>,
    table: SymbolTable,
    symbols_by_name: HashMap<(SymbolScope, String), SymbolId>,
    symbols_by_folded_name: HashMap<(SymbolScope, String), Vec<SymbolId>>,
    references_by_place: HashMap<(Vec<SymbolScope>, Location), usize>,
    script_readings: HashMap<(DocumentId, Span), Rc<Vec<ScriptReading>>>,
}

impl<'project> Reading<'project> {
    fn declare(&mut self, scope: SymbolScope, name: &str, text: SymbolText) {
        let key = (scope, name_key(scope.kind, name));
        match self.symbols_by_name.get(&key) {
            Some(id) => self.table.symbols[id.0].declarations.push(text),
            None => {
                let id = SymbolId(self.table.symbols.len());
                self.table.symbols.push(Symbol {
                    scope,
                    name: name.to_owned(),
                    declarations: vec![text],
                });
                self.table.references_of_symbols.push(Vec::new());
                self.table
                    .symbols_by_scope
                    .entry(scope)
                    .or_default()
                    .push(id);
                self.symbols_by_name.insert(key, id);
                self.symbols_by_folded_name
                    .entry((scope, ordinal_ignore_case_key(name)))
                    .or_default()
                    .push(id);
            }
        }
    }

    fn declare_name(
        &mut self,
        scope: SymbolScope,
        document: &ProjectDocument,
        name: &Spanned<String>,
    ) {
        self.declare(scope, &name.value, text_of_name(document, name));
    }

    fn declare_unknown(&mut self, scope: SymbolScope, analysis: IncompleteAnalysis) {
        match self.table.unknown_declarations.entry(scope) {
            Entry::Occupied(mut known) => known.get_mut().add(analysis),
            Entry::Vacant(place) => {
                place.insert(IncompleteAnalyses::of(analysis));
            }
        }
    }

    fn declare_names_of_expression(&mut self, scope: SymbolScope, expression: Location) {
        self.declare_unknown(scope, IncompleteAnalysis::Expression { expression });
    }

    fn refer_to_unknown_names(&mut self, scopes: Vec<SymbolScope>, analysis: IncompleteAnalysis) {
        let may_read = scopes
            .iter()
            .flat_map(|scope| self.table.symbols_in(*scope).map(|(id, _)| id))
            .collect();
        self.table.unknown_references.push(UnknownReference {
            analysis,
            scopes,
            may_read,
        });
    }

    fn refer_to_names_of_expression(&mut self, scopes: Vec<SymbolScope>, expression: Location) {
        self.refer_to_unknown_names(scopes, IncompleteAnalysis::Expression { expression });
    }

    fn resolve_in(
        &self,
        scopes: &[SymbolScope],
        name: &str,
        comparison: NameComparison,
    ) -> ResolutionOutcome {
        let mut incomplete = None;
        for scope in scopes {
            let found = self.find_symbols(*scope, name, comparison);
            if !found.is_empty() {
                return settled(incomplete, found);
            }
            incomplete = joined(incomplete, self.table.unknown_declarations.get(scope));
        }
        unsettled(incomplete)
    }

    fn find_symbols(
        &self,
        scope: SymbolScope,
        name: &str,
        comparison: NameComparison,
    ) -> Vec<SymbolId> {
        self.symbols_by_folded_name
            .get(&(scope, ordinal_ignore_case_key(name)))
            .into_iter()
            .flatten()
            .copied()
            .filter(|id| comparison.matches(&self.table.symbols[id.0].name, name))
            .collect()
    }

    fn refer(
        &mut self,
        scopes: Vec<SymbolScope>,
        name: &str,
        text: SymbolText,
        comparison: NameComparison,
        resolutions: Vec<Resolution>,
        bindings: Vec<Location>,
    ) {
        let key = (scopes.clone(), text.location);
        if self.references_by_place.contains_key(&key) {
            return;
        }
        let index = self.table.references.len();
        let mut touched: Vec<SymbolId> = resolutions
            .iter()
            .flat_map(|resolution| resolution.outcome.symbols())
            .collect();
        touched.sort_unstable();
        touched.dedup();
        for target in touched {
            self.table.references_of_symbols[target.0].push(index);
        }
        for scope in &scopes {
            self.table
                .references_by_scope
                .entry(*scope)
                .or_default()
                .push(index);
        }
        self.table.references.push(SymbolReference {
            scopes,
            name: name.to_owned(),
            text,
            comparison,
            resolutions,
            bindings,
        });
        self.references_by_place.insert(key, index);
    }

    fn refer_in_order(
        &mut self,
        scopes: Vec<SymbolScope>,
        name: &str,
        text: SymbolText,
        comparison: NameComparison,
        bindings: Vec<Location>,
    ) -> bool {
        let outcome = self.resolve_in(&scopes, name, comparison);
        let declared = matches!(outcome, ResolutionOutcome::Declarations(_));
        self.refer(scopes, name, text, comparison, always(outcome), bindings);
        declared
    }

    fn refer_to_all(
        &mut self,
        scopes: Vec<SymbolScope>,
        name: &str,
        text: SymbolText,
        bindings: Vec<Location>,
    ) -> Vec<SymbolId> {
        let targets: Vec<SymbolId> = scopes
            .iter()
            .flat_map(|scope| self.find_symbols(*scope, name, NameComparison::IgnoringCase))
            .collect();
        let outcome = if targets.is_empty() {
            self.resolve_in(&scopes, name, NameComparison::IgnoringCase)
        } else {
            ResolutionOutcome::Declarations(targets.clone())
        };
        self.refer(
            scopes,
            name,
            text,
            NameComparison::IgnoringCase,
            always(outcome),
            bindings,
        );
        targets
    }

    fn callee_workflow(&self, document: &ProjectDocument, job: &Job) -> CalleeOfJob<'project> {
        let JobKind::ReusableWorkflowCall(call) = &job.kind else {
            return CalleeOfJob::NotACall;
        };
        let Some(uses) = &call.uses else {
            return CalleeOfJob::NotACall;
        };
        match self
            .project
            .uses_resolution(UsesSiteId::job(document.id(), uses))
        {
            Some(UsesResolution::ReusableWorkflow(callee)) => self.project.document(callee).map_or(
                CalleeOfJob::Unresolved(uses.text.span),
                CalleeOfJob::Workflow,
            ),
            Some(
                UsesResolution::Action(_)
                | UsesResolution::LocalWorkflowFileMissing
                | UsesResolution::DependsOnCallerCheckout,
            )
            | None => CalleeOfJob::Unresolved(uses.text.span),
        }
    }

    fn callee_manifest(&self, document: &ProjectDocument, step: &Step) -> CalleeOfStep<'project> {
        let StepExecution::UsesAction(uses_step) = &step.execution else {
            return CalleeOfStep::NotAUsesStep;
        };
        let Some(uses) = &uses_step.uses else {
            return CalleeOfStep::NotAUsesStep;
        };
        let unresolved = CalleeOfStep::Unresolved(uses.text.span);
        let Some(UsesResolution::Action(action)) = self
            .project
            .uses_resolution(UsesSiteId::step(document.id(), uses))
        else {
            return unresolved;
        };
        match self
            .project
            .action(action)
            .map(|action| &action.declaration)
        {
            Some(ActionDeclaration::ManifestFile { manifest }) => self
                .project
                .document(*manifest)
                .map_or(unresolved, CalleeOfStep::Manifest),
            Some(
                ActionDeclaration::DockerfileWithoutManifest { .. }
                | ActionDeclaration::ContainerImageInUses { .. },
            )
            | None => unresolved,
        }
    }

    fn declare_environment(
        &mut self,
        scope: SymbolScope,
        document: &ProjectDocument,
        variables: Option<&Templated<EnvironmentVariables>>,
    ) {
        match variables {
            None => {}
            Some(Templated::Literal(mapping)) => {
                for name in named_entries(&mapping.value) {
                    match name {
                        Ok(name) => self.declare_name(scope, document, name),
                        Err(cause) => self.declare_names_of_expression(scope, at(document, cause)),
                    }
                }
            }
            Some(Templated::SingleExpression(expression)) => {
                let ConstantValue::Known(RunnerExpressionValue::Object(variables)) =
                    evaluate_constant(&expression.expression)
                else {
                    self.declare_names_of_expression(
                        scope,
                        at(document, expression.delimited_span),
                    );
                    return;
                };
                for name in variables.keys() {
                    self.declare(
                        scope,
                        name,
                        SymbolText {
                            location: at(document, expression.delimited_span),
                            name: NameText::WrittenOtherwise,
                        },
                    );
                }
            }
            Some(Templated::Interpolated(text)) => {
                self.declare_names_of_expression(scope, at(document, text.span));
            }
        }
    }

    fn declare_workflow_names(&mut self) {
        let names = scope(SymbolKind::WorkflowName, ScopeOwner::Repository);
        for document in self.project.documents() {
            if document.role() != DocumentRole::WorkflowInWorkflowsDirectory {
                continue;
            }
            let Some(workflow) = document.workflow() else {
                continue;
            };
            match (DeclaredWorkflowName::of_document(document), &workflow.name) {
                (DeclaredWorkflowName::Literal { .. }, Some(name)) => {
                    self.declare_name(names, document, name);
                }
                (DeclaredWorkflowName::WithoutName, _) => {}
                (DeclaredWorkflowName::Literal { .. } | DeclaredWorkflowName::NotParsed, _) => {
                    self.declare_names_of_expression(
                        names,
                        at(document, Span::empty_at(ByteOffset::new(0))),
                    );
                }
            }
        }
    }

    fn declare_workflow(
        &mut self,
        document: &'project ProjectDocument,
        workflow: &'project Workflow,
    ) {
        self.declare_environment(
            file_scope(document, SymbolKind::EnvironmentVariable),
            document,
            workflow.environment_variables.as_ref(),
        );
        for job in jobs_of(workflow) {
            self.declare_name(file_scope(document, SymbolKind::Job), document, &job.id);
            if let JobKind::StepRunning(step_running) = &job.kind {
                let outputs = job_scope(document, SymbolKind::JobOutput, job);
                for name in step_running.outputs.iter().flat_map(named_entries) {
                    match name {
                        Ok(name) => self.declare_name(outputs, document, name),
                        Err(cause) => {
                            self.declare_names_of_expression(outputs, at(document, cause));
                        }
                    }
                }
                self.declare_environment(
                    job_scope(document, SymbolKind::EnvironmentVariable, job),
                    document,
                    step_running.environment_variables.as_ref(),
                );
                let services = job_scope(document, SymbolKind::ServiceContainer, job);
                match &step_running.services {
                    None => {}
                    Some(Templated::Literal(mapping)) => {
                        for name in named_entries(&mapping.value) {
                            match name {
                                Ok(name) => self.declare_name(services, document, name),
                                Err(cause) => {
                                    self.declare_names_of_expression(services, at(document, cause));
                                }
                            }
                        }
                    }
                    Some(
                        computed @ (Templated::SingleExpression(_) | Templated::Interpolated(_)),
                    ) => {
                        self.declare_names_of_expression(
                            services,
                            at(document, templated_span(computed)),
                        );
                    }
                }
            }
            self.declare_matrix(document, job);
        }
        if let Some(configuration) =
            workflow_call_configuration(workflow).and_then(|trigger| trigger.configuration)
        {
            let inputs = file_scope(document, SymbolKind::WorkflowCallInput);
            for input in configuration
                .inputs
                .iter()
                .flat_map(|section| &section.declarations)
            {
                self.declare_name(inputs, document, &input.name);
            }
            let secrets = file_scope(document, SymbolKind::WorkflowSecret);
            for secret in configuration
                .secrets
                .iter()
                .flat_map(|section| &section.declarations)
            {
                self.declare_name(secrets, document, &secret.name);
            }
            let outputs = file_scope(document, SymbolKind::WorkflowOutput);
            for output in configuration
                .outputs
                .iter()
                .flat_map(|section| &section.declarations)
            {
                self.declare_name(outputs, document, &output.name);
            }
        }
        let inputs = file_scope(document, SymbolKind::WorkflowDispatchInput);
        for trigger in workflow
            .triggers
            .iter()
            .flat_map(|triggers| &triggers.triggers)
        {
            let TriggerConfiguration::WorkflowDispatch(configuration) = &trigger.configuration
            else {
                continue;
            };
            let Some(entry) = &configuration.inputs else {
                continue;
            };
            match &entry.inputs {
                WorkflowDispatchInputs::Declared(section) => {
                    for input in &section.declarations {
                        self.declare_name(inputs, document, &input.name);
                    }
                }
                WorkflowDispatchInputs::Null { .. } => {}
            }
        }
    }

    fn matrix_combination_keys<'model>(
        document: &ProjectDocument,
        combinations: Option<&'model MatrixCombinations>,
    ) -> (Vec<&'model Spanned<String>>, Vec<Location>) {
        let mut keys = Vec::new();
        let mut computed_places = Vec::new();
        match combinations {
            None => {}
            Some(Templated::Literal(list)) => {
                for combination in &list.value {
                    match combination {
                        Templated::Literal(entries) => {
                            for entry in &entries.value {
                                match entry_name(entry) {
                                    Ok(name) => keys.push(name),
                                    Err(cause) => computed_places.push(at(document, cause)),
                                }
                            }
                        }
                        computed
                        @ (Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                            computed_places.push(at(document, templated_span(computed)));
                        }
                    }
                }
            }
            Some(computed @ (Templated::SingleExpression(_) | Templated::Interpolated(_))) => {
                computed_places.push(at(document, templated_span(computed)));
            }
        }
        (keys, computed_places)
    }

    fn declare_matrix(&mut self, document: &ProjectDocument, job: &Job) {
        let scope = job_scope(document, SymbolKind::MatrixKey, job);
        let matrix = match &job.strategy {
            None => return,
            Some(Templated::Literal(strategy)) => match &strategy.value.matrix {
                None => return,
                Some(Templated::Literal(matrix)) => &matrix.value,
                Some(computed @ (Templated::SingleExpression(_) | Templated::Interpolated(_))) => {
                    self.declare_names_of_expression(scope, at(document, templated_span(computed)));
                    return;
                }
            },
            Some(computed @ (Templated::SingleExpression(_) | Templated::Interpolated(_))) => {
                self.declare_names_of_expression(scope, at(document, templated_span(computed)));
                return;
            }
        };
        for entry in &matrix.axes {
            match entry_name(entry) {
                Ok(name) => self.declare_name(scope, document, name),
                Err(cause) => self.declare_names_of_expression(scope, at(document, cause)),
            }
        }
        let (included, computed_included) =
            Self::matrix_combination_keys(document, matrix.include.as_ref());
        for name in included {
            self.declare_name(scope, document, name);
        }
        for place in computed_included {
            self.declare_names_of_expression(scope, place);
        }
        let (excluded, computed_excluded) =
            Self::matrix_combination_keys(document, matrix.exclude.as_ref());
        for place in computed_excluded {
            self.refer_to_names_of_expression(vec![scope], place);
        }
        for name in excluded {
            self.refer_in_order(
                vec![scope],
                &name.value,
                text_of_name(document, name),
                NameComparison::IgnoringCase,
                Vec::new(),
            );
        }
    }

    fn declare_action_manifest(&mut self, document: &ProjectDocument, manifest: &ActionManifest) {
        let inputs = file_scope(document, SymbolKind::ActionInput);
        let outputs = file_scope(document, SymbolKind::ActionOutput);
        let code = manifest
            .runs
            .as_ref()
            .and_then(|runs| match runs.execution {
                ActionExecution::Composite(_) => None,
                ActionExecution::JavaScript(_)
                | ActionExecution::Container(_)
                | ActionExecution::Plugin(_)
                | ActionExecution::Undetermined => {
                    Some(runs.using.as_ref().map_or(runs.span, |using| using.span))
                }
            });
        for input in manifest
            .inputs
            .iter()
            .flat_map(|section| &section.declarations)
        {
            self.declare_name(inputs, document, &input.id);
        }
        for output in manifest
            .outputs
            .iter()
            .flat_map(|section| &section.declarations)
        {
            self.declare_name(outputs, document, &output.id);
        }
        if let Some(code) = code {
            let runs = at(document, code);
            self.declare_unknown(outputs, IncompleteAnalysis::ActionCode { runs });
            self.refer_to_unknown_names(vec![inputs], IncompleteAnalysis::ActionCode { runs });
        }
    }

    fn script_languages(
        &self,
        site: &StepSite<'project>,
    ) -> (Vec<ScriptReaderLanguage>, Option<IncompleteAnalysis>) {
        let shells = self.call_graph.possible_shells_of_step(site);
        let mut languages = Vec::new();
        let mut unread = None;
        for choice in distinct_script_reader_choices(&shells, &CustomShells::default()) {
            match choice {
                ScriptReaderChoice::ReadsTheScriptAs(language) => languages.push(language),
                ScriptReaderChoice::ShellStopsBeforeTheScript => {}
                shell @ (ScriptReaderChoice::LanguageWithoutReader { .. }
                | ScriptReaderChoice::Unread(_)) => {
                    unread.get_or_insert(IncompleteAnalysis::ScriptWithoutReader {
                        script: script_location(site),
                        shell,
                    });
                }
            }
        }
        (languages, unread)
    }

    fn line_ends_of(&self, site: &StepSite<'project>) -> RunnerFileLineEnds {
        let platforms: Vec<RunnerPlatform> = self
            .call_graph
            .step_sequence_invocations(site.document, site.owner)
            .iter()
            .map(|invocation| invocation.runner.platform)
            .collect();
        if platforms
            .iter()
            .all(|platform| *platform == RunnerPlatform::MacOsOrLinux)
        {
            RunnerFileLineEnds::LineFeedOfALinuxOrMacOsRunner
        } else if platforms
            .iter()
            .all(|platform| *platform == RunnerPlatform::Windows)
        {
            RunnerFileLineEnds::CarriageReturnAndLineFeedOfAWindowsRunner
        } else {
            RunnerFileLineEnds::EitherRunner
        }
    }

    fn declare_script_records(
        &mut self,
        site: &StepSite<'project>,
        script: &TextWithSourceMap,
        readings: &[ScriptReading],
        file: RunnerFile,
        scope: SymbolScope,
    ) {
        let mut found_of_each_language: Vec<Vec<(String, SymbolText)>> = Vec::new();
        let line_ends = self.line_ends_of(site);
        for reading in readings.iter() {
            let records = parse_runner_file_writes(file, &reading.runner_file_writes, line_ends);
            if records.completeness != RunnerFileRecordsCompleteness::KnowsEveryWrite {
                self.declare_unknown(
                    scope,
                    IncompleteAnalysis::ScriptWritesUnknownText {
                        script: script_location(site),
                    },
                );
            }
            let texts = records
                .records
                .into_iter()
                .filter_map(|record| {
                    let source_of = |range: &Range<usize>| {
                        script.source_map.source_span_of(Span::new(
                            ByteOffset::from_usize(range.start)?,
                            ByteOffset::from_usize(range.end)?,
                        )?)
                    };
                    let write = reading.runner_file_writes.get(record.starting_write)?;
                    let location = at(site.document, source_of(&write.destination_byte_range)?);
                    let name = match record.name_in_script.as_ref().and_then(source_of) {
                        Some(span) => match verbatim(site.document, Some(span), &record.name) {
                            NameText::Verbatim(name) => NameText::Verbatim(name),
                            NameText::WrittenOtherwise
                            | NameText::WrittenByAScript
                            | NameText::AssignedByAScript
                            | NameText::UsedByAScriptInAnotherForm => NameText::WrittenByAScript,
                        },
                        None => NameText::WrittenByAScript,
                    };
                    Some((record.name, SymbolText { location, name }))
                })
                .collect();
            found_of_each_language.push(texts);
        }
        let Some((first, others)) = found_of_each_language.split_first() else {
            return;
        };
        if others.iter().any(|other| other != first) {
            self.declare_unknown(
                scope,
                IncompleteAnalysis::ScriptWritesUnknownText {
                    script: script_location(site),
                },
            );
        }
        let mut declared: Vec<(String, SymbolText)> = Vec::new();
        for (name, text) in found_of_each_language.into_iter().flatten() {
            if !declared.contains(&(name.clone(), text)) {
                declared.push((name, text));
            }
        }
        for (name, text) in declared {
            self.declare(scope, &name, text);
        }
    }

    fn declare_step(&mut self, site: &StepSite<'project>) {
        if let Some(id) = &site.step.id {
            self.declare_name(steps_scope(site.document, site.owner), site.document, id);
        }
        self.declare_environment(
            step_scope(
                site.document,
                SymbolKind::EnvironmentVariable,
                site.owner,
                site.step,
            ),
            site.document,
            site.step.environment_variables(),
        );
        let StepExecution::RunScript(run) = &site.step.execution else {
            return;
        };
        let outputs = step_scope(site.document, SymbolKind::StepOutput, site.owner, site.step);
        let environment = script_environment_scope(site.document, site.owner, site.step);
        let Some(script) = &run.script_text else {
            if let Some(computed) = &run.script {
                let expression = at(site.document, templated_span(computed));
                self.declare_names_of_expression(outputs, expression);
                self.declare_names_of_expression(environment, expression);
            }
            return;
        };
        let (languages, unread) = self.script_languages(site);
        if let Some(unread) = unread {
            self.declare_unknown(outputs, unread.clone());
            self.declare_unknown(environment, unread);
        }
        let readings = self.readings_of(site, script, &languages);
        self.declare_script_records(site, script, &readings, RunnerFile::Output, outputs);
        self.declare_script_records(
            site,
            script,
            &readings,
            RunnerFile::Environment,
            environment,
        );
    }

    fn readings_of(
        &mut self,
        site: &StepSite<'project>,
        script: &TextWithSourceMap,
        languages: &[ScriptReaderLanguage],
    ) -> Rc<Vec<ScriptReading>> {
        Rc::clone(
            self.script_readings
                .entry((site.document.id(), site.step.span))
                .or_insert_with(|| {
                    Rc::new(
                        languages
                            .iter()
                            .map(|language| read_script(&script.text, *language))
                            .collect(),
                    )
                }),
        )
    }

    fn earlier_steps_of(&self, site: &StepSite<'project>) -> Vec<StepSite<'project>> {
        let mut earlier: Vec<StepSite<'project>> = self
            .step_sites
            .iter()
            .filter(|other| {
                other.document.id() == site.document.id()
                    && same_sequence(other.owner, site.owner)
                    && other.step.span.start() < site.step.span.start()
            })
            .copied()
            .collect();
        earlier.sort_by_key(|other| std::cmp::Reverse(other.step.span.start()));
        earlier
    }

    fn caller_site_at(&self, location: &UsesLocation) -> Option<StepSite<'project>> {
        self.step_sites
            .iter()
            .find(|site| uses_location_of(site).as_ref() == Some(location))
            .copied()
    }

    fn location_of_uses(&self, location: &UsesLocation) -> Option<Location> {
        let document = self.project.document(location.document)?;
        Some(at(document, location.span))
    }

    fn push_earlier_writes(&self, site: &StepSite<'project>, layers: &mut Vec<EnvironmentLayer>) {
        for earlier in self.earlier_steps_of(site) {
            layers.push(EnvironmentLayer {
                scope: script_environment_scope(earlier.document, earlier.owner, earlier.step),
                runs: runs_of(&earlier),
            });
        }
    }

    fn push_job_environment(
        document: &ProjectDocument,
        job: &Job,
        layers: &mut Vec<EnvironmentLayer>,
    ) {
        for scope in [
            job_scope(document, SymbolKind::EnvironmentVariable, job),
            file_scope(document, SymbolKind::EnvironmentVariable),
        ] {
            layers.push(EnvironmentLayer {
                scope,
                runs: LayerRuns::Always,
            });
        }
    }

    fn environment_chains(&self, place: &ExpressionPlaceOwner<'project>) -> Vec<EnvironmentChain> {
        match place {
            ExpressionPlaceOwner::Step {
                site,
                sees_its_own_environment,
            } => {
                let invocations = self
                    .call_graph
                    .step_sequence_invocations(site.document, site.owner);
                let several_callers = invocations.len() > 1;
                invocations
                    .iter()
                    .map(|invocation| {
                        let mut layers = Vec::new();
                        if *sees_its_own_environment {
                            layers.push(EnvironmentLayer {
                                scope: step_scope(
                                    site.document,
                                    SymbolKind::EnvironmentVariable,
                                    site.owner,
                                    site.step,
                                ),
                                runs: LayerRuns::Always,
                            });
                        }
                        self.push_earlier_writes(site, &mut layers);
                        let mut outermost = *site;
                        for location in invocation.called_through.iter().rev() {
                            let Some(caller) = self.caller_site_at(location) else {
                                break;
                            };
                            layers.push(EnvironmentLayer {
                                scope: step_scope(
                                    caller.document,
                                    SymbolKind::EnvironmentVariable,
                                    caller.owner,
                                    caller.step,
                                ),
                                runs: LayerRuns::Always,
                            });
                            self.push_earlier_writes(&caller, &mut layers);
                            outermost = caller;
                        }
                        if let StepSequenceOwner::Job { job, .. } = outermost.owner {
                            Self::push_job_environment(outermost.document, job, &mut layers);
                        }
                        EnvironmentChain {
                            caller: several_callers
                                .then(|| invocation.called_through.last())
                                .flatten()
                                .and_then(|location| self.location_of_uses(location)),
                            runner: invocation.runner.platform,
                            layers,
                        }
                    })
                    .collect()
            }
            ExpressionPlaceOwner::Job {
                document,
                job,
                sees_its_own_environment,
            } => {
                let mut layers = Vec::new();
                Self::push_job_environment(document, job, &mut layers);
                if !*sees_its_own_environment {
                    layers.remove(0);
                }
                vec![EnvironmentChain {
                    caller: None,
                    runner: runner_knowledge_of_job(job).platform,
                    layers,
                }]
            }
            ExpressionPlaceOwner::Workflow {
                document,
                sees_its_own_environment: true,
            } => vec![EnvironmentChain {
                caller: None,
                runner: RunnerPlatform::Undetermined(
                    UndeterminedRunnerPlatform::WorkflowDefaultsForEveryJob,
                ),
                layers: vec![EnvironmentLayer {
                    scope: file_scope(document, SymbolKind::EnvironmentVariable),
                    runs: LayerRuns::Always,
                }],
            }],
            ExpressionPlaceOwner::Workflow {
                sees_its_own_environment: false,
                ..
            }
            | ExpressionPlaceOwner::ActionManifest => Vec::new(),
        }
    }

    fn resolve_layers(
        &self,
        layers: &[EnvironmentLayer],
        name: &str,
        comparison: NameComparison,
        conditions: Vec<ResolutionCondition>,
        resolutions: &mut Vec<Resolution>,
    ) {
        let Some((layer, rest)) = layers.split_first() else {
            resolutions.push(Resolution {
                conditions,
                outcome: ResolutionOutcome::Unresolved,
            });
            return;
        };
        let step = match layer.runs {
            LayerRuns::Never => {
                return self.resolve_layers(rest, name, comparison, conditions, resolutions);
            }
            LayerRuns::Always => None,
            LayerRuns::When(step) => Some(step),
        };
        let Some(outcome) = self.outcome_of_layer(layer, rest, name, comparison) else {
            return self.resolve_layers(rest, name, comparison, conditions, resolutions);
        };
        let Some(step) = step else {
            resolutions.push(Resolution {
                conditions,
                outcome,
            });
            return;
        };
        resolutions.push(Resolution {
            conditions: with_condition(conditions.clone(), ResolutionCondition::StepRuns(step)),
            outcome,
        });
        self.resolve_layers(
            rest,
            name,
            comparison,
            with_condition(conditions, ResolutionCondition::StepIsSkipped(step)),
            resolutions,
        );
    }

    fn outcome_of_layer(
        &self,
        layer: &EnvironmentLayer,
        rest: &[EnvironmentLayer],
        name: &str,
        comparison: NameComparison,
    ) -> Option<ResolutionOutcome> {
        let found = self.find_symbols(layer.scope, name, comparison);
        if !found.is_empty() {
            return Some(ResolutionOutcome::Declarations(found));
        }
        let unknown = self.table.unknown_declarations.get(&layer.scope)?;
        Some(self.incomplete_through(rest, name, comparison, unknown.clone()))
    }

    fn incomplete_through(
        &self,
        layers: &[EnvironmentLayer],
        name: &str,
        comparison: NameComparison,
        mut analyses: IncompleteAnalyses,
    ) -> ResolutionOutcome {
        let mut otherwise = Vec::new();
        for layer in layers {
            if layer.runs == LayerRuns::Never {
                continue;
            }
            let found = self.find_symbols(layer.scope, name, comparison);
            let declares = !found.is_empty();
            otherwise.extend(found);
            if declares && layer.runs == LayerRuns::Always {
                break;
            }
            if !declares && let Some(unknown) = self.table.unknown_declarations.get(&layer.scope) {
                analyses.add_all(unknown);
            }
        }
        ResolutionOutcome::Incomplete {
            analyses,
            otherwise,
        }
    }

    fn environment_resolutions(
        &self,
        chains: &[EnvironmentChain],
        name: &str,
        lookup: EnvironmentLookup,
    ) -> (Vec<Resolution>, NameComparison) {
        let mut resolutions = Vec::new();
        let mut loosest = NameComparison::Exact;
        for chain in chains {
            let comparisons = match lookup {
                EnvironmentLookup::ScriptVariable => vec![(None, NameComparison::Exact)],
                EnvironmentLookup::EnvContext => env_context_comparisons(chain.runner),
            };
            let mut of_chain: Vec<Vec<Resolution>> = Vec::new();
            for (_, comparison) in &comparisons {
                if *comparison == NameComparison::IgnoringCase {
                    loosest = NameComparison::IgnoringCase;
                }
                let mut found = Vec::new();
                self.resolve_layers(&chain.layers, name, *comparison, Vec::new(), &mut found);
                of_chain.push(found);
            }
            let same_on_each_runner = of_chain.windows(2).all(|pair| pair[0] == pair[1]);
            let kept = if same_on_each_runner {
                1
            } else {
                of_chain.len()
            };
            for ((runner, _), found) in comparisons.iter().zip(of_chain).take(kept) {
                for mut resolution in found {
                    let mut conditions: Vec<ResolutionCondition> = Vec::new();
                    conditions.extend(chain.caller.map(ResolutionCondition::CalledFrom));
                    if !same_on_each_runner {
                        conditions.extend(runner.map(ResolutionCondition::Runner));
                    }
                    conditions.append(&mut resolution.conditions);
                    resolution.conditions = conditions;
                    resolutions.push(resolution);
                }
            }
        }
        let first = resolutions
            .first()
            .map(|resolution| resolution.outcome.clone());
        if let Some(outcome) = first
            && resolutions
                .iter()
                .all(|resolution| resolution.outcome == outcome)
        {
            return (always(outcome), loosest);
        }
        (resolutions, loosest)
    }

    fn environment_scopes_of(chains: &[EnvironmentChain]) -> Vec<SymbolScope> {
        let mut scopes: Vec<SymbolScope> = Vec::new();
        for layer in chains.iter().flat_map(|chain| &chain.layers) {
            if !scopes.contains(&layer.scope) {
                scopes.push(layer.scope);
            }
        }
        scopes
    }

    fn visible_environment(&self, chains: &[EnvironmentChain]) -> Vec<SymbolId> {
        let mut visible: Vec<SymbolId> = Vec::new();
        for chain in chains {
            let mut shadowed: Vec<&str> = Vec::new();
            for layer in &chain.layers {
                if layer.runs == LayerRuns::Never {
                    continue;
                }
                let names: Vec<(SymbolId, &str)> = self
                    .table
                    .symbols_in(layer.scope)
                    .map(|(id, symbol)| (id, symbol.name.as_str()))
                    .collect();
                for (id, name) in &names {
                    if !shadowed.contains(name) && !visible.contains(id) {
                        visible.push(*id);
                    }
                }
                if layer.runs == LayerRuns::Always {
                    shadowed.extend(names.iter().map(|(_, name)| *name));
                }
            }
        }
        visible
    }

    fn refer_to_unknown_environment(
        &mut self,
        chains: &[EnvironmentChain],
        analysis: IncompleteAnalysis,
    ) {
        let may_read = self.visible_environment(chains);
        self.table.unknown_references.push(UnknownReference {
            analysis,
            scopes: Self::environment_scopes_of(chains),
            may_read,
        });
    }

    fn refer_to_environment_variable(
        &mut self,
        chains: &[EnvironmentChain],
        name: &str,
        text: SymbolText,
        lookup: EnvironmentLookup,
    ) {
        let (resolutions, comparison) = self.environment_resolutions(chains, name, lookup);
        self.refer(
            Self::environment_scopes_of(chains),
            name,
            text,
            comparison,
            resolutions,
            Vec::new(),
        );
    }

    fn refer_to_needed_jobs(&mut self, document: &ProjectDocument, workflow: &Workflow) {
        let jobs = file_scope(document, SymbolKind::Job);
        for job in jobs_of(workflow) {
            for needed in job.needs.iter().flat_map(|needs| &needs.job_ids) {
                self.refer_in_order(
                    vec![jobs],
                    &needed.value,
                    text_of_name(document, needed),
                    NameComparison::IgnoringCase,
                    Vec::new(),
                );
            }
        }
    }

    fn refer_to_workflow_names(&mut self, document: &ProjectDocument, workflow: &Workflow) {
        let names = scope(SymbolKind::WorkflowName, ScopeOwner::Repository);
        let patterns = workflow
            .triggers
            .iter()
            .flat_map(|triggers| &triggers.triggers)
            .filter(|trigger| {
                trigger.event.value == TriggerEventName::Known(TriggerEvent::WorkflowRun)
            })
            .filter_map(|trigger| match &trigger.configuration {
                TriggerConfiguration::Webhook(configuration) => Some(configuration),
                TriggerConfiguration::Unconfigured
                | TriggerConfiguration::Unreadable
                | TriggerConfiguration::Schedule(_)
                | TriggerConfiguration::WorkflowCall(_)
                | TriggerConfiguration::WorkflowDispatch(_)
                | TriggerConfiguration::RepositoryDispatch(_) => None,
            })
            .flat_map(|configuration| &configuration.filters)
            .filter(|filter| filter.kind.value == TriggerFilterKind::Workflows)
            .flat_map(|filter| &filter.patterns);
        let mut references = Vec::new();
        for pattern in patterns {
            let ParsedFilterPattern::Parsed(filter) = &pattern.pattern else {
                continue;
            };
            let literal = !pattern.text.value.contains(['*', '?', '[', ']', '!', '+']);
            let targets: Vec<SymbolId> = self
                .table
                .symbols_in(names)
                .filter(|(_, symbol)| filter.matches(&symbol.name))
                .map(|(id, _)| id)
                .collect();
            let mut text = text_of_name(document, &pattern.text);
            if !literal {
                text.name = NameText::WrittenOtherwise;
            }
            references.push((pattern.text.value.clone(), text, targets));
        }
        for (name, text, targets) in references {
            let outcome = if targets.is_empty() {
                unsettled(self.table.unknown_declarations.get(&names).cloned())
            } else {
                ResolutionOutcome::Declarations(targets)
            };
            self.refer(
                vec![names],
                &name,
                text,
                NameComparison::Exact,
                always(outcome),
                Vec::new(),
            );
        }
    }

    fn refer_to_waited_steps(&mut self, site: &StepSite<'project>) {
        let steps = steps_scope(site.document, site.owner);
        let names: Vec<&Spanned<String>> = match &site.step.execution {
            StepExecution::WaitForBackgroundSteps(wait) => match &wait.step_ids {
                Some(Templated::Literal(ids)) => ids.value.iter().collect(),
                Some(computed @ (Templated::SingleExpression(_) | Templated::Interpolated(_))) => {
                    self.refer_to_names_of_expression(
                        vec![steps],
                        at(site.document, templated_span(computed)),
                    );
                    return;
                }
                None => return,
            },
            StepExecution::CancelBackgroundStep(cancel) => match &cancel.step_id {
                Some(Templated::Literal(id)) => vec![id],
                Some(computed @ (Templated::SingleExpression(_) | Templated::Interpolated(_))) => {
                    self.refer_to_names_of_expression(
                        vec![steps],
                        at(site.document, templated_span(computed)),
                    );
                    return;
                }
                None => return,
            },
            StepExecution::RunScript(_)
            | StepExecution::UsesAction(_)
            | StepExecution::WaitForAllBackgroundSteps(_)
            | StepExecution::Ambiguous(_)
            | StepExecution::Undetermined => return,
        };
        for name in names {
            let target = site
                .document
                .earlier_steps_with_id(site.owner, site.position, &name.value)
                .filter_map(|step| step.id.as_ref())
                .filter(|id| id.value == name.value)
                .last()
                .map(|id| self.find_symbols(steps, &id.value, NameComparison::Exact))
                .unwrap_or_default();
            self.refer(
                vec![steps],
                &name.value,
                text_of_name(site.document, name),
                NameComparison::Exact,
                always(declared_or_unresolved(target)),
                Vec::new(),
            );
        }
    }

    fn refer_to_keys_of_callee<V>(
        &mut self,
        document: &ProjectDocument,
        scope: SymbolScope,
        mapping: &TemplatedMapping<V>,
        uses: Span,
    ) {
        let bindings = vec![at(document, uses)];
        for name in named_entries(mapping) {
            match name {
                Ok(name) => {
                    self.refer_in_order(
                        vec![scope],
                        &name.value,
                        text_of_name(document, name),
                        NameComparison::IgnoringCase,
                        bindings.clone(),
                    );
                }
                Err(cause) => self.refer_to_names_of_expression(vec![scope], at(document, cause)),
            }
        }
    }

    fn refer_from_uses_step(&mut self, site: &StepSite<'project>) {
        let StepExecution::UsesAction(uses_step) = &site.step.execution else {
            return;
        };
        let Some(uses) = &uses_step.uses else {
            return;
        };
        let callee = self.callee_manifest(site.document, site.step);
        let runs_code = match &callee {
            CalleeOfStep::NotAUsesStep => None,
            CalleeOfStep::Manifest(manifest) => manifest
                .action_manifest()
                .and_then(|manifest| manifest.runs.as_ref())
                .filter(|runs| !matches!(runs.execution, ActionExecution::Composite(_)))
                .map(|runs| IncompleteAnalysis::ActionCode {
                    runs: at(
                        manifest,
                        runs.using.as_ref().map_or(runs.span, |using| using.span),
                    ),
                }),
            CalleeOfStep::Unresolved(uses) => Some(IncompleteAnalysis::UnresolvedCallee {
                uses: at(site.document, *uses),
            }),
        };
        if let Some(analysis) = runs_code {
            let chains = self.environment_chains(&ExpressionPlaceOwner::Step {
                site: *site,
                sees_its_own_environment: true,
            });
            self.refer_to_unknown_environment(&chains, analysis);
        }
        let scope = match callee {
            CalleeOfStep::NotAUsesStep => return,
            CalleeOfStep::Manifest(manifest) => file_scope(manifest, SymbolKind::ActionInput),
            CalleeOfStep::Unresolved(uses) => {
                let scope = unresolved_callee_scope(site.document, SymbolKind::ActionInput, uses);
                self.declare_unknown(
                    scope,
                    IncompleteAnalysis::UnresolvedCallee {
                        uses: at(site.document, uses),
                    },
                );
                scope
            }
        };
        match &uses_step.inputs {
            Some(Templated::Literal(inputs)) => {
                self.refer_to_keys_of_callee(site.document, scope, &inputs.value, uses.text.span);
            }
            Some(computed @ (Templated::SingleExpression(_) | Templated::Interpolated(_))) => {
                self.refer_to_names_of_expression(
                    vec![scope],
                    at(site.document, templated_span(computed)),
                );
            }
            None => {}
        }
    }

    fn refer_from_called_workflows(&mut self, document: &ProjectDocument, workflow: &Workflow) {
        for job in jobs_of(workflow) {
            let JobKind::ReusableWorkflowCall(call) = &job.kind else {
                continue;
            };
            let Some(uses) = &call.uses else {
                continue;
            };
            let (inputs, secrets) = match self.callee_workflow(document, job) {
                CalleeOfJob::NotACall => continue,
                CalleeOfJob::Workflow(callee) => (
                    file_scope(callee, SymbolKind::WorkflowCallInput),
                    file_scope(callee, SymbolKind::WorkflowSecret),
                ),
                CalleeOfJob::Unresolved(span) => {
                    let inputs =
                        unresolved_callee_scope(document, SymbolKind::WorkflowCallInput, span);
                    let secrets =
                        unresolved_callee_scope(document, SymbolKind::WorkflowSecret, span);
                    self.declare_unknown(
                        inputs,
                        IncompleteAnalysis::UnresolvedCallee {
                            uses: at(document, span),
                        },
                    );
                    self.declare_unknown(
                        secrets,
                        IncompleteAnalysis::UnresolvedCallee {
                            uses: at(document, span),
                        },
                    );
                    (inputs, secrets)
                }
            };
            if let Some(mapping) = &call.inputs {
                self.refer_to_keys_of_callee(document, inputs, mapping, uses.text.span);
            }
            match &call.secrets {
                Some(CalledWorkflowSecrets::Passed(mapping)) => {
                    self.refer_to_keys_of_callee(document, secrets, mapping, uses.text.span);
                }
                Some(CalledWorkflowSecrets::Inherit { span }) => {
                    self.refer_to_unknown_names(
                        vec![secrets, file_scope(document, SymbolKind::WorkflowSecret)],
                        IncompleteAnalysis::InheritedSecrets {
                            inherit: at(document, *span),
                        },
                    );
                }
                None => {}
            }
        }
    }

    fn refer_from_script(&mut self, site: &StepSite<'project>) {
        let StepExecution::RunScript(run) = &site.step.execution else {
            return;
        };
        let chains = self.environment_chains(&ExpressionPlaceOwner::Step {
            site: *site,
            sees_its_own_environment: true,
        });
        let Some(script) = &run.script_text else {
            if let Some(computed) = &run.script {
                self.refer_to_unknown_environment(
                    &chains,
                    IncompleteAnalysis::Expression {
                        expression: at(site.document, templated_span(computed)),
                    },
                );
            }
            return;
        };
        let (languages, unread) = self.script_languages(site);
        if let Some(unread) = unread {
            self.refer_to_unknown_environment(&chains, unread);
        }
        let written_records: Vec<(String, Location)> = [
            step_scope(site.document, SymbolKind::StepOutput, site.owner, site.step),
            script_environment_scope(site.document, site.owner, site.step),
        ]
        .into_iter()
        .flat_map(|scope| self.table.symbols_in(scope))
        .flat_map(|(_, symbol)| {
            symbol
                .declarations
                .iter()
                .map(|declaration| (symbol.name.clone(), declaration.place()))
        })
        .collect();
        let source_span_of = |range: &Range<usize>| {
            script.source_map.source_span_of(Span::new(
                ByteOffset::from_usize(range.start)?,
                ByteOffset::from_usize(range.end)?,
            )?)
        };
        let readings = self.readings_of(site, script, &languages);
        for reading in readings.iter() {
            for unlisted in &reading.unlisted_environment_reads {
                if !blocks_environment_renames(&unlisted.form) {
                    continue;
                }
                let read = source_span_of(&unlisted.byte_range)
                    .map_or_else(|| script_location(site), |span| at(site.document, span));
                self.refer_to_unknown_environment(
                    &chains,
                    IncompleteAnalysis::UnlistedEnvironmentRead {
                        read,
                        form: unlisted.form.clone(),
                    },
                );
            }
            for mention in &reading.environment_variables {
                let Some(span) = source_span_of(&mention.name_byte_range) else {
                    continue;
                };
                let mentioned = at(site.document, span);
                let writes_the_record = written_records.iter().any(|(name, record)| {
                    *name == mention.name
                        && record.source == mentioned.source
                        && mentioned.span.start() <= record.span.start()
                        && record.span.end() <= mentioned.span.end()
                });
                if writes_the_record {
                    continue;
                }
                let reads_by_name = matches!(
                    mention.access,
                    EnvironmentVariableAccess::Read
                        | EnvironmentVariableAccess::ReadWithEscapedSpelling
                );
                let resolves = Self::environment_scopes_of(&chains).iter().any(|scope| {
                    !self
                        .find_symbols(*scope, &mention.name, NameComparison::Exact)
                        .is_empty()
                });
                if !reads_by_name && !resolves {
                    continue;
                }
                let text = SymbolText {
                    location: at(site.document, span),
                    name: match mention.access {
                        EnvironmentVariableAccess::Read => {
                            verbatim(site.document, Some(span), &mention.name)
                        }
                        EnvironmentVariableAccess::ReadWithEscapedSpelling => {
                            NameText::WrittenOtherwise
                        }
                        EnvironmentVariableAccess::Set => NameText::AssignedByAScript,
                        EnvironmentVariableAccess::OtherForm => {
                            NameText::UsedByAScriptInAnotherForm
                        }
                    },
                };
                self.refer_to_environment_variable(
                    &chains,
                    &mention.name,
                    text,
                    EnvironmentLookup::ScriptVariable,
                );
            }
        }
    }

    fn text_in_expression(
        &self,
        place: &ExpressionPlace<'project>,
        name: &str,
        span: Span,
    ) -> Option<SymbolText> {
        let span = place.expression.source_span_of(span)?;
        Some(SymbolText {
            location: at(place.document, span),
            name: verbatim(place.document, Some(span), name),
        })
    }

    fn mark_output_scopes_of_candidates(
        &mut self,
        place: &ExpressionPlace<'project>,
        context: &str,
    ) {
        match context {
            "needs" | "jobs" => {
                let Some(workflow) = place.workflow() else {
                    return;
                };
                let candidates: Vec<&Job> = match place.job() {
                    Some(job) if context == "needs" => job
                        .needs
                        .iter()
                        .flat_map(|needs| &needs.job_ids)
                        .filter_map(|needed| place.document.job_named(&needed.value))
                        .collect(),
                    Some(_) | None => jobs_of(workflow).collect(),
                };
                for candidate in candidates {
                    let scope = self.scope_of_job_outputs(place.document, candidate);
                    if let Some(scope) = scope {
                        self.refer_to_names_of_expression(vec![scope], place.location());
                    }
                }
            }
            "steps" => {
                let Some(sequence) = place.sequence() else {
                    return;
                };
                let candidates: Vec<StepSite<'project>> = self
                    .step_sites
                    .iter()
                    .filter(|site| {
                        site.document.id() == place.document.id()
                            && same_sequence(site.owner, sequence)
                    })
                    .copied()
                    .collect();
                for site in candidates {
                    if let Some(scope) =
                        self.scope_of_step_outputs(site.document, site.owner, site.step)
                    {
                        self.refer_to_names_of_expression(vec![scope], place.location());
                    }
                }
            }
            _ => {}
        }
    }

    fn scope_of_job_outputs(
        &mut self,
        document: &ProjectDocument,
        job: &Job,
    ) -> Option<SymbolScope> {
        match &job.kind {
            JobKind::StepRunning(_) => Some(job_scope(document, SymbolKind::JobOutput, job)),
            JobKind::ReusableWorkflowCall(_) => match self.callee_workflow(document, job) {
                CalleeOfJob::NotACall => None,
                CalleeOfJob::Workflow(callee) => {
                    Some(file_scope(callee, SymbolKind::WorkflowOutput))
                }
                CalleeOfJob::Unresolved(uses) => {
                    let scope = unresolved_callee_scope(document, SymbolKind::WorkflowOutput, uses);
                    self.declare_unknown(
                        scope,
                        IncompleteAnalysis::UnresolvedCallee {
                            uses: at(document, uses),
                        },
                    );
                    Some(scope)
                }
            },
        }
    }

    fn scope_of_step_outputs(
        &mut self,
        document: &ProjectDocument,
        owner: StepSequenceOwner<'_>,
        step: &Step,
    ) -> Option<SymbolScope> {
        match &step.execution {
            StepExecution::RunScript(_) => {
                Some(step_scope(document, SymbolKind::StepOutput, owner, step))
            }
            StepExecution::UsesAction(_) => match self.callee_manifest(document, step) {
                CalleeOfStep::NotAUsesStep => None,
                CalleeOfStep::Manifest(manifest) => {
                    Some(file_scope(manifest, SymbolKind::ActionOutput))
                }
                CalleeOfStep::Unresolved(uses) => {
                    let scope = unresolved_callee_scope(document, SymbolKind::ActionOutput, uses);
                    self.declare_unknown(
                        scope,
                        IncompleteAnalysis::UnresolvedCallee {
                            uses: at(document, uses),
                        },
                    );
                    Some(scope)
                }
            },
            StepExecution::WaitForBackgroundSteps(_)
            | StepExecution::WaitForAllBackgroundSteps(_)
            | StepExecution::CancelBackgroundStep(_)
            | StepExecution::Ambiguous(_)
            | StepExecution::Undetermined => None,
        }
    }

    fn refer_from_expression(&mut self, place: &ExpressionPlace<'project>) {
        for chain in longest_context_chains(&place.expression.expression) {
            if place.context_is_available(&chain) {
                self.refer_from_chain(place, &chain);
            }
        }
    }

    fn classify_segment(
        &self,
        place: &ExpressionPlace<'project>,
        segment: Option<&Segment<'_>>,
    ) -> SegmentForm {
        match segment {
            None => SegmentForm::Absent,
            Some(Segment {
                name: SegmentName::Computed,
                ..
            }) => SegmentForm::Computed,
            Some(
                segment @ Segment {
                    name: SegmentName::Named { name, span },
                    ..
                },
            ) => match self.text_in_expression(place, name, *span) {
                Some(text) => SegmentForm::Name {
                    name: (*name).to_owned(),
                    text,
                    availability: place.availability(segment),
                },
                None => SegmentForm::Computed,
            },
        }
    }

    fn refer_to_name_of_context(
        &mut self,
        place: &ExpressionPlace<'project>,
        scopes: Vec<SymbolScope>,
        segments: &[Segment<'_>],
        comparison: NameComparison,
        bindings: Vec<Location>,
    ) -> bool {
        match self.classify_segment(place, segments.first()) {
            SegmentForm::Name {
                name,
                text,
                availability,
            } => {
                if availability == Availability::Missing {
                    self.refer(
                        scopes,
                        &name,
                        text,
                        comparison,
                        always(ResolutionOutcome::Unresolved),
                        bindings,
                    );
                    return false;
                }
                self.refer_in_order(scopes, &name, text, comparison, bindings)
            }
            SegmentForm::Absent | SegmentForm::Computed => {
                self.refer_to_names_of_expression(scopes, place.location());
                false
            }
        }
    }

    fn refer_to_outputs(
        &mut self,
        place: &ExpressionPlace<'project>,
        after_the_owner: &[Segment<'_>],
        outputs: SymbolScope,
        bindings: Vec<Location>,
    ) {
        let segment = match after_the_owner.first() {
            Some(Segment {
                name: SegmentName::Named { name, .. },
                ..
            }) => *name,
            None
            | Some(Segment {
                name: SegmentName::Computed,
                ..
            }) => {
                self.refer_to_names_of_expression(vec![outputs], place.location());
                return;
            }
        };
        if !segment.eq_ignore_ascii_case("outputs") {
            return;
        }
        self.refer_to_name_of_context(
            place,
            vec![outputs],
            &after_the_owner[1..],
            NameComparison::IgnoringCase,
            bindings,
        );
    }

    fn refer_from_chain(&mut self, place: &ExpressionPlace<'project>, chain: &ContextChain<'_>) {
        let document = place.document;
        let segments = chain.segments.as_slice();
        match chain.context.as_str() {
            "needs" | "jobs" => {
                if place.workflow().is_none() {
                    return;
                }
                let jobs = file_scope(document, SymbolKind::Job);
                let SegmentForm::Name { name, text, .. } =
                    self.classify_segment(place, segments.first())
                else {
                    self.refer_to_names_of_expression(vec![jobs], place.location());
                    self.mark_output_scopes_of_candidates(place, &chain.context);
                    return;
                };
                let declared = self.refer_to_name_of_context(
                    place,
                    vec![jobs],
                    segments,
                    NameComparison::IgnoringCase,
                    Vec::new(),
                );
                let Some(needed) = declared.then(|| document.job_named(&name)).flatten() else {
                    return;
                };
                let Some(outputs) = self.scope_of_job_outputs(document, needed) else {
                    return;
                };
                if matches!(segments.get(1..), Some([only]) if matches!(only.name, SegmentName::Named { name, .. } if name.eq_ignore_ascii_case("outputs")))
                {
                    self.refer_to_names_of_expression(vec![outputs], place.location());
                }
                let bindings = [Some(text.location), Some(at(document, needed.id.span))]
                    .into_iter()
                    .chain([uses_text_of_job(needed).map(|span| at(document, span))])
                    .flatten()
                    .collect();
                self.refer_to_outputs(place, &segments[1..], outputs, bindings);
            }
            "steps" => {
                let Some(sequence) = place.sequence() else {
                    return;
                };
                let steps = steps_scope(document, sequence);
                let SegmentForm::Name {
                    name,
                    text,
                    availability,
                } = self.classify_segment(place, segments.first())
                else {
                    self.refer_to_names_of_expression(vec![steps], place.location());
                    self.mark_output_scopes_of_candidates(place, &chain.context);
                    return;
                };
                let visible: Vec<&Step> = match place.owner {
                    ExpressionOwner::Step(site) => document
                        .earlier_steps_with_id(site.owner, site.position, &name)
                        .collect(),
                    ExpressionOwner::Job { .. } | ExpressionOwner::ActionManifest { .. } => {
                        document
                            .steps_of_sequence_with_id(sequence, &name)
                            .collect()
                    }
                    ExpressionOwner::Workflow { .. } => Vec::new(),
                };
                let target = (availability != Availability::Missing)
                    .then(|| visible.last())
                    .flatten()
                    .and_then(|step| step.id.as_ref())
                    .map(|id| self.find_symbols(steps, &id.value, NameComparison::IgnoringCase))
                    .unwrap_or_default();
                let declared = !target.is_empty();
                self.refer(
                    vec![steps],
                    &name,
                    text,
                    NameComparison::IgnoringCase,
                    always(declared_or_unresolved(target)),
                    Vec::new(),
                );
                let ([step], true) = (visible.as_slice(), declared) else {
                    return;
                };
                let step = *step;
                let Some(outputs) = self.scope_of_step_outputs(document, sequence, step) else {
                    return;
                };
                if matches!(segments.get(1..), Some([only]) if matches!(only.name, SegmentName::Named { name, .. } if name.eq_ignore_ascii_case("outputs")))
                {
                    self.refer_to_names_of_expression(vec![outputs], place.location());
                }
                let bindings = [Some(text.location)]
                    .into_iter()
                    .chain([step.id.as_ref().map(|id| at(document, id.span))])
                    .chain([uses_text_of_step(step).map(|span| at(document, span))])
                    .flatten()
                    .collect();
                self.refer_to_outputs(place, &segments[1..], outputs, bindings);
            }
            "inputs" => {
                let scopes = if place.workflow().is_some() {
                    vec![
                        file_scope(document, SymbolKind::WorkflowCallInput),
                        file_scope(document, SymbolKind::WorkflowDispatchInput),
                    ]
                } else {
                    vec![file_scope(document, SymbolKind::ActionInput)]
                };
                self.refer_to_every_scope(place, scopes, segments);
            }
            "github" => {
                if place.workflow().is_none() {
                    return;
                }
                let inputs = file_scope(document, SymbolKind::WorkflowDispatchInput);
                match match_path(segments, &["event", "inputs"]) {
                    PathMatch::Inside(rest) => self.refer_to_every_scope(place, vec![inputs], rest),
                    PathMatch::Whole => {
                        self.refer_to_names_of_expression(vec![inputs], place.location())
                    }
                    PathMatch::Elsewhere => {}
                }
            }
            "secrets" => {
                if place.workflow().is_none() {
                    return;
                }
                self.refer_to_name_of_context(
                    place,
                    vec![file_scope(document, SymbolKind::WorkflowSecret)],
                    segments,
                    NameComparison::IgnoringCase,
                    Vec::new(),
                );
            }
            "matrix" => {
                if let Some(job) = place.job() {
                    self.refer_to_name_of_context(
                        place,
                        vec![job_scope(document, SymbolKind::MatrixKey, job)],
                        segments,
                        NameComparison::IgnoringCase,
                        Vec::new(),
                    );
                }
            }
            "env" => {
                let chains = self.environment_chains(&ExpressionPlaceOwner::of(place));
                if chains.iter().all(|chain| chain.layers.is_empty()) {
                    return;
                }
                match self.classify_segment(place, segments.first()) {
                    SegmentForm::Name {
                        name,
                        text,
                        availability: Availability::Missing,
                    } => self.refer(
                        Self::environment_scopes_of(&chains),
                        &name,
                        text,
                        NameComparison::IgnoringCase,
                        always(ResolutionOutcome::Unresolved),
                        Vec::new(),
                    ),
                    SegmentForm::Name { name, text, .. } => self.refer_to_environment_variable(
                        &chains,
                        &name,
                        text,
                        EnvironmentLookup::EnvContext,
                    ),
                    SegmentForm::Absent | SegmentForm::Computed => self
                        .refer_to_unknown_environment(
                            &chains,
                            IncompleteAnalysis::Expression {
                                expression: place.location(),
                            },
                        ),
                }
            }
            "job" => {
                let Some(job) = place.job() else {
                    return;
                };
                let services = job_scope(document, SymbolKind::ServiceContainer, job);
                match match_path(segments, &["services"]) {
                    PathMatch::Inside(rest) => {
                        self.refer_to_name_of_context(
                            place,
                            vec![services],
                            rest,
                            NameComparison::IgnoringCase,
                            Vec::new(),
                        );
                    }
                    PathMatch::Whole => {
                        self.refer_to_names_of_expression(vec![services], place.location())
                    }
                    PathMatch::Elsewhere => {}
                }
            }
            _ => {}
        }
    }

    fn refer_to_every_scope(
        &mut self,
        place: &ExpressionPlace<'project>,
        scopes: Vec<SymbolScope>,
        segments: &[Segment<'_>],
    ) {
        match self.classify_segment(place, segments.first()) {
            SegmentForm::Name {
                name,
                text,
                availability,
            } => {
                if availability == Availability::Missing {
                    self.refer(
                        scopes,
                        &name,
                        text,
                        NameComparison::IgnoringCase,
                        always(ResolutionOutcome::Unresolved),
                        Vec::new(),
                    );
                } else {
                    self.refer_to_all(scopes, &name, text, Vec::new());
                }
            }
            SegmentForm::Absent | SegmentForm::Computed => {
                self.refer_to_names_of_expression(scopes, place.location());
            }
        }
    }
}

enum PathMatch<'segments, 'expression> {
    Inside(&'segments [Segment<'expression>]),
    Whole,
    Elsewhere,
}

fn match_path<'segments, 'expression>(
    segments: &'segments [Segment<'expression>],
    path: &[&str],
) -> PathMatch<'segments, 'expression> {
    for (index, expected) in path.iter().enumerate() {
        match segments.get(index).map(|segment| segment.name) {
            None | Some(SegmentName::Computed) => return PathMatch::Whole,
            Some(SegmentName::Named { name, .. }) if name.eq_ignore_ascii_case(expected) => {}
            Some(SegmentName::Named { .. }) => return PathMatch::Elsewhere,
        }
    }
    PathMatch::Inside(&segments[path.len()..])
}

enum CalleeOfJob<'project> {
    NotACall,
    Workflow(&'project ProjectDocument),
    Unresolved(Span),
}

enum CalleeOfStep<'project> {
    NotAUsesStep,
    Manifest(&'project ProjectDocument),
    Unresolved(Span),
}

enum SegmentForm {
    Absent,
    Computed,
    Name {
        name: String,
        text: SymbolText,
        availability: Availability,
    },
}

enum ExpressionPlaceOwner<'project> {
    Workflow {
        document: &'project ProjectDocument,
        sees_its_own_environment: bool,
    },
    Job {
        document: &'project ProjectDocument,
        job: &'project Job,
        sees_its_own_environment: bool,
    },
    Step {
        site: StepSite<'project>,
        sees_its_own_environment: bool,
    },
    ActionManifest,
}

impl<'project> ExpressionPlaceOwner<'project> {
    fn of(place: &ExpressionPlace<'project>) -> Self {
        match place.owner {
            ExpressionOwner::Workflow { .. } => Self::Workflow {
                document: place.document,
                sees_its_own_environment: place.site
                    != ExpressionSite::WorkflowEnvironmentVariables,
            },
            ExpressionOwner::Job { job, .. } => Self::Job {
                document: place.document,
                job,
                sees_its_own_environment: place.site != ExpressionSite::JobEnvironmentVariables,
            },
            ExpressionOwner::Step(site) => Self::Step {
                site,
                sees_its_own_environment: !matches!(
                    place.site,
                    ExpressionSite::JobStepEnvironmentVariables
                        | ExpressionSite::CompositeStepEnvironmentVariables
                ),
            },
            ExpressionOwner::ActionManifest { .. } => Self::ActionManifest,
        }
    }
}

pub(super) fn read_symbols(project: &Project) -> SymbolTable {
    let graph = CallGraphAndTypedExpressions::new(project);
    let call_graph = graph.call_graph();
    let mut reading = Reading {
        project,
        call_graph,
        step_sites: call_graph.step_sites(),
        table: SymbolTable::default(),
        symbols_by_name: HashMap::new(),
        symbols_by_folded_name: HashMap::new(),
        references_by_place: HashMap::new(),
        script_readings: HashMap::new(),
    };
    reading.declare_workflow_names();
    for document in project.documents() {
        if let Some(workflow) = document.workflow() {
            reading.declare_workflow(document, workflow);
        }
        if let Some(manifest) = document.action_manifest() {
            reading.declare_action_manifest(document, manifest);
        }
    }
    let step_sites = reading.step_sites.clone();
    for site in &step_sites {
        reading.declare_step(site);
    }
    for document in project.documents() {
        if let Some(workflow) = document.workflow() {
            reading.refer_to_needed_jobs(document, workflow);
            reading.refer_from_called_workflows(document, workflow);
            reading.refer_to_workflow_names(document, workflow);
        }
    }
    for site in &step_sites {
        reading.refer_to_waited_steps(site);
        reading.refer_from_uses_step(site);
        reading.refer_from_script(site);
    }
    for occurrence in graph.expressions().expression_occurrences() {
        reading.refer_from_expression(&ExpressionPlace {
            document: occurrence.document,
            owner: occurrence.owner,
            site: occurrence.site,
            expression: occurrence.expression,
            analysis: match &occurrence.meaning {
                ExpressionMeaning::Analyzed(analysis) => Some(analysis),
                ExpressionMeaning::NotAnalyzedBecauseOfSyntaxErrors => None,
            },
        });
    }
    reading.table
}
