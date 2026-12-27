use std::ops::Range;

use actionlint_actions_expressions::syntax::Expression;
use actionlint_actions_expressions::syntax::ExpressionKind;
use actionlint_analysis::scripts::RunnerFile;
use actionlint_analysis::scripts::RunnerFileWriteMode;
use actionlint_analysis::scripts::ScriptReaderChoice;
use actionlint_analysis::scripts::ScriptReaderLanguage;
use actionlint_analysis::scripts::WrittenText;
use actionlint_analysis::scripts::distinct_script_reader_choices;
use actionlint_analysis::scripts::read_script;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::Span;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::DocumentOrigin;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectCallGraph;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::StepSite;
use actionlint_project_model::UsesCaller;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::UsesSite;
use actionlint_project_model::UsesSiteId;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_project_model::typed_expressions::ExpressionOwner;
use actionlint_project_model::workflow_call_configuration;
use actionlint_workflow_documents::model::ActionManifest;
use actionlint_workflow_documents::model::CalledWorkflowSecrets;
use actionlint_workflow_documents::model::Condition;
use actionlint_workflow_documents::model::EmbeddedExpression;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMapping;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model::TextWithSourceMap;
use actionlint_workflow_documents::model::TriggerConfiguration;
use actionlint_workflow_documents::model::TriggerEvent;
use actionlint_workflow_documents::model::TriggerEventName;
use actionlint_workflow_documents::model::Workflow;
use actionlint_workflow_documents::model::WorkflowDispatchInputs;

use crate::editor_features::callee_hover::with_keys_of_the_caller;
use crate::editor_features::environment_variable_rename::environment_variable_links;

/// A `with` key finds its declaration through the `uses` value of its step, which the link names
/// as one of its bindings. A change to the text of any binding withholds the link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DescribedLink {
    pub reference: Location,
    pub declaration: Location,
    pub bindings: Vec<Location>,
}

struct LinkCollector {
    links: Vec<DescribedLink>,
}

impl LinkCollector {
    fn link(&mut self, reference: Location, declaration: Location) {
        self.push(DescribedLink {
            reference,
            declaration,
            bindings: Vec::new(),
        });
    }

    fn link_all(&mut self, reference: Location, declarations: impl IntoIterator<Item = Location>) {
        for declaration in declarations {
            self.link(reference, declaration);
        }
    }

    fn link_all_through(
        &mut self,
        reference: Location,
        declarations: impl IntoIterator<Item = Location>,
        bindings: &[Location],
    ) {
        for declaration in declarations {
            self.push(DescribedLink {
                reference,
                declaration,
                bindings: bindings.to_vec(),
            });
        }
    }

    fn push(&mut self, link: DescribedLink) {
        if !self.links.contains(&link) {
            self.links.push(link);
        }
    }
}

fn at(source: SourceId, span: Span) -> Location {
    Location { source, span }
}

fn start_of(source: SourceId) -> Location {
    at(source, Span::empty_at(ByteOffset::new(0)))
}

fn named_keys<V>(mapping: &TemplatedMapping<V>) -> impl Iterator<Item = (&str, Span)> {
    mapping.entries.iter().filter_map(|entry| match entry {
        TemplatedMappingEntry::Named { name, .. } => Some((name.value.as_str(), name.span)),
        TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => None,
    })
}

fn string_literal_read(index: &Expression) -> Option<(String, Span)> {
    let index = index.without_enclosing_parentheses();
    let ExpressionKind::StringLiteral(name) = &index.kind else {
        return None;
    };
    let inner = Span::new(
        ByteOffset::new(index.span.start().to_u32() + 1),
        ByteOffset::new(index.span.end().to_u32().saturating_sub(1)),
    )?;
    Some((name.clone(), inner))
}

pub(crate) fn context_chain(expression: &Expression) -> Option<(String, Vec<(String, Span)>)> {
    match &expression.kind {
        ExpressionKind::ContextAccess(identifier) => {
            Some((identifier.case_insensitive_name(), Vec::new()))
        }
        ExpressionKind::PropertyDereference { receiver, property } => {
            let (context, mut segments) = context_chain(receiver)?;
            segments.push((property.spelling.clone(), property.span));
            Some((context, segments))
        }
        ExpressionKind::IndexAccess { operand, index } => {
            let (context, mut segments) = context_chain(operand)?;
            segments.push(string_literal_read(index)?);
            Some((context, segments))
        }
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
        ExpressionKind::Grouping { inner } => context_chain(inner),
    }
}

fn jobs_of(workflow: &Workflow) -> impl Iterator<Item = &Job> {
    workflow.jobs.iter().flat_map(|jobs| &jobs.jobs)
}

pub(crate) fn job_named<'model>(workflow: &'model Workflow, name: &str) -> Option<&'model Job> {
    jobs_of(workflow).find(|job| job.id.value.eq_ignore_ascii_case(name))
}

fn workflow_call_input_declarations(workflow: &Workflow, name: &str) -> Vec<Span> {
    workflow_call_configuration(workflow)
        .and_then(|trigger| trigger.configuration)
        .and_then(|configuration| configuration.inputs.as_ref())
        .into_iter()
        .flat_map(|section| &section.declarations)
        .filter(|input| input.name.value.eq_ignore_ascii_case(name))
        .map(|input| input.name.span)
        .collect()
}

fn input_declarations(workflow: &Workflow, name: &str) -> Vec<Span> {
    let call = workflow_call_input_declarations(workflow, name).into_iter();
    let dispatch = workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
        .filter_map(|trigger| match &trigger.configuration {
            TriggerConfiguration::WorkflowDispatch(configuration) => configuration.inputs.as_ref(),
            TriggerConfiguration::Unconfigured
            | TriggerConfiguration::Unreadable
            | TriggerConfiguration::Webhook(_)
            | TriggerConfiguration::Schedule(_)
            | TriggerConfiguration::WorkflowCall(_)
            | TriggerConfiguration::RepositoryDispatch(_) => None,
        })
        .flat_map(|entry| match &entry.inputs {
            WorkflowDispatchInputs::Declared(section) => section.declarations.as_slice(),
            WorkflowDispatchInputs::Null { .. } => &[],
        })
        .filter(|input| input.name.value.eq_ignore_ascii_case(name))
        .map(|input| input.name.span);
    call.chain(dispatch).collect()
}

fn secret_declarations(workflow: &Workflow, name: &str) -> Vec<Span> {
    workflow_call_configuration(workflow)
        .and_then(|trigger| trigger.configuration)
        .and_then(|configuration| configuration.secrets.as_ref())
        .into_iter()
        .flat_map(|section| &section.declarations)
        .filter(|secret| secret.name.value.eq_ignore_ascii_case(name))
        .map(|secret| secret.name.span)
        .collect()
}

fn workflow_output_declarations(workflow: &Workflow, name: &str) -> Vec<Span> {
    workflow_call_configuration(workflow)
        .and_then(|trigger| trigger.configuration)
        .and_then(|configuration| configuration.outputs.as_ref())
        .into_iter()
        .flat_map(|section| &section.declarations)
        .filter(|output| output.name.value.eq_ignore_ascii_case(name))
        .map(|output| output.name.span)
        .collect()
}

fn action_input_declarations(manifest: &ActionManifest, name: &str) -> Vec<Span> {
    manifest
        .inputs
        .iter()
        .flat_map(|section| &section.declarations)
        .filter(|input| input.id.value.eq_ignore_ascii_case(name))
        .map(|input| input.id.span)
        .collect()
}

fn matrix_key_declarations(job: &Job, name: &str) -> Vec<Span> {
    let Some(Templated::Literal(strategy)) = &job.strategy else {
        return Vec::new();
    };
    let Some(Templated::Literal(matrix)) = &strategy.value.matrix else {
        return Vec::new();
    };
    let axes = matrix.value.axes.iter().filter_map(|entry| match entry {
        TemplatedMappingEntry::Named { name: key, .. } => Some((key.value.as_str(), key.span)),
        TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => None,
    });
    let include = matrix
        .value
        .include
        .iter()
        .filter_map(|include| match include {
            Templated::Literal(combinations) => Some(&combinations.value),
            Templated::SingleExpression(_) | Templated::Interpolated(_) => None,
        })
        .flatten()
        .filter_map(|combination| match combination {
            Templated::Literal(combination) => Some(&combination.value),
            Templated::SingleExpression(_) | Templated::Interpolated(_) => None,
        })
        .flatten()
        .filter_map(|entry| match entry {
            TemplatedMappingEntry::Named { name: key, .. } => Some((key.value.as_str(), key.span)),
            TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
                None
            }
        });
    axes.chain(include)
        .filter(|(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, span)| span)
        .collect()
}

fn job_output_declarations(job: &Job, name: &str) -> Vec<Span> {
    match &job.kind {
        JobKind::StepRunning(step_running) => step_running
            .outputs
            .iter()
            .flat_map(named_keys)
            .filter(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, span)| span)
            .collect(),
        JobKind::ReusableWorkflowCall(_) => Vec::new(),
    }
}

fn same_sequence(left: StepSequenceOwner<'_>, right: StepSequenceOwner<'_>) -> bool {
    match (left, right) {
        (StepSequenceOwner::Job { job: left, .. }, StepSequenceOwner::Job { job: right, .. }) => {
            left.span == right.span
        }
        (
            StepSequenceOwner::CompositeAction { manifest: left },
            StepSequenceOwner::CompositeAction { manifest: right },
        ) => left.span == right.span,
        (StepSequenceOwner::Job { .. }, StepSequenceOwner::CompositeAction { .. })
        | (StepSequenceOwner::CompositeAction { .. }, StepSequenceOwner::Job { .. }) => false,
    }
}

fn byte_span(range: &Range<usize>) -> Option<Span> {
    Span::new(
        ByteOffset::from_usize(range.start)?,
        ByteOffset::from_usize(range.end)?,
    )
}

fn output_write_spans<'project>(
    call_graph: &ProjectCallGraph<'project>,
    site: &StepSite<'project>,
    name: &str,
) -> Vec<Span> {
    let StepExecution::RunScript(run) = &site.step.execution else {
        return Vec::new();
    };
    let Some(script) = &run.script_text else {
        return Vec::new();
    };
    let possible_shells = call_graph.possible_shells_of_step(site);
    let mut spans = Vec::new();
    for choice in distinct_script_reader_choices(&possible_shells, &CustomShells::default()) {
        if let ScriptReaderChoice::ReadsTheScriptAs(language) = choice {
            for span in output_write_spans_in(script, language, name) {
                if !spans.contains(&span) {
                    spans.push(span);
                }
            }
        }
    }
    spans
}

fn output_write_spans_in(
    script: &TextWithSourceMap,
    language: ScriptReaderLanguage,
    name: &str,
) -> Vec<Span> {
    let mut record_stream = OutputRecordStream::default();
    let mut records = Vec::new();
    for write in read_script(&script.text, language)
        .runner_file_writes
        .into_iter()
        .filter(|write| write.file == RunnerFile::Output)
    {
        if write.mode == RunnerFileWriteMode::Truncate {
            record_stream = OutputRecordStream::default();
            records.clear();
        }
        match &write.text {
            WrittenText::Literal(text) => {
                records
                    .extend(record_stream.records_started_in(text, &write.destination_byte_range));
            }
            WrittenText::Unknown => {
                records.extend(record_stream.unterminated_record());
                record_stream = OutputRecordStream::default();
            }
        }
    }
    records.extend(record_stream.unterminated_record());
    records
        .into_iter()
        .filter(|(written_name, _)| written_name.eq_ignore_ascii_case(name))
        .filter_map(|(written_name, destination)| {
            let written_range = name_in_script(&script.text, &written_name, destination.start)
                .unwrap_or(destination);
            script.source_map.source_span_of(byte_span(&written_range)?)
        })
        .collect()
}

/// The runner reads `GITHUB_OUTPUT` as one stream of records: `name=value` on one line, or
/// `name<<DELIMITER` followed by value lines up to the delimiter line. A write can end a line
/// that an earlier write started, and a value line can look like a record.
///
/// - [`FileCommandManager.cs`][file-command-manager]
///
/// [file-command-manager]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/FileCommandManager.cs
#[derive(Default)]
struct OutputRecordStream {
    open_line: String,
    open_line_destination: Option<Range<usize>>,
    open_delimiter: Option<String>,
}

impl OutputRecordStream {
    /// The names of the records whose lines end in `text`, with the destination of the write
    /// that started each line.
    fn records_started_in(
        &mut self,
        text: &str,
        destination: &Range<usize>,
    ) -> Vec<(String, Range<usize>)> {
        let mut records = Vec::new();
        let mut rest = text;
        while let Some(line_break) = rest.find('\n') {
            self.continue_line(&rest[..line_break], destination);
            records.extend(self.end_line());
            rest = &rest[line_break + 1..];
        }
        if !rest.is_empty() {
            self.continue_line(rest, destination);
        }
        records
    }

    /// The runner reads a last line without a line break as a record too.
    fn unterminated_record(&mut self) -> Option<(String, Range<usize>)> {
        if self.open_line.is_empty() {
            return None;
        }
        self.end_line()
    }

    fn continue_line(&mut self, text: &str, destination: &Range<usize>) {
        if self.open_line_destination.is_none() {
            self.open_line_destination = Some(destination.clone());
        }
        self.open_line.push_str(text);
    }

    fn end_line(&mut self) -> Option<(String, Range<usize>)> {
        let line = std::mem::take(&mut self.open_line);
        let destination = self.open_line_destination.take()?;
        let line = line.strip_suffix('\r').unwrap_or(&line);
        if let Some(delimiter) = &self.open_delimiter {
            if line == delimiter {
                self.open_delimiter = None;
            }
            return None;
        }
        if let Some((name, delimiter)) = line.split_once("<<")
            && !name.contains('=')
        {
            self.open_delimiter = Some(delimiter.to_owned());
            return Some((name.trim().to_owned(), destination));
        }
        let (name, _) = line.split_once('=')?;
        Some((name.trim().to_owned(), destination))
    }
}

/// The name of a record on the line of the write's destination.
fn name_in_script(script: &str, name: &str, near: usize) -> Option<Range<usize>> {
    let line_start = script[..near]
        .rfind('\n')
        .map_or(0, |line_break| line_break + 1);
    let line_end = script[near..]
        .find('\n')
        .map_or(script.len(), |line_break| near + line_break);
    script[line_start..line_end]
        .match_indices(name)
        .map(|(start, _)| line_start + start..line_start + start + name.len())
        .filter(|range| {
            let before = script[..range.start].chars().next_back();
            let after = &script[range.end..];
            !before.is_some_and(|character| {
                character.is_alphanumeric() || character == '_' || character == '-'
            }) && (after.starts_with('=') || after.starts_with("<<"))
        })
        .min_by_key(|range| range.start.abs_diff(near))
}

struct ExpressionScope<'project> {
    document: &'project ProjectDocument,
    owner: ExpressionOwner<'project>,
}

impl<'project> ExpressionScope<'project> {
    fn workflow(&self) -> Option<&'project Workflow> {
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

    fn job(&self) -> Option<&'project Job> {
        match self.owner {
            ExpressionOwner::Job { job, .. } => Some(job),
            ExpressionOwner::Step(site) => match site.owner {
                StepSequenceOwner::Job { job, .. } => Some(job),
                StepSequenceOwner::CompositeAction { .. } => None,
            },
            ExpressionOwner::Workflow { .. } | ExpressionOwner::ActionManifest { .. } => None,
        }
    }

    fn manifest(&self) -> Option<&'project ActionManifest> {
        match self.owner {
            ExpressionOwner::ActionManifest { manifest } => Some(manifest),
            ExpressionOwner::Step(site) => match site.owner {
                StepSequenceOwner::CompositeAction { manifest } => Some(manifest),
                StepSequenceOwner::Job { .. } => None,
            },
            ExpressionOwner::Workflow { .. } | ExpressionOwner::Job { .. } => None,
        }
    }

    fn step_sequence(&self) -> Option<StepSequenceOwner<'project>> {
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

struct NavigationIndex<'project> {
    project: &'project Project,
    graph: &'project CallGraphAndTypedExpressions<'project>,
    collector: LinkCollector,
}

impl<'project> NavigationIndex<'project> {
    fn steps_with_id(
        &self,
        scope: &ExpressionScope<'project>,
        id: &str,
    ) -> Vec<StepSite<'project>> {
        let Some(sequence) = scope.step_sequence() else {
            return Vec::new();
        };
        self.graph
            .call_graph()
            .step_sites()
            .into_iter()
            .filter(|site| site.document.id() == scope.document.id())
            .filter(|site| same_sequence(site.owner, sequence))
            .filter(|site| {
                site.step
                    .id
                    .as_ref()
                    .is_some_and(|step_id| step_id.value.eq_ignore_ascii_case(id))
            })
            .collect()
    }

    fn called_workflow_document(
        &self,
        document: &ProjectDocument,
        job: &Job,
    ) -> Option<&'project ProjectDocument> {
        let JobKind::ReusableWorkflowCall(call) = &job.kind else {
            return None;
        };
        let uses = call.uses.as_ref()?;
        let Some(UsesResolution::ReusableWorkflow(callee)) = self
            .project
            .uses_resolution(UsesSiteId::job(document.id(), uses))
        else {
            return None;
        };
        self.project.document(callee)
    }

    fn add_context_chain(
        &mut self,
        scope: &ExpressionScope<'project>,
        context: &str,
        segments: &[(Location, String)],
    ) {
        let source = scope.document.source().id();
        let here = |spans: Vec<Span>| spans.into_iter().map(move |span| at(source, span));
        match (context, segments) {
            ("needs" | "jobs", [(reference, job_name)]) => {
                if let Some(job) = scope
                    .workflow()
                    .and_then(|workflow| job_named(workflow, job_name))
                {
                    self.collector.link(*reference, at(source, job.id.span));
                }
            }
            ("needs" | "jobs", [(job_reference, job_name), (_, outputs), (reference, output)])
                if outputs.eq_ignore_ascii_case("outputs") =>
            {
                let Some(job) = scope
                    .workflow()
                    .and_then(|workflow| job_named(workflow, job_name))
                else {
                    return;
                };
                self.collector.link_all_through(
                    *reference,
                    here(job_output_declarations(job, output)),
                    &[*job_reference, at(source, job.id.span)],
                );
                if let Some(callee) = self.called_workflow_document(scope.document, job)
                    && let Some(callee_workflow) = callee.workflow()
                    && let JobKind::ReusableWorkflowCall(call) = &job.kind
                    && let Some(uses) = &call.uses
                {
                    let callee_source = callee.source().id();
                    self.collector.link_all_through(
                        *reference,
                        workflow_output_declarations(callee_workflow, output)
                            .into_iter()
                            .map(|span| at(callee_source, span)),
                        &[
                            *job_reference,
                            at(source, job.id.span),
                            at(source, uses.text.span),
                        ],
                    );
                }
            }
            ("steps", [(reference, step_id)]) => {
                let steps = self.steps_with_id(scope, step_id);
                for site in steps {
                    if let Some(id) = &site.step.id {
                        self.collector.link(*reference, at(source, id.span));
                    }
                }
            }
            ("steps", [(step_reference, step_id), (_, outputs), (reference, output)])
                if outputs.eq_ignore_ascii_case("outputs") =>
            {
                for site in self.steps_with_id(scope, step_id) {
                    let writes = output_write_spans(self.graph.call_graph(), &site, output);
                    if writes.is_empty() {
                        if let Some(id) = &site.step.id {
                            self.collector.link_all_through(
                                *reference,
                                [at(source, id.span)],
                                &[*step_reference],
                            );
                        }
                    } else {
                        let mut bindings = vec![*step_reference];
                        bindings.extend(site.step.id.as_ref().map(|id| at(source, id.span)));
                        self.collector
                            .link_all_through(*reference, here(writes), &bindings);
                    }
                }
            }
            ("inputs", [(reference, name)]) => {
                if let Some(manifest) = scope.manifest() {
                    self.collector
                        .link_all(*reference, here(action_input_declarations(manifest, name)));
                } else if let Some(workflow) = scope.workflow() {
                    self.collector
                        .link_all(*reference, here(input_declarations(workflow, name)));
                }
            }
            ("secrets", [(reference, name)]) => {
                if let Some(workflow) = scope.workflow() {
                    self.collector
                        .link_all(*reference, here(secret_declarations(workflow, name)));
                }
            }
            ("matrix", [(reference, key)]) => {
                if let Some(job) = scope.job() {
                    self.collector
                        .link_all(*reference, here(matrix_key_declarations(job, key)));
                }
            }
            _ => {}
        }
    }

    fn add_expression(&mut self, scope: &ExpressionScope<'project>, embedded: &EmbeddedExpression) {
        let source = scope.document.source().id();
        for expression in embedded.expression.self_and_descendants_in_preorder() {
            let Some((context, segments)) = context_chain(expression) else {
                continue;
            };
            let Some(placed) = segments
                .into_iter()
                .map(|(name, span)| {
                    embedded
                        .source_span_of(span)
                        .map(|span| (at(source, span), name))
                })
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            self.add_context_chain(scope, &context, &placed);
        }
    }

    fn add_expressions(&mut self) {
        let graph = self.graph;
        for occurrence in graph.expressions().expression_occurrences() {
            if occurrence.document.origin() != DocumentOrigin::ProjectFile {
                continue;
            }
            let scope = ExpressionScope {
                document: occurrence.document,
                owner: occurrence.owner,
            };
            self.add_expression(&scope, occurrence.expression);
        }
        for occurrence in graph.expressions().condition_occurrences() {
            if occurrence.document.origin() != DocumentOrigin::ProjectFile {
                continue;
            }
            let Condition::Implicit(expression) = occurrence.condition else {
                continue;
            };
            let scope = ExpressionScope {
                document: occurrence.document,
                owner: occurrence.owner,
            };
            self.add_expression(&scope, expression);
        }
    }

    fn add_needs(&mut self, document: &ProjectDocument) {
        let Some(workflow) = document.workflow() else {
            return;
        };
        let source = document.source().id();
        for job in jobs_of(workflow) {
            for needed in job.needs.iter().flat_map(|needs| &needs.job_ids) {
                if let Some(declaring) = job_named(workflow, &needed.value) {
                    self.collector
                        .link(at(source, needed.span), at(source, declaring.id.span));
                }
            }
        }
    }

    fn add_environment_variables(&mut self, document: &'project ProjectDocument) {
        let source = document.source().id();
        for (reference, declarations) in environment_variable_links(document, self.graph) {
            self.collector.link_all(
                at(source, reference),
                declarations.into_iter().map(|span| at(source, span)),
            );
        }
    }

    fn callee_declaration(&self, site: &UsesSite<'_>) -> Option<Location> {
        match self.project.uses_resolution(site.id)? {
            UsesResolution::Action(action) => match &self.project.action(action)?.declaration {
                ActionDeclaration::ManifestFile { manifest } => {
                    Some(start_of(self.project.document(*manifest)?.source().id()))
                }
                ActionDeclaration::DockerfileWithoutManifest { dockerfile } => {
                    Some(start_of(*dockerfile))
                }
                ActionDeclaration::ContainerImageInUses { .. } => None,
            },
            UsesResolution::ReusableWorkflow(callee) => {
                let document = self.project.document(callee)?;
                let trigger_span = document
                    .workflow()?
                    .triggers
                    .iter()
                    .flat_map(|triggers| &triggers.triggers)
                    .find(|trigger| {
                        trigger.event.value == TriggerEventName::Known(TriggerEvent::WorkflowCall)
                    })
                    .map(|trigger| trigger.event.span);
                Some(trigger_span.map_or_else(
                    || start_of(document.source().id()),
                    |span| at(document.source().id(), span),
                ))
            }
            UsesResolution::LocalWorkflowFileMissing | UsesResolution::DependsOnCallerCheckout => {
                None
            }
        }
    }

    fn callee_input_declarations(&self, site: &UsesSite<'_>, key: &str) -> Vec<Location> {
        match self.project.uses_resolution(site.id) {
            Some(UsesResolution::Action(action)) => {
                let Some(action) = self.project.action(action) else {
                    return Vec::new();
                };
                let ActionDeclaration::ManifestFile { manifest } = &action.declaration else {
                    return Vec::new();
                };
                let Some(document) = self.project.document(*manifest) else {
                    return Vec::new();
                };
                let Some(manifest) = document.action_manifest() else {
                    return Vec::new();
                };
                action_input_declarations(manifest, key)
                    .into_iter()
                    .map(|span| at(document.source().id(), span))
                    .collect()
            }
            Some(UsesResolution::ReusableWorkflow(callee)) => {
                let Some(document) = self.project.document(callee) else {
                    return Vec::new();
                };
                let Some(workflow) = document.workflow() else {
                    return Vec::new();
                };
                workflow_call_input_declarations(workflow, key)
                    .into_iter()
                    .map(|span| at(document.source().id(), span))
                    .collect()
            }
            Some(
                UsesResolution::LocalWorkflowFileMissing | UsesResolution::DependsOnCallerCheckout,
            )
            | None => Vec::new(),
        }
    }

    fn add_uses_sites(&mut self, document: &ProjectDocument) {
        let source = document.source().id();
        for site in self
            .project
            .uses_sites()
            .into_iter()
            .filter(|site| site.id.document == document.id())
            .filter(|site| site.specification.alias_use_span.is_none())
        {
            if let Some(declaration) = self.callee_declaration(&site) {
                self.collector
                    .link(at(source, site.specification.text.span), declaration);
            }
            for (key, span) in with_keys_of_the_caller(document, site.caller) {
                let declarations = self.callee_input_declarations(&site, key);
                self.collector.link_all_through(
                    at(source, span),
                    declarations,
                    &[at(source, site.specification.text.span)],
                );
            }
            if let UsesCaller::Job(_) = site.caller {
                self.add_called_workflow_secrets(document, &site);
            }
        }
    }

    fn add_called_workflow_secrets(&mut self, document: &ProjectDocument, site: &UsesSite<'_>) {
        let Some(UsesResolution::ReusableWorkflow(callee)) = self.project.uses_resolution(site.id)
        else {
            return;
        };
        let Some(callee) = self.project.document(callee) else {
            return;
        };
        let Some(callee_workflow) = callee.workflow() else {
            return;
        };
        let Some(workflow) = document.workflow() else {
            return;
        };
        let source = document.source().id();
        let passed = jobs_of(workflow)
            .filter_map(|job| match &job.kind {
                JobKind::ReusableWorkflowCall(call)
                    if call
                        .uses
                        .as_ref()
                        .is_some_and(|uses| uses.text.span == site.specification.text.span) =>
                {
                    call.secrets.as_ref()
                }
                JobKind::ReusableWorkflowCall(_) | JobKind::StepRunning(_) => None,
            })
            .filter_map(|secrets| match secrets {
                CalledWorkflowSecrets::Passed(mapping) => Some(mapping),
                CalledWorkflowSecrets::Inherit { .. } => None,
            });
        for mapping in passed {
            for (key, span) in named_keys(mapping) {
                self.collector.link_all_through(
                    at(source, span),
                    secret_declarations(callee_workflow, key)
                        .into_iter()
                        .map(|declaration| at(callee.source().id(), declaration)),
                    &[at(source, site.specification.text.span)],
                );
            }
        }
    }
}

pub fn navigation_links(project: &Project) -> Vec<DescribedLink> {
    let graph = CallGraphAndTypedExpressions::new(project);
    let mut index = NavigationIndex {
        project,
        graph: &graph,
        collector: LinkCollector { links: Vec::new() },
    };
    index.add_expressions();
    for document in project
        .documents()
        .iter()
        .filter(|document| document.origin() == DocumentOrigin::ProjectFile)
    {
        index.add_needs(document);
        index.add_environment_variables(document);
        index.add_uses_sites(document);
    }
    index.collector.links
}
