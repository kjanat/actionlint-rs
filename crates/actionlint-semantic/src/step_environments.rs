use crate::ActionDeclaration;
use crate::DocumentId;
use crate::MatrixOfJob;
use crate::ProjectCallGraph;
use crate::ProjectDocument;
use crate::StepPosition;
use crate::StepReference;
use crate::StepSite;
use crate::UsesLocation;
use crate::UsesResolution;
use crate::UsesSiteId;
use crate::scripts::RunnerFile;
use crate::scripts::RunnerFileLineEnds;
use crate::scripts::RunnerFileRecords;
use crate::scripts::RunnerFileRecordsCompleteness;
use crate::scripts::ScriptReaderChoice;
use crate::scripts::ScriptReaderLanguage;
use crate::scripts::ScriptReading;
use crate::scripts::read_with_shell_options;
use crate::scripts::script_reader_choice;
use crate::shells::CustomShells;
use crate::shells::PossibleStepShell;
use crate::shells::ShellDialect;
use crate::shells::ShellInvocation;
use crate::shells::ShellOptionSetting;
use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_expressions::constants::ConditionTruth;
use actionlint_expressions::constants::constant_truth_of_a_whole_condition;
use actionlint_expressions::runner_values::equals_ordinal_ignore_case;
use actionlint_expressions::runner_values::ordinal_ignore_case_key;
use actionlint_expressions::string_alternatives::template_string_alternatives;
use actionlint_workflow::model::ComputedKey;
use actionlint_workflow::model::Condition;
use actionlint_workflow::model::EnvironmentVariables;
use actionlint_workflow::model::Job;
use actionlint_workflow::model::StepExecution;
use actionlint_workflow::model::StepSequenceItems;
use actionlint_workflow::model::StepSequenceOwner;
use actionlint_workflow::model::Templated;
use actionlint_workflow::model::TemplatedMappingEntry;
use actionlint_workflow::model::Workflow;
use actionlint_workflow::model_queries::RunnerPlatform;
use actionlint_workflow::model_queries::UndeterminedRunnerPlatform;
use actionlint_workflow::model_queries::matrix_key_name;
use actionlint_workflow::model_queries::runner_knowledge_of_job;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Debug)]
pub struct ScriptEffects {
    pub language: ScriptReaderLanguage,
    pub errexit: bool,
    pub reading: ScriptReading,
    pub environment: RunnerFileRecords,
    pub outputs: RunnerFileRecords,
}

#[derive(Debug, Default)]
pub struct StepEffects {
    pub scripts: Vec<ScriptEffects>,
    pub unread: Option<ScriptReaderChoice>,
}

/// ExecutionContext.FlushDeferredEnvironment copies a case-insensitive dictionary
/// into the job environment. Replacing a value keeps its first key spelling.
fn defer_environment(reading: &mut ScriptReading, records: &mut RunnerFileRecords) {
    let mut keys = HashMap::new();
    for record in &mut records.records {
        let (first, conditional) = keys
            .entry(ordinal_ignore_case_key(&record.name))
            .or_insert_with(|| {
                (
                    record.name.clone(),
                    reading.runner_file_writes[record.starting_write].conditional,
                )
            });
        if *first == record.name {
            continue;
        }
        if *conditional || !reading.definite_environment_names.contains(first.as_str()) {
            // Different paths can leave different spellings as the first key.
            reading.definite_environment_names.remove(&record.name);
            reading.definite_environment_names.remove(first.as_str());
            records.completeness = RunnerFileRecordsCompleteness::TextUnknownUntilRunTimeFollows;
        } else {
            record.name.clone_from(first);
        }
    }
}

impl StepEffects {
    pub fn successful_status_reads(
        &self,
        dialect: ShellDialect,
        settings: &[ShellOptionSetting],
    ) -> Option<&[std::ops::Range<usize>]> {
        let options = crate::shells::ShellCommandOptions::from_invocation_settings(settings);
        if options.stop_the_script_commands() {
            return Some(&[]);
        }
        let enabled = options.exits_on_failure();
        self.scripts
            .iter()
            .find(|script| {
                script.language == ScriptReaderLanguage::PosixShell(dialect)
                    && script.errexit == enabled
            })?
            .reading
            .successful_status_reads
            .as_deref()
    }

    pub fn always_sets(&self, name: &str) -> bool {
        self.unread.is_none()
            && !self.scripts.is_empty()
            && self
                .scripts
                .iter()
                .all(|reading| reading.reading.definite_environment_names.contains(name))
    }

    fn read<'a>(graph: &ProjectCallGraph<'a>, site: StepSite<'a>, shells: &CustomShells) -> Self {
        let mut effects = Self::default();
        let StepExecution::RunScript(run) = &site.step.execution else {
            return effects;
        };
        let Some(script) = &run.script_text else {
            return effects;
        };
        let invocations = graph.step_sequence_invocations(site.document, site.owner);
        let ends = if invocations
            .iter()
            .all(|i| i.runner.platform == RunnerPlatform::Windows)
        {
            RunnerFileLineEnds::CarriageReturnAndLineFeedOfAWindowsRunner
        } else if invocations
            .iter()
            .all(|i| i.runner.platform == RunnerPlatform::MacOsOrLinux)
        {
            RunnerFileLineEnds::LineFeedOfALinuxOrMacOsRunner
        } else {
            RunnerFileLineEnds::EitherRunner
        };
        let possible = graph.possible_shells_of_step(&site);
        for shell in &possible {
            let choice = script_reader_choice(shell, shells);
            match choice {
                ScriptReaderChoice::ReadsTheScriptAs(language) => {
                    let errexit = if let PossibleStepShell::Command(command) = shell
                        && let ShellInvocation::ReadsRunBlockAsScriptFile {
                            shell_command_options,
                            ..
                        } = command.invocation()
                    {
                        shell_command_options.exits_on_failure()
                    } else {
                        false
                    };
                    if effects
                        .scripts
                        .iter()
                        .any(|entry| entry.language == language && entry.errexit == errexit)
                    {
                        continue;
                    }
                    let mut reading = read_with_shell_options(&script.text, language, errexit);
                    let mut environment =
                        reading.runner_file_records(RunnerFile::Environment, ends);
                    if site.defers_environment() {
                        defer_environment(&mut reading, &mut environment);
                    }
                    effects.scripts.push(ScriptEffects {
                        language,
                        errexit,
                        environment,
                        outputs: reading.runner_file_records(RunnerFile::Output, ends),
                        reading,
                    });
                }
                ScriptReaderChoice::ShellStopsBeforeTheScript => {}
                ScriptReaderChoice::LanguageWithoutReader { .. }
                | ScriptReaderChoice::Unread(_) => {
                    effects.unread.get_or_insert(choice);
                }
            }
        }
        effects
    }
}

#[derive(Clone, Copy)]
pub enum EnvironmentSource<'a> {
    Workflow(&'a ProjectDocument, &'a Workflow),
    Job(&'a ProjectDocument, &'a Job),
    Step(StepSite<'a>),
    Write(StepSite<'a>),
    UnknownCaller(&'a ProjectDocument, Span),
}

#[derive(Clone)]
pub struct EnvironmentUpdate<'a> {
    pub source: EnvironmentSource<'a>,
    pub conditions: Vec<Location>,
}

#[derive(Clone)]
pub struct StepEnvironment<'a> {
    root: StepSite<'a>,
    pub callers: Vec<StepSite<'a>>,
    latest: Option<usize>,
}

impl<'a> StepEnvironment<'a> {
    pub fn runner(&self) -> RunnerPlatform {
        match self.root.owner {
            StepSequenceOwner::Job { job, .. } => runner_knowledge_of_job(job).platform,
            StepSequenceOwner::CompositeAction { .. } => RunnerPlatform::Undetermined(
                UndeterminedRunnerPlatform::CompositeActionWithoutAKnownCaller,
            ),
        }
    }
}

#[derive(Default)]
pub struct StepEnvironments<'a> {
    contexts: HashMap<StepReference, Vec<StepEnvironment<'a>>>,
    effects: HashMap<StepReference, Rc<StepEffects>>,
    // A snapshot holds one index. Branches share the prefix of the job's writes.
    writes: Vec<(Option<usize>, EnvironmentUpdate<'a>)>,
}

fn conditional(site: StepSite<'_>) -> ConditionTruth {
    let condition = match &site.step.execution {
        StepExecution::RunScript(run) => run.condition.as_ref(),
        StepExecution::UsesAction(action) => action.condition.as_ref(),
        StepExecution::WaitForBackgroundSteps(_)
        | StepExecution::WaitForAllBackgroundSteps(_)
        | StepExecution::CancelBackgroundStep(_)
        | StepExecution::Ambiguous(_)
        | StepExecution::Undetermined => None,
    };
    match condition {
        None | Some(Condition::Empty { .. }) => ConditionTruth::AlwaysTrue,
        Some(Condition::Implicit(expr) | Condition::SingleExpression(expr)) => {
            constant_truth_of_a_whole_condition(&expr.expression)
        }
        Some(Condition::Interpolated(_)) => ConditionTruth::DecidedAtRuntime,
    }
}

fn sequence_key(site: &StepSite<'_>) -> (DocumentId, Option<Span>) {
    (
        site.document.id(),
        match site.owner {
            StepSequenceOwner::Job { job, .. } => Some(job.id.span),
            StepSequenceOwner::CompositeAction { .. } => None,
        },
    )
}

type Sequences<'a> = BTreeMap<(DocumentId, Option<Span>), Vec<StepSite<'a>>>;

impl<'a> StepEnvironments<'a> {
    pub fn build(graph: &ProjectCallGraph<'a>, shells: &CustomShells) -> Self {
        let mut result = Self::default();
        let mut sequences = Sequences::new();
        let mut callees = HashMap::new();
        for site in graph.sites_in_execution_order() {
            sequences.entry(sequence_key(&site)).or_default().push(site);
            if let StepExecution::UsesAction(action) = &site.step.execution
                && let Some(spec) = &action.uses
                && let Some(UsesResolution::Action(id)) = graph
                    .project()
                    .uses_resolution(UsesSiteId::step(site.document.id(), spec))
                && let Some(ActionDeclaration::ManifestFile { manifest }) =
                    graph.project().action(id).map(|a| &a.declaration)
            {
                callees.insert(site.reference(), *manifest);
            }
            if matches!(site.step.execution, StepExecution::RunScript(_)) {
                result.effects.insert(
                    site.reference(),
                    Rc::new(StepEffects::read(graph, site, shells)),
                );
            }
        }
        for jobs in [true, false] {
            for ((_, job), sites) in &sequences {
                if job.is_some() != jobs {
                    continue;
                }
                let Some(&root) = sites.first() else { continue };
                if result.contexts.contains_key(&root.reference()) {
                    continue;
                }
                result.walk(
                    sites,
                    StepEnvironment {
                        root,
                        callers: Vec::new(),
                        latest: None,
                    },
                    &sequences,
                    &callees,
                );
            }
        }
        result
    }

    pub fn at(&self, step: StepReference) -> &[StepEnvironment<'a>] {
        self.contexts.get(&step).map_or(&[], Vec::as_slice)
    }

    pub fn effects(&self, step: StepReference) -> Option<&Rc<StepEffects>> {
        self.effects.get(&step)
    }

    /// Highest precedence first. An invocation's overrides expire on return, but its writes persist.
    pub fn sources(
        &self,
        context: &StepEnvironment<'a>,
        step: Option<StepSite<'a>>,
    ) -> Vec<EnvironmentUpdate<'a>> {
        let mut sources = Vec::new();
        let always = |source| EnvironmentUpdate {
            source,
            conditions: Vec::new(),
        };
        for site in step
            .into_iter()
            .chain(context.callers.iter().rev().copied())
        {
            if site.step.environment_variables().is_some() {
                sources.push(always(EnvironmentSource::Step(site)));
            }
        }
        let mut current = context.latest;
        while let Some(index) = current {
            let (previous, update) = &self.writes[index];
            sources.push(update.clone());
            current = *previous;
        }
        let document = context.root.document;
        match context.root.owner {
            StepSequenceOwner::Job { workflow, job } => {
                sources.push(always(EnvironmentSource::Job(document, job)));
                sources.push(always(EnvironmentSource::Workflow(document, workflow)));
            }
            StepSequenceOwner::CompositeAction { manifest } => {
                sources.push(always(EnvironmentSource::UnknownCaller(
                    document,
                    manifest
                        .runs
                        .as_ref()
                        .map_or(context.root.step.span, |r| r.span),
                )));
            }
        }
        sources
    }

    fn apply(
        &mut self,
        context: &mut StepEnvironment<'a>,
        updates: Vec<EnvironmentUpdate<'a>>,
        published: &mut Vec<EnvironmentUpdate<'a>>,
    ) {
        for update in updates {
            self.writes.push((context.latest, update.clone()));
            context.latest = Some(self.writes.len() - 1);
            published.push(update);
        }
    }

    fn walk(
        &mut self,
        sites: &[StepSite<'a>],
        mut context: StepEnvironment<'a>,
        sequences: &Sequences<'a>,
        callees: &HashMap<StepReference, DocumentId>,
    ) -> Vec<EnvironmentUpdate<'a>> {
        let mut pending: Vec<(Span, Vec<EnvironmentUpdate<'a>>)> = Vec::new();
        let mut published = Vec::new();
        let mut parallel = Vec::new();
        let mut group = None;
        for &site in sites {
            let next_group = match site.position {
                StepPosition::InsideParallelGroup {
                    earlier_than_group: StepSequenceItems::WithParallelGroups(items),
                } => Some(items.len()),
                StepPosition::Sequential { .. } | StepPosition::InsideParallelGroup { .. } => None,
            };
            if group != next_group {
                self.apply(&mut context, std::mem::take(&mut parallel), &mut published);
                group = next_group;
            }
            self.contexts
                .entry(site.reference())
                .or_default()
                .push(context.clone());
            match &site.step.execution {
                StepExecution::RunScript(_) | StepExecution::UsesAction(_) => {}
                other @ StepExecution::WaitForBackgroundSteps(_)
                | other @ StepExecution::WaitForAllBackgroundSteps(_)
                | other @ StepExecution::CancelBackgroundStep(_)
                | other @ StepExecution::Ambiguous(_)
                | other @ StepExecution::Undetermined => {
                    let target =
                        |name: &str| site.synchronization_target(name).map(|step| step.span);
                    let targets: Vec<_> = match other {
                        StepExecution::WaitForBackgroundSteps(wait) => wait
                            .step_ids
                            .as_ref()
                            .and_then(Templated::literal)
                            .into_iter()
                            .flatten()
                            .filter_map(|id| target(&id.value))
                            .collect(),
                        StepExecution::CancelBackgroundStep(cancel) => cancel
                            .step_id
                            .as_ref()
                            .and_then(Templated::literal)
                            .and_then(|id| target(id))
                            .into_iter()
                            .collect(),
                        StepExecution::WaitForAllBackgroundSteps(_) => Vec::new(),
                        StepExecution::RunScript(_)
                        | StepExecution::UsesAction(_)
                        | StepExecution::Ambiguous(_)
                        | StepExecution::Undetermined => continue,
                    };
                    let mut waiting = Vec::new();
                    for (id, updates) in pending.drain(..) {
                        let flush = matches!(other, StepExecution::WaitForAllBackgroundSteps(_))
                            || targets.contains(&id);
                        if flush {
                            self.apply(&mut context, updates, &mut published)
                        } else {
                            waiting.push((id, updates));
                        }
                    }
                    pending = waiting;
                    continue;
                }
            };
            let mut updates = if let Some(inner) = callees
                .get(&site.reference())
                .and_then(|id| sequences.get(&(*id, None)))
                && !context
                    .callers
                    .iter()
                    .any(|caller| caller.reference() == site.reference())
            {
                let mut nested = context.clone();
                nested.callers.push(site);
                self.walk(inner, nested, sequences, callees)
            } else {
                if self.effects(site.reference()).is_some_and(|effects| {
                    effects.unread.is_none()
                        && !effects.scripts.is_empty()
                        && effects.scripts.iter().all(|r| {
                            r.environment.records.is_empty()
                                && r.environment.completeness
                                    == RunnerFileRecordsCompleteness::KnowsEveryWrite
                        })
                }) {
                    continue;
                }
                vec![EnvironmentUpdate {
                    source: EnvironmentSource::Write(site),
                    conditions: Vec::new(),
                }]
            };
            match conditional(site) {
                ConditionTruth::AlwaysFalse => continue,
                ConditionTruth::AlwaysTrue => {}
                ConditionTruth::DecidedAtRuntime => {
                    for update in &mut updates {
                        update.conditions.push(Location {
                            source: site.document.id().source(),
                            span: site.step.span,
                        });
                    }
                }
            }
            if group.is_none() && site.defers_environment() {
                pending.push((site.step.span, updates));
            } else if group.is_some() {
                parallel.extend(updates);
            } else {
                self.apply(&mut context, updates, &mut published);
            }
        }
        published.extend(parallel);
        published.extend(pending.into_iter().flat_map(|(_, updates)| updates));
        published
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnvironmentVariable {
    pub name: String,
    pub always_set: bool,
    pub values: Option<Vec<String>>,
    pub origins: Vec<Location>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnknownEnvironment {
    Caller,
    Computed(Location),
    Script(Location),
    Action(Location),
}

#[derive(Default)]
pub struct ScriptEnvironment {
    pub variables: BTreeMap<String, EnvironmentVariable>,
    pub unknown_names: Vec<UnknownEnvironment>,
}

fn location(document: &ProjectDocument, span: Span) -> Location {
    Location {
        source: document.id().source(),
        span,
    }
}

fn extend_unique<T: PartialEq>(values: &mut Vec<T>, more: Vec<T>) {
    for value in more {
        if !values.contains(&value) {
            values.push(value);
        }
    }
}

impl EnvironmentVariable {
    fn union(&mut self, other: Self) {
        self.always_set &= other.always_set;
        extend_unique(&mut self.origins, other.origins);
        match (&mut self.values, other.values) {
            (Some(values), Some(other)) => extend_unique(values, other),
            _ => self.values = None,
        }
    }
}

fn environment_key(name: &str, runner: RunnerPlatform) -> String {
    if runner == RunnerPlatform::Windows {
        ordinal_ignore_case_key(name)
    } else {
        name.to_owned()
    }
}

impl ScriptEnvironment {
    pub fn may_define(&self, name: &str, runner: RunnerPlatform) -> bool {
        if !self.unknown_names.is_empty() {
            return true;
        }
        let key = environment_key(name, runner);
        if self
            .variables
            .get(&key)
            .is_some_and(|variable| runner != RunnerPlatform::MacOsOrLinux || variable.name == name)
        {
            return true;
        }
        // A composite action can inherit maps keyed by callers on different platforms.
        self.variables.values().any(|variable| match runner {
            RunnerPlatform::MacOsOrLinux => variable.name == name,
            RunnerPlatform::Windows | RunnerPlatform::Undetermined(_) => {
                equals_ordinal_ignore_case(&variable.name, name)
            }
        })
    }

    pub fn values_of(&self, name: &str, runner: RunnerPlatform) -> Option<Vec<String>> {
        let variable = self.variables.get(&environment_key(name, runner))?;
        let mut values = variable.values.clone()?;
        if !variable.always_set {
            if !self.unknown_names.is_empty() {
                return None;
            }
            extend_unique(&mut values, vec![String::new()]);
        }
        Some(values)
    }

    fn unknown(&mut self, reason: UnknownEnvironment) {
        if !self.unknown_names.contains(&reason) {
            self.unknown_names.push(reason);
        }
        for variable in self.variables.values_mut() {
            variable.values = None;
        }
    }

    fn set(&mut self, variable: EnvironmentVariable, runner: RunnerPlatform) {
        let key = environment_key(&variable.name, runner);
        if !variable.always_set
            && let Some(old) = self.variables.get_mut(&key)
        {
            let always = old.always_set;
            old.union(variable);
            old.always_set = always;
        } else {
            self.variables.insert(key, variable);
        }
    }

    fn merge(&mut self, other: Self) {
        for (key, value) in &mut self.variables {
            if !other.variables.contains_key(key) {
                value.always_set = false;
            }
        }
        for (key, mut value) in other.variables {
            if let Some(old) = self.variables.get_mut(&key) {
                old.union(value);
            } else {
                value.always_set = false;
                self.variables.insert(key, value);
            }
        }
        extend_unique(&mut self.unknown_names, other.unknown_names);
    }

    fn block(
        &mut self,
        document: &ProjectDocument,
        variables: Option<&Templated<EnvironmentVariables>>,
        runner: RunnerPlatform,
        matrix: Option<&MatrixOfJob<'_>>,
        target: Option<&EnvironmentTarget<'_>>,
    ) {
        let Some(variables) = variables else { return };
        let Some(mapping) = variables.literal() else {
            self.unknown(UnknownEnvironment::Computed(location(
                document,
                variables.span(),
            )));
            return;
        };
        // All right-hand sides see the same incoming environment.
        let mut declarations = Vec::new();
        let mut unknown = Vec::new();
        for entry in &mapping.entries {
            match entry {
                TemplatedMappingEntry::Named { name, value } => {
                    let values = match value {
                        Templated::Literal(text) => Some(vec![text.value.clone()]),
                        Templated::SingleExpression(expr) => {
                            template_string_alternatives(&expr.text).or_else(|| {
                                if let Some(name) =
                                    crate::expressions::environment_variable_name(&expr.expression)
                                {
                                    self.values_of(name, runner)
                                } else {
                                    let matrix = matrix?;
                                    let key = matrix_key_name(&expr.expression)?;
                                    match target {
                                        None => matrix.values_for_key(&key),
                                        Some(target) => matrix
                                            .template_column(&key, target.rows_of(matrix.job())),
                                    }
                                }
                            })
                        }
                        Templated::Interpolated(text) => matrix.and_then(|matrix| match target {
                            Some(target) => matrix.interpolate(text, target.rows_of(matrix.job())),
                            None => matrix.interpolate(text, 0..matrix.combinations()?.len()),
                        }),
                    };
                    declarations.push(EnvironmentVariable {
                        name: name.value.clone(),
                        always_set: true,
                        values,
                        origins: vec![location(document, name.span)],
                    });
                }
                TemplatedMappingEntry::ComputedName { name, .. } => {
                    let span = match name {
                        ComputedKey::SingleExpression(expr) => expr.delimited_span,
                        ComputedKey::Interpolated(text) => text.span,
                    };
                    unknown.push(UnknownEnvironment::Computed(location(document, span)));
                }
                TemplatedMappingEntry::Inserted { directive_span, .. } => unknown.push(
                    UnknownEnvironment::Computed(location(document, *directive_span)),
                ),
            }
        }
        for reason in unknown {
            self.unknown(reason);
        }
        for variable in declarations {
            self.set(variable, runner);
        }
    }
}

/// Matrix rows that reach a particular runner and shell. A composite can have several caller jobs.
pub struct EnvironmentTarget<'a> {
    pub platform: RunnerPlatform,
    pub rows: Vec<(&'a Job, usize)>,
}

impl EnvironmentTarget<'_> {
    pub fn rows_of(&self, job: &Job) -> impl Iterator<Item = usize> {
        self.rows
            .iter()
            .filter_map(move |(owner, index)| std::ptr::eq(*owner, job).then_some(*index))
    }
}

impl<'a> StepEnvironments<'a> {
    pub fn environment_at(
        &self,
        graph: &ProjectCallGraph<'a>,
        site: StepSite<'a>,
        called_through: &[UsesLocation],
        local: bool,
    ) -> ScriptEnvironment {
        self.environment_in(graph, site, called_through, local, None)
    }

    pub fn environment_for_target(
        &self,
        graph: &ProjectCallGraph<'a>,
        site: StepSite<'a>,
        called_through: &[UsesLocation],
        target: &EnvironmentTarget<'_>,
    ) -> ScriptEnvironment {
        self.environment_in(graph, site, called_through, true, Some(target))
    }

    fn environment_in(
        &self,
        graph: &ProjectCallGraph<'a>,
        site: StepSite<'a>,
        called_through: &[UsesLocation],
        local: bool,
        target: Option<&EnvironmentTarget<'_>>,
    ) -> ScriptEnvironment {
        let mut combined = None::<ScriptEnvironment>;
        for context in self.at(site.reference()) {
            if !called_through.is_empty()
                && !context.callers.iter().all(|caller| {
                    crate::project_graph::uses_location_of_step(caller)
                        .is_some_and(|location| called_through.contains(&location))
                })
            {
                continue;
            }
            let mut env = ScriptEnvironment::default();
            let runner = target.map_or_else(|| context.runner(), |target| target.platform);
            let mut matrix = None;
            if let StepSequenceOwner::Job { job, .. } = context.root.owner {
                if target.is_some_and(|target| target.rows_of(job).next().is_none()) {
                    continue;
                }
                matrix = Some(
                    graph
                        .matrices_of_jobs()
                        .of_job(context.root.document.id(), job),
                );
            }
            for update in self
                .sources(context, local.then_some(site))
                .into_iter()
                .rev()
            {
                match update.source {
                    EnvironmentSource::Workflow(doc, workflow) => env.block(
                        doc,
                        workflow.environment_variables.as_ref(),
                        runner,
                        None,
                        None,
                    ),
                    EnvironmentSource::Job(doc, job) => {
                        if let actionlint_workflow::model::JobKind::StepRunning(details) = &job.kind
                        {
                            env.block(
                                doc,
                                details.environment_variables.as_ref(),
                                runner,
                                matrix.as_deref(),
                                target,
                            );
                        }
                    }
                    EnvironmentSource::Step(step) => env.block(
                        step.document,
                        step.step.environment_variables(),
                        runner,
                        matrix
                            .as_deref()
                            .filter(|_| matches!(step.owner, StepSequenceOwner::Job { .. })),
                        target,
                    ),
                    EnvironmentSource::UnknownCaller(..) => env.unknown(UnknownEnvironment::Caller),
                    EnvironmentSource::Write(step) => {
                        let at = location(step.document, step.step.span);
                        let Some(effects) = self.effects(step.reference()) else {
                            env.unknown(UnknownEnvironment::Action(at));
                            continue;
                        };
                        if effects.unread.is_some() || effects.scripts.is_empty() {
                            env.unknown(UnknownEnvironment::Script(at));
                        }
                        let mut outcomes = None::<ScriptEnvironment>;
                        for script in &effects.scripts {
                            let records = &script.environment;
                            let mut outcome = ScriptEnvironment::default();
                            for record in &records.records {
                                let span = record.name_in_script.as_ref().and_then(|range| {
                                    let StepExecution::RunScript(run) = &step.step.execution else {
                                        return None;
                                    };
                                    let start = ByteOffset::from_usize(range.start)?;
                                    let end = ByteOffset::from_usize(range.end)?;
                                    run.script_text
                                        .as_ref()?
                                        .source_map
                                        .source_span_of(Span::new(start, end)?)
                                });
                                outcome.set(
                                    EnvironmentVariable {
                                        name: record.name.clone(),
                                        always_set: !script.reading.runner_file_writes
                                            [record.starting_write]
                                            .conditional,
                                        values: Some(vec![record.value.clone()]),
                                        origins: vec![location(
                                            step.document,
                                            span.unwrap_or(step.step.span),
                                        )],
                                    },
                                    runner,
                                );
                            }
                            if records.completeness
                                == RunnerFileRecordsCompleteness::TextUnknownUntilRunTimeFollows
                            {
                                outcome.unknown(UnknownEnvironment::Script(at));
                            }
                            if let Some(other) = &mut outcomes {
                                other.merge(outcome);
                            } else {
                                outcomes = Some(outcome);
                            }
                        }
                        if let Some(outcome) = outcomes {
                            for mut variable in outcome.variables.into_values() {
                                variable.always_set = update.conditions.is_empty()
                                    && effects.always_sets(&variable.name);
                                env.set(variable, runner);
                            }
                            for reason in outcome.unknown_names {
                                env.unknown(reason);
                            }
                        }
                    }
                }
            }
            if let Some(other) = &mut combined {
                other.merge(env);
            } else {
                combined = Some(env);
            }
        }
        combined.unwrap_or_else(|| ScriptEnvironment {
            unknown_names: vec![UnknownEnvironment::Caller],
            ..ScriptEnvironment::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actionlint_workflow::model_queries::UndeterminedRunnerPlatform;

    #[test]
    fn merged_environments_compare_names_on_the_reading_platform() {
        let mut windows = ScriptEnvironment::default();
        let mut linux = ScriptEnvironment::default();
        let variable = |name: &str| EnvironmentVariable {
            name: name.to_owned(),
            always_set: true,
            values: None,
            origins: Vec::new(),
        };
        windows.set(variable("Path"), RunnerPlatform::Windows);
        linux.set(variable("Home"), RunnerPlatform::MacOsOrLinux);
        windows.merge(linux);
        assert!(windows.may_define("Path", RunnerPlatform::MacOsOrLinux));
        assert!(!windows.may_define("PATH", RunnerPlatform::MacOsOrLinux));
        assert!(windows.may_define("HOME", RunnerPlatform::Windows));
        assert!(windows.may_define(
            "home",
            RunnerPlatform::Undetermined(UndeterminedRunnerPlatform::RunsOnFromAnExpression)
        ));
    }
}
