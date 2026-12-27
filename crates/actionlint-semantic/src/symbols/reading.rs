use std::collections::HashMap;

use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_expressions::runner_values::ordinal_ignore_case_key;
use actionlint_expressions::syntax::Expression;
use actionlint_expressions::syntax::ExpressionKind;
use actionlint_workflow::model::ActionManifest;
use actionlint_workflow::model::CalledWorkflowSecrets;
use actionlint_workflow::model::Condition;
use actionlint_workflow::model::EmbeddedExpression;
use actionlint_workflow::model::Job;
use actionlint_workflow::model::JobKind;
use actionlint_workflow::model::Matrix;
use actionlint_workflow::model::MatrixCombination;
use actionlint_workflow::model::Spanned;
use actionlint_workflow::model::Step;
use actionlint_workflow::model::StepExecution;
use actionlint_workflow::model::StepSequenceOwner;
use actionlint_workflow::model::Templated;
use actionlint_workflow::model::TemplatedMapping;
use actionlint_workflow::model::TemplatedMappingEntry;
use actionlint_workflow::model::TriggerConfiguration;
use actionlint_workflow::model::Workflow;
use actionlint_workflow::model::WorkflowDispatchInputs;

use crate::actions::ActionDeclaration;
use crate::call_graph::workflow_call_configuration;
use crate::documents::DocumentOrigin;
use crate::documents::ProjectDocument;
use crate::expressions::CallGraphAndTypedExpressions;
use crate::expressions::ExpressionOwner;
use crate::project::Project;
use crate::project_graph::ProjectCallGraph;
use crate::scripts::RunnerFile;
use crate::scripts::ScriptReaderChoice;
use crate::scripts::WrittenRecordsCompleteness;
use crate::scripts::distinct_script_reader_choices;
use crate::scripts::read_script;
use crate::scripts::records_written_to;
use crate::shells::CustomShells;
use crate::step_sites::StepSite;
use crate::symbols::NameComparison;
use crate::symbols::NameText;
use crate::symbols::ReferenceTarget;
use crate::symbols::ScopeOwner;
use crate::symbols::Symbol;
use crate::symbols::SymbolId;
use crate::symbols::SymbolKind;
use crate::symbols::SymbolReference;
use crate::symbols::SymbolScope;
use crate::symbols::SymbolTable;
use crate::symbols::SymbolText;
use crate::uses_sites::UsesResolution;
use crate::uses_sites::UsesSiteId;

type MatrixCombinations = Templated<Vec<Templated<MatrixCombination>>>;

struct Reading<'project> {
    project: &'project Project,
    table: SymbolTable,
    symbols_by_name: HashMap<(SymbolScope, String), SymbolId>,
}

fn at(document: &ProjectDocument, span: Span) -> Location {
    Location {
        source: document.source().id(),
        span,
    }
}

fn verbatim(document: &ProjectDocument, span: Option<Span>, name: &str) -> NameText {
    match span {
        Some(span) if document.source().slice(span) == Some(name) && !name.is_empty() => {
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

fn job_scope(document: &ProjectDocument, kind: SymbolKind, job: &Job) -> SymbolScope {
    SymbolScope {
        kind,
        document: document.id(),
        owner: ScopeOwner::Job { id: job.id.span },
    }
}

fn file_scope(document: &ProjectDocument, kind: SymbolKind) -> SymbolScope {
    SymbolScope {
        kind,
        document: document.id(),
        owner: ScopeOwner::File,
    }
}

fn steps_scope(document: &ProjectDocument, owner: StepSequenceOwner<'_>) -> SymbolScope {
    match owner {
        StepSequenceOwner::Job { job, .. } => job_scope(document, SymbolKind::Step, job),
        StepSequenceOwner::CompositeAction { .. } => file_scope(document, SymbolKind::Step),
    }
}

fn step_outputs_scope(
    document: &ProjectDocument,
    owner: StepSequenceOwner<'_>,
    step: &Step,
) -> SymbolScope {
    SymbolScope {
        kind: SymbolKind::StepOutput,
        document: document.id(),
        owner: ScopeOwner::Step {
            job: match owner {
                StepSequenceOwner::Job { job, .. } => Some(job.id.span),
                StepSequenceOwner::CompositeAction { .. } => None,
            },
            step: step.span,
        },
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

fn jobs_of(workflow: &Workflow) -> impl Iterator<Item = &Job> {
    workflow.jobs.iter().flat_map(|jobs| &jobs.jobs)
}

fn named_entries<V>(
    mapping: &TemplatedMapping<V>,
) -> impl Iterator<Item = Option<&Spanned<String>>> {
    mapping.entries.iter().map(|entry| match entry {
        TemplatedMappingEntry::Named { name, .. } => Some(name),
        TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => None,
    })
}

#[derive(Debug, Clone, PartialEq)]
enum ChainSegment {
    Named { name: String, span: Span },
    Computed,
}

struct ContextChain {
    context: String,
    segments: Vec<ChainSegment>,
}

fn string_literal_segment(index: &Expression) -> ChainSegment {
    let index = index.without_enclosing_parentheses();
    let ExpressionKind::StringLiteral(name) = &index.kind else {
        return ChainSegment::Computed;
    };
    match Span::new(
        ByteOffset::new(index.span.start().to_u32() + 1),
        ByteOffset::new(index.span.end().to_u32().saturating_sub(1)),
    ) {
        Some(span) => ChainSegment::Named {
            name: name.clone(),
            span,
        },
        None => ChainSegment::Computed,
    }
}

fn context_chain(expression: &Expression) -> Option<(String, Vec<ChainSegment>)> {
    match &expression.kind {
        ExpressionKind::ContextAccess(identifier) => {
            Some((identifier.case_insensitive_name(), Vec::new()))
        }
        ExpressionKind::PropertyDereference { receiver, property } => {
            let (context, mut segments) = context_chain(receiver)?;
            segments.push(ChainSegment::Named {
                name: property.spelling.clone(),
                span: property.span,
            });
            Some((context, segments))
        }
        ExpressionKind::IndexAccess { operand, index } => {
            let (context, mut segments) = context_chain(operand)?;
            segments.push(string_literal_segment(index));
            Some((context, segments))
        }
        ExpressionKind::ObjectFilter { receiver } => {
            let (context, mut segments) = context_chain(receiver)?;
            segments.push(ChainSegment::Computed);
            Some((context, segments))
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

fn longest_context_chains(expression: &Expression) -> Vec<ContextChain> {
    let mut chains = Vec::new();
    let mut unread = vec![expression];
    while let Some(expression) = unread.pop() {
        if let Some((context, segments)) = context_chain(expression) {
            chains.push(ContextChain { context, segments });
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
        } else {
            unread.extend(expression.children());
        }
    }
    chains
}

fn steps_scope_of(place: &ExpressionPlace<'_>) -> Option<SymbolScope> {
    let owner = match place.owner {
        ExpressionOwner::Step(site) => site.owner,
        ExpressionOwner::Job { workflow, job } => StepSequenceOwner::Job { workflow, job },
        ExpressionOwner::ActionManifest { manifest } => {
            StepSequenceOwner::CompositeAction { manifest }
        }
        ExpressionOwner::Workflow { .. } => return None,
    };
    Some(steps_scope(place.document, owner))
}

struct ExpressionPlace<'project> {
    document: &'project ProjectDocument,
    owner: ExpressionOwner<'project>,
    expression: &'project EmbeddedExpression,
}

impl<'project> Reading<'project> {
    fn declare(&mut self, scope: SymbolScope, name: &str, text: SymbolText) {
        let key = (scope, ordinal_ignore_case_key(name));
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

    fn names_known_at_run_time(&mut self, scope: SymbolScope) {
        self.table.scopes_with_names_known_at_run_time.insert(scope);
    }

    fn symbol_named(&self, scope: SymbolScope, name: &str) -> Option<SymbolId> {
        self.symbols_by_name
            .get(&(scope, ordinal_ignore_case_key(name)))
            .copied()
    }

    fn refer(
        &mut self,
        scope: SymbolScope,
        name: &str,
        text: SymbolText,
        comparison: NameComparison,
        target: Option<SymbolId>,
        bindings: Vec<Location>,
    ) {
        let index = self.table.references.len();
        let target = match target {
            Some(id) => {
                self.table.references_of_symbols[id.0].push(index);
                ReferenceTarget::Symbol(id)
            }
            None => ReferenceTarget::Unresolved,
        };
        self.table.references.push(SymbolReference {
            scope,
            name: name.to_owned(),
            text,
            comparison,
            target,
            bindings,
        });
        self.table
            .references_by_scope
            .entry(scope)
            .or_default()
            .push(index);
    }

    fn refer_by_name(
        &mut self,
        scope: SymbolScope,
        name: &str,
        text: SymbolText,
        bindings: Vec<Location>,
    ) -> Option<SymbolId> {
        let target = self.symbol_named(scope, name);
        self.refer(
            scope,
            name,
            text,
            NameComparison::IgnoringCase,
            target,
            bindings,
        );
        target
    }

    fn callee_workflow(
        &self,
        document: &ProjectDocument,
        job: &Job,
    ) -> Option<&'project ProjectDocument> {
        let JobKind::ReusableWorkflowCall(call) = &job.kind else {
            return None;
        };
        let uses = call.uses.as_ref()?;
        match self
            .project
            .uses_resolution(UsesSiteId::job(document.id(), uses))?
        {
            UsesResolution::ReusableWorkflow(callee) => self.project.document(callee),
            UsesResolution::Action(_)
            | UsesResolution::LocalWorkflowFileMissing
            | UsesResolution::DependsOnCallerCheckout => None,
        }
    }

    fn callee_manifest(
        &self,
        document: &ProjectDocument,
        step: &Step,
    ) -> Option<&'project ProjectDocument> {
        let StepExecution::UsesAction(uses_step) = &step.execution else {
            return None;
        };
        let uses = uses_step.uses.as_ref()?;
        let UsesResolution::Action(action) = self
            .project
            .uses_resolution(UsesSiteId::step(document.id(), uses))?
        else {
            return None;
        };
        match &self.project.action(action)?.declaration {
            ActionDeclaration::ManifestFile { manifest } => self.project.document(*manifest),
            ActionDeclaration::DockerfileWithoutManifest { .. }
            | ActionDeclaration::ContainerImageInUses { .. } => None,
        }
    }

    fn declare_workflow(
        &mut self,
        document: &'project ProjectDocument,
        workflow: &'project Workflow,
    ) {
        for job in jobs_of(workflow) {
            self.declare_name(file_scope(document, SymbolKind::Job), document, &job.id);
            match &job.kind {
                JobKind::StepRunning(step_running) => {
                    let scope = job_scope(document, SymbolKind::JobOutput, job);
                    for name in step_running.outputs.iter().flat_map(named_entries) {
                        match name {
                            Some(name) => self.declare_name(scope, document, name),
                            None => self.names_known_at_run_time(scope),
                        }
                    }
                }
                JobKind::ReusableWorkflowCall(_) => {}
            }
            self.declare_matrix(document, job);
        }
        if let Some(configuration) =
            workflow_call_configuration(workflow).and_then(|trigger| trigger.configuration)
        {
            let inputs = file_scope(document, SymbolKind::WorkflowInput);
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
        let inputs = file_scope(document, SymbolKind::WorkflowInput);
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

    fn declare_matrix(&mut self, document: &ProjectDocument, job: &Job) {
        let scope = job_scope(document, SymbolKind::MatrixKey, job);
        let matrix = match &job.strategy {
            None => return,
            Some(Templated::Literal(strategy)) => match &strategy.value.matrix {
                None => return,
                Some(Templated::Literal(matrix)) => &matrix.value,
                Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                    self.names_known_at_run_time(scope);
                    return;
                }
            },
            Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                self.names_known_at_run_time(scope);
                return;
            }
        };
        for entry in &matrix.axes {
            match entry {
                TemplatedMappingEntry::Named { name, .. } => {
                    self.declare_name(scope, document, name)
                }
                TemplatedMappingEntry::ComputedName { .. }
                | TemplatedMappingEntry::Inserted { .. } => {
                    self.names_known_at_run_time(scope);
                }
            }
        }
        for name in self.combination_keys(scope, matrix.include.as_ref()) {
            self.declare_name(scope, document, name);
        }
    }

    fn combination_keys<'model>(
        &mut self,
        scope: SymbolScope,
        combinations: Option<&'model MatrixCombinations>,
    ) -> Vec<&'model Spanned<String>> {
        let mut keys = Vec::new();
        match combinations {
            None => {}
            Some(Templated::Literal(list)) => {
                for combination in &list.value {
                    match combination {
                        Templated::Literal(entries) => {
                            for entry in &entries.value {
                                match entry {
                                    TemplatedMappingEntry::Named { name, .. } => keys.push(name),
                                    TemplatedMappingEntry::ComputedName { .. }
                                    | TemplatedMappingEntry::Inserted { .. } => {
                                        self.names_known_at_run_time(scope);
                                    }
                                }
                            }
                        }
                        Templated::SingleExpression(_) | Templated::Interpolated(_) => {
                            self.names_known_at_run_time(scope);
                        }
                    }
                }
            }
            Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                self.names_known_at_run_time(scope);
            }
        }
        keys
    }

    fn refer_to_excluded_matrix_keys(&mut self, document: &ProjectDocument, job: &Job) {
        let Some(Templated::Literal(strategy)) = &job.strategy else {
            return;
        };
        let Some(Templated::Literal(matrix)) = &strategy.value.matrix else {
            return;
        };
        let matrix: &Matrix = &matrix.value;
        let scope = job_scope(document, SymbolKind::MatrixKey, job);
        for name in self.combination_keys(scope, matrix.exclude.as_ref()) {
            self.refer_by_name(scope, &name.value, text_of_name(document, name), Vec::new());
        }
    }

    fn declare_action_manifest(&mut self, document: &ProjectDocument, manifest: &ActionManifest) {
        let inputs = file_scope(document, SymbolKind::ActionInput);
        for input in manifest
            .inputs
            .iter()
            .flat_map(|section| &section.declarations)
        {
            self.declare_name(inputs, document, &input.id);
        }
        let outputs = file_scope(document, SymbolKind::ActionOutput);
        for output in manifest
            .outputs
            .iter()
            .flat_map(|section| &section.declarations)
        {
            self.declare_name(outputs, document, &output.id);
        }
    }

    fn declare_step(&mut self, call_graph: &ProjectCallGraph<'project>, site: &StepSite<'project>) {
        if let Some(id) = &site.step.id {
            self.declare_name(steps_scope(site.document, site.owner), site.document, id);
        }
        let StepExecution::RunScript(run) = &site.step.execution else {
            return;
        };
        let scope = step_outputs_scope(site.document, site.owner, site.step);
        let Some(script) = &run.script_text else {
            if run.script.is_some() {
                self.names_known_at_run_time(scope);
            }
            return;
        };
        let shells = call_graph.possible_shells_of_step(site);
        let mut names_of_each_reader: Vec<Vec<(String, Location)>> = Vec::new();
        for choice in distinct_script_reader_choices(&shells, &CustomShells::default()) {
            let ScriptReaderChoice::ReadsTheScriptAs(language) = choice else {
                self.names_known_at_run_time(scope);
                continue;
            };
            let writes = read_script(&script.text, language).runner_file_writes;
            let records = records_written_to(RunnerFile::Output, &writes);
            if records.completeness != WrittenRecordsCompleteness::EveryWriteIsKnown {
                self.names_known_at_run_time(scope);
            }
            let names = records
                .records
                .into_iter()
                .filter_map(|record| {
                    let write = writes.get(record.starting_write)?;
                    let span = Span::new(
                        ByteOffset::from_usize(write.destination_byte_range.start)?,
                        ByteOffset::from_usize(write.destination_byte_range.end)?,
                    )?;
                    let location = at(site.document, script.source_map.source_span_of(span)?);
                    Some((record.name, location))
                })
                .collect();
            names_of_each_reader.push(names);
        }
        let mut declared: Vec<(String, Location)> = Vec::new();
        for names in &names_of_each_reader {
            for (name, location) in names {
                if !declared.contains(&(name.clone(), *location)) {
                    declared.push((name.clone(), *location));
                }
            }
        }
        if names_of_each_reader
            .iter()
            .any(|names| names.len() != names_of_each_reader[0].len())
        {
            self.names_known_at_run_time(scope);
        }
        for (name, location) in declared {
            self.declare(
                scope,
                &name,
                SymbolText {
                    location,
                    name: NameText::WrittenByAScript,
                },
            );
        }
    }

    fn refer_to_needed_jobs(&mut self, document: &ProjectDocument, workflow: &Workflow) {
        let scope = file_scope(document, SymbolKind::Job);
        for job in jobs_of(workflow) {
            for needed in job.needs.iter().flat_map(|needs| &needs.job_ids) {
                self.refer_by_name(
                    scope,
                    &needed.value,
                    text_of_name(document, needed),
                    Vec::new(),
                );
            }
        }
    }

    fn refer_to_waited_steps(&mut self, site: &StepSite<'project>) {
        let names: Vec<&Spanned<String>> = match &site.step.execution {
            StepExecution::WaitForBackgroundSteps(wait) => match &wait.step_ids {
                Some(Templated::Literal(ids)) => ids.value.iter().collect(),
                Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                    self.names_known_at_run_time(steps_scope(site.document, site.owner));
                    return;
                }
                None => return,
            },
            StepExecution::CancelBackgroundStep(cancel) => match &cancel.step_id {
                Some(Templated::Literal(id)) => vec![id],
                Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                    self.names_known_at_run_time(steps_scope(site.document, site.owner));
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
        let scope = steps_scope(site.document, site.owner);
        for name in names {
            let target = site
                .document
                .earlier_steps_with_id(site.owner, site.position, &name.value)
                .filter_map(|step| step.id.as_ref())
                .filter(|id| id.value == name.value)
                .last()
                .and_then(|id| self.symbol_named(scope, &id.value));
            self.refer(
                scope,
                &name.value,
                text_of_name(site.document, name),
                NameComparison::Exact,
                target,
                Vec::new(),
            );
        }
    }

    fn refer_from_uses_site(&mut self, document: &ProjectDocument, site: &StepSite<'project>) {
        let StepExecution::UsesAction(uses_step) = &site.step.execution else {
            return;
        };
        let Some(callee) = self.callee_manifest(document, site.step) else {
            return;
        };
        let Some(uses) = &uses_step.uses else {
            return;
        };
        let scope = file_scope(callee, SymbolKind::ActionInput);
        let bindings = vec![at(document, uses.text.span)];
        match &uses_step.inputs {
            Some(Templated::Literal(inputs)) => {
                for name in named_entries(&inputs.value) {
                    match name {
                        Some(name) => {
                            self.refer_by_name(
                                scope,
                                &name.value,
                                text_of_name(document, name),
                                bindings.clone(),
                            );
                        }
                        None => self.names_known_at_run_time(scope),
                    }
                }
            }
            Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => {
                self.names_known_at_run_time(scope);
            }
            None => {}
        }
    }

    fn refer_from_called_workflows(&mut self, document: &ProjectDocument, workflow: &Workflow) {
        for job in jobs_of(workflow) {
            let JobKind::ReusableWorkflowCall(call) = &job.kind else {
                continue;
            };
            let (Some(callee), Some(uses)) = (self.callee_workflow(document, job), &call.uses)
            else {
                continue;
            };
            let bindings = vec![at(document, uses.text.span)];
            let inputs = file_scope(callee, SymbolKind::WorkflowInput);
            for name in call.inputs.iter().flat_map(named_entries) {
                match name {
                    Some(name) => {
                        self.refer_by_name(
                            inputs,
                            &name.value,
                            text_of_name(document, name),
                            bindings.clone(),
                        );
                    }
                    None => self.names_known_at_run_time(inputs),
                }
            }
            let secrets = file_scope(callee, SymbolKind::WorkflowSecret);
            match &call.secrets {
                Some(CalledWorkflowSecrets::Passed(mapping)) => {
                    for name in named_entries(mapping) {
                        match name {
                            Some(name) => {
                                self.refer_by_name(
                                    secrets,
                                    &name.value,
                                    text_of_name(document, name),
                                    bindings.clone(),
                                );
                            }
                            None => self.names_known_at_run_time(secrets),
                        }
                    }
                }
                Some(CalledWorkflowSecrets::Inherit { .. }) => {
                    self.names_known_at_run_time(secrets)
                }
                None => {}
            }
        }
    }

    fn step_targets(
        &self,
        place: &ExpressionPlace<'project>,
        name: &str,
    ) -> Option<(
        SymbolScope,
        StepSequenceOwner<'project>,
        Vec<&'project Step>,
    )> {
        let document = place.document;
        let (owner, steps): (StepSequenceOwner<'project>, Vec<_>) = match place.owner {
            ExpressionOwner::Step(site) => (
                site.owner,
                document
                    .earlier_steps_with_id(site.owner, site.position, name)
                    .collect(),
            ),
            ExpressionOwner::Job { workflow, job } => {
                let owner = StepSequenceOwner::Job { workflow, job };
                (
                    owner,
                    document.steps_of_sequence_with_id(owner, name).collect(),
                )
            }
            ExpressionOwner::ActionManifest { manifest } => {
                let owner = StepSequenceOwner::CompositeAction { manifest };
                (
                    owner,
                    document.steps_of_sequence_with_id(owner, name).collect(),
                )
            }
            ExpressionOwner::Workflow { .. } => return None,
        };
        Some((steps_scope(document, owner), owner, steps))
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

    fn refer_from_expression(&mut self, place: &ExpressionPlace<'project>) {
        for chain in longest_context_chains(&place.expression.expression) {
            self.refer_from_chain(place, &chain.context, &chain.segments);
        }
    }

    fn named_segment<'chain>(
        &self,
        place: &ExpressionPlace<'project>,
        segment: Option<&'chain ChainSegment>,
    ) -> Option<(&'chain str, Option<SymbolText>)> {
        match segment? {
            ChainSegment::Named { name, span } => {
                Some((name, self.text_in_expression(place, name, *span)))
            }
            ChainSegment::Computed => None,
        }
    }

    fn refer_from_chain(
        &mut self,
        place: &ExpressionPlace<'project>,
        context: &str,
        segments: &[ChainSegment],
    ) {
        let document = place.document;
        let workflow = match place.owner {
            ExpressionOwner::Workflow { workflow } | ExpressionOwner::Job { workflow, .. } => {
                Some(workflow)
            }
            ExpressionOwner::Step(site) => match site.owner {
                StepSequenceOwner::Job { workflow, .. } => Some(workflow),
                StepSequenceOwner::CompositeAction { .. } => None,
            },
            ExpressionOwner::ActionManifest { .. } => None,
        };
        let job = match place.owner {
            ExpressionOwner::Job { job, .. } => Some(job),
            ExpressionOwner::Step(site) => match site.owner {
                StepSequenceOwner::Job { job, .. } => Some(job),
                StepSequenceOwner::CompositeAction { .. } => None,
            },
            ExpressionOwner::Workflow { .. } | ExpressionOwner::ActionManifest { .. } => None,
        };
        let in_manifest = workflow.is_none();
        match context {
            "needs" | "jobs" => {
                if workflow.is_none() {
                    return;
                }
                let scope = file_scope(document, SymbolKind::Job);
                let Some((name, text)) = self.named_segment(place, segments.first()) else {
                    self.names_known_at_run_time(scope);
                    return;
                };
                let Some(text) = text else {
                    return;
                };
                let target = self.refer_by_name(scope, name, text, Vec::new());
                let Some(needed) = target.and_then(|_| document.job_named(name)) else {
                    return;
                };
                self.refer_to_outputs(
                    place,
                    &segments[1..],
                    |reading| match &needed.kind {
                        JobKind::StepRunning(_) => {
                            Some(job_scope(document, SymbolKind::JobOutput, needed))
                        }
                        JobKind::ReusableWorkflowCall(_) => reading
                            .callee_workflow(document, needed)
                            .map(|callee| file_scope(callee, SymbolKind::WorkflowOutput)),
                    },
                    [Some(text.location), Some(at(document, needed.id.span))]
                        .into_iter()
                        .chain([uses_text_of_job(needed).map(|span| at(document, span))])
                        .flatten()
                        .collect(),
                );
            }
            "steps" => {
                let Some((name, text)) = self.named_segment(place, segments.first()) else {
                    if let Some(scope) = steps_scope_of(place) {
                        self.names_known_at_run_time(scope);
                    }
                    return;
                };
                let (Some(text), Some((scope, owner, steps))) =
                    (text, self.step_targets(place, name))
                else {
                    return;
                };
                let target = steps
                    .last()
                    .and_then(|step| step.id.as_ref())
                    .and_then(|id| self.symbol_named(scope, &id.value));
                self.refer(
                    scope,
                    name,
                    text,
                    NameComparison::IgnoringCase,
                    target,
                    Vec::new(),
                );
                let [step] = steps.as_slice() else {
                    return;
                };
                let step = *step;
                self.refer_to_outputs(
                    place,
                    &segments[1..],
                    |reading| match &step.execution {
                        StepExecution::RunScript(_) => {
                            Some(step_outputs_scope(document, owner, step))
                        }
                        StepExecution::UsesAction(_) => reading
                            .callee_manifest(document, step)
                            .map(|manifest| file_scope(manifest, SymbolKind::ActionOutput)),
                        StepExecution::WaitForBackgroundSteps(_)
                        | StepExecution::WaitForAllBackgroundSteps(_)
                        | StepExecution::CancelBackgroundStep(_)
                        | StepExecution::Ambiguous(_)
                        | StepExecution::Undetermined => None,
                    },
                    [Some(text.location)]
                        .into_iter()
                        .chain([step.id.as_ref().map(|id| at(document, id.span))])
                        .chain([uses_text_of_step(step).map(|span| at(document, span))])
                        .flatten()
                        .collect(),
                );
            }
            "inputs" => {
                let scope = if in_manifest {
                    file_scope(document, SymbolKind::ActionInput)
                } else {
                    file_scope(document, SymbolKind::WorkflowInput)
                };
                self.refer_to_first_segment(place, scope, segments);
            }
            "github" => {
                if in_manifest {
                    return;
                }
                let is_event_inputs = matches!(
                    segments,
                    [ChainSegment::Named { name: event, .. }, ChainSegment::Named { name: inputs, .. }, ..]
                        if event.eq_ignore_ascii_case("event") && inputs.eq_ignore_ascii_case("inputs")
                );
                if is_event_inputs {
                    self.refer_to_first_segment(
                        place,
                        file_scope(document, SymbolKind::WorkflowInput),
                        &segments[2..],
                    );
                }
            }
            "secrets" => {
                if in_manifest {
                    return;
                }
                self.refer_to_first_segment(
                    place,
                    file_scope(document, SymbolKind::WorkflowSecret),
                    segments,
                );
            }
            "matrix" => {
                if let Some(job) = job {
                    self.refer_to_first_segment(
                        place,
                        job_scope(document, SymbolKind::MatrixKey, job),
                        segments,
                    );
                }
            }
            _ => {}
        }
    }

    fn refer_to_first_segment(
        &mut self,
        place: &ExpressionPlace<'project>,
        scope: SymbolScope,
        segments: &[ChainSegment],
    ) {
        match self.named_segment(place, segments.first()) {
            Some((name, Some(text))) => {
                self.refer_by_name(scope, name, text, Vec::new());
            }
            Some((_, None)) => {}
            None => self.names_known_at_run_time(scope),
        }
    }

    fn refer_to_outputs(
        &mut self,
        place: &ExpressionPlace<'project>,
        after_the_owner: &[ChainSegment],
        scope_of_the_outputs: impl FnOnce(&Self) -> Option<SymbolScope>,
        bindings: Vec<Location>,
    ) {
        let [ChainSegment::Named { name: outputs, .. }, rest @ ..] = after_the_owner else {
            return;
        };
        if !outputs.eq_ignore_ascii_case("outputs") {
            return;
        }
        let Some(scope) = scope_of_the_outputs(self) else {
            return;
        };
        match self.named_segment(place, rest.first()) {
            Some((name, Some(text))) => {
                self.refer_by_name(scope, name, text, bindings);
            }
            Some((_, None)) => {}
            None => self.names_known_at_run_time(scope),
        }
    }
}

pub(super) fn read_symbols(project: &Project) -> SymbolTable {
    let graph = CallGraphAndTypedExpressions::new(project);
    let call_graph = graph.call_graph();
    let mut reading = Reading {
        project,
        table: SymbolTable::default(),
        symbols_by_name: HashMap::new(),
    };
    for document in project.documents() {
        if let Some(workflow) = document.workflow() {
            reading.declare_workflow(document, workflow);
        }
        if let Some(manifest) = document.action_manifest() {
            reading.declare_action_manifest(document, manifest);
        }
    }
    let step_sites = call_graph.step_sites();
    for site in &step_sites {
        reading.declare_step(call_graph, site);
    }
    for document in project
        .documents()
        .iter()
        .filter(|document| document.origin() == DocumentOrigin::ProjectFile)
    {
        if let Some(workflow) = document.workflow() {
            reading.refer_to_needed_jobs(document, workflow);
            reading.refer_from_called_workflows(document, workflow);
            for job in jobs_of(workflow) {
                reading.refer_to_excluded_matrix_keys(document, job);
            }
        }
    }
    for site in step_sites
        .iter()
        .filter(|site| site.document.origin() == DocumentOrigin::ProjectFile)
    {
        reading.refer_to_waited_steps(site);
        reading.refer_from_uses_site(site.document, site);
    }
    let expressions = graph.expressions();
    for occurrence in expressions.expression_occurrences() {
        if occurrence.document.origin() != DocumentOrigin::ProjectFile {
            continue;
        }
        reading.refer_from_expression(&ExpressionPlace {
            document: occurrence.document,
            owner: occurrence.owner,
            expression: occurrence.expression,
        });
    }
    for occurrence in expressions.condition_occurrences() {
        if occurrence.document.origin() != DocumentOrigin::ProjectFile {
            continue;
        }
        let Condition::Implicit(expression) = occurrence.condition else {
            continue;
        };
        reading.refer_from_expression(&ExpressionPlace {
            document: occurrence.document,
            owner: occurrence.owner,
            expression: expression.as_ref(),
        });
    }
    reading.table
}
