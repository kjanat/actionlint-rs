use std::collections::BTreeSet;
use std::path::Path;

use actionlint_builtin_rules::invalid_environment_variable_name_wording;
use actionlint_diagnostic::DiagnosticWording;
use actionlint_github_actions_expressions::context_names::ContextName;
use actionlint_github_actions_expressions::expression_sites::ExpressionSite;
use actionlint_github_actions_expressions::syntax::Expression;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ProjectCallGraph;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::StepSite;
use actionlint_project_model::UndeterminedShell;
use actionlint_project_model::classify_named_file;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_project_model::step_shells::ShellInputOtherThanTheScriptFile;
use actionlint_project_model::step_shells::UncheckedScriptShell;
use actionlint_project_model::step_shells::UndeterminedShellArguments;
use actionlint_project_model::step_shells::UnknownStepShell;
use actionlint_project_model::step_shells::UnsupportedShellInvocation;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_project_model::typed_expressions::ExpressionOwner;
use actionlint_run_script_reading::EnvironmentVariableAccess;
use actionlint_run_script_reading::ScriptReaderChoice;
use actionlint_run_script_reading::ShellVariableName;
use actionlint_run_script_reading::UNCLOSED_OPENING_BRACE_LIMIT;
use actionlint_run_script_reading::UnlistedEnvironmentReadForm;
use actionlint_run_script_reading::distinct_script_reader_choices;
use actionlint_run_script_reading::read_script;
use actionlint_source_text::ByteOffset;
use actionlint_source_text::SourceText;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::AliasUseSite;
use actionlint_workflow_documents::model::Container;
use actionlint_workflow_documents::model::EnvironmentVariables;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::RunScriptStep;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepRunningJob;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model::Workflow;
use actionlint_workflow_documents::model_queries::RunnerPlatform;
use actionlint_workflow_documents::model_queries::UndeterminedRunnerPlatform;
use actionlint_workflow_documents::model_queries::runner_knowledge_of_job;

use indoc::formatdoc;

use crate::protocol::position_conversion::LANGUAGE_SERVER_COLUMN_UNIT;

/// The runner sets variables with these prefixes for the steps and actions it runs.
///
/// - `INPUT_`: [`Handler.cs`, line 185][inputs]
/// - `GITHUB_`: [`GitHubContext.cs`, line 60][github]
/// - `RUNNER_`: [`RunnerContext.cs`, line 13][runner]
/// - `ACTIONS_`: [`NodeScriptActionHandler.cs`, line 57][actions]
///
/// [inputs]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/Handler.cs#L185
/// [github]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/GitHubContext.cs#L60
/// [runner]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/RunnerContext.cs#L13
/// [actions]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/NodeScriptActionHandler.cs#L57
const PREFIXES_READ_BY_THE_RUNNER_AND_ACTIONS: [&str; 4] =
    ["INPUT_", "GITHUB_", "RUNNER_", "ACTIONS_"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameRole {
    Renamed,
    NewName,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefusalReason {
    NotDeclaredInThisFile,
    NameReadByTheRunner {
        role: NameRole,
        prefix: &'static str,
    },
    InvalidNewName(DiagnosticWording),
    NewNameIsNoShellVariableName {
        new_name: String,
    },
    NewNameTaken {
        new_name: String,
        line: u32,
    },
    DeclaringBlockTakesKeysFromAnExpression {
        line: u32,
    },
    BlockTakesKeysFromAnExpression {
        line: u32,
    },
    AnchorReusedOutsideTheScope {
        line: u32,
    },
    AliasedTextMeansDifferentVariables {
        line: u32,
    },
    ServiceContainerEnvironment {
        line: u32,
    },
    ScriptShellIsUnchecked {
        line: u32,
        shell: UncheckedScriptShell,
    },
    ScriptShellStopsBeforeTheScript {
        line: u32,
    },
    JobFailsOnItsEmptyDefaultShell {
        line: u32,
    },
    ScriptReadsNamesItCannotList {
        line: u32,
        form: UnlistedEnvironmentReadForm,
    },
    ScriptLanguageWithoutReader {
        line: u32,
        language: String,
    },
    ScriptSpellsTheNameInAnotherCase {
        line: u32,
        spelling: String,
    },
    ScriptComesFromAnExpression {
        line: u32,
    },
    ScriptAssignsTheVariable {
        line: u32,
    },
    ScriptNamesTheVariableInAnotherForm {
        line: u32,
    },
    ExpressionWritesTheNameIntoTheScript {
        line: u32,
    },
    ExpressionReadsTheWholeEnvironment {
        line: u32,
    },
    ExpressionReadsAComputedKey {
        line: u32,
    },
    ExpressionHasSyntaxErrors {
        line: u32,
    },
    ExpressionSpellsTheNameInAnotherCase {
        line: u32,
        spelling: String,
    },
    NameWrittenWithYamlEscapes {
        line: u32,
    },
    StepKindIsUndetermined {
        line: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameRefusal {
    pub variable: String,
    pub reason: RefusalReason,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentVariableRename {
    pub variable: String,
    pub span_at_cursor: Span,
    pub edits: Vec<Span>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockScope {
    Workflow,
    Job,
    Step,
    JobContainer,
    ServiceContainer,
}

#[derive(Debug, Clone, Copy)]
struct EnvironmentBlock<'project> {
    scope: BlockScope,
    variables: &'project Templated<EnvironmentVariables>,
}

enum DeclarationLookup {
    Declares {
        key_spans: Vec<Span>,
        takes_keys_from_an_expression: bool,
    },
    DoesNotDeclare,
    TakesKeysFromAnExpression,
}

impl EnvironmentBlock<'_> {
    fn lookup(&self, name: &str) -> DeclarationLookup {
        self.lookup_spelled(name, NameMatching::CaseSensitive)
    }

    fn lookup_spelled(&self, name: &str, matching: NameMatching) -> DeclarationLookup {
        let Templated::Literal(mapping) = self.variables else {
            return DeclarationLookup::TakesKeysFromAnExpression;
        };
        let mut key_spans = Vec::new();
        let mut takes_keys_from_an_expression = false;
        for entry in &mapping.value.entries {
            match entry {
                TemplatedMappingEntry::Named { name: key, .. }
                    if matching.names_match(&key.value, name) =>
                {
                    key_spans.push(key.span);
                }
                TemplatedMappingEntry::Named { .. } => {}
                TemplatedMappingEntry::ComputedName { .. }
                | TemplatedMappingEntry::Inserted { .. } => takes_keys_from_an_expression = true,
            }
        }
        match (key_spans.is_empty(), takes_keys_from_an_expression) {
            (false, _) => DeclarationLookup::Declares {
                key_spans,
                takes_keys_from_an_expression,
            },
            (true, true) => DeclarationLookup::TakesKeysFromAnExpression,
            (true, false) => DeclarationLookup::DoesNotDeclare,
        }
    }

    fn declares_any_of(&self, name: &str, target: &BTreeSet<Span>) -> bool {
        match self.lookup(name) {
            DeclarationLookup::Declares { key_spans, .. } => {
                key_spans.iter().any(|span| target.contains(span))
            }
            DeclarationLookup::DoesNotDeclare | DeclarationLookup::TakesKeysFromAnExpression => {
                false
            }
        }
    }
}

enum Reach {
    Target,
    Elsewhere,
    UndeterminedBlockBefore(Span),
}

fn reach(chain: &[EnvironmentBlock<'_>], name: &str, target: &BTreeSet<Span>) -> Reach {
    for (index, block) in chain.iter().enumerate() {
        match block.lookup(name) {
            DeclarationLookup::Declares { key_spans, .. } => {
                return if key_spans.iter().any(|span| target.contains(span)) {
                    Reach::Target
                } else {
                    Reach::Elsewhere
                };
            }
            DeclarationLookup::TakesKeysFromAnExpression => {
                let target_follows = chain
                    .iter()
                    .skip(index + 1)
                    .any(|later| later.declares_any_of(name, target));
                return if target_follows {
                    Reach::UndeterminedBlockBefore(block.variables.span())
                } else {
                    Reach::Elsewhere
                };
            }
            DeclarationLookup::DoesNotDeclare => {}
        }
    }
    Reach::Elsewhere
}

enum Binding {
    Declared(BTreeSet<Span>),
    UndeterminedBlock(Span),
    NotDeclared,
}

fn binding(chain: &[EnvironmentBlock<'_>], name: &str) -> Binding {
    binding_spelled(chain, name, NameMatching::CaseSensitive)
}

fn binding_spelled(chain: &[EnvironmentBlock<'_>], name: &str, matching: NameMatching) -> Binding {
    for block in chain {
        match block.lookup_spelled(name, matching) {
            DeclarationLookup::Declares { key_spans, .. } => {
                return Binding::Declared(key_spans.into_iter().collect());
            }
            DeclarationLookup::TakesKeysFromAnExpression => {
                return Binding::UndeterminedBlock(block.variables.span());
            }
            DeclarationLookup::DoesNotDeclare => {}
        }
    }
    Binding::NotDeclared
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MentionKind {
    ExpressionRead,
    ScriptRead,
    ScriptReadInAnotherForm,
    ScriptAssignment,
    NameWrittenWithYamlEscapes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NameMatching {
    CaseSensitive,
    CaseInsensitiveOnWindows,
}

impl NameMatching {
    fn names_match(self, declared: &str, mentioned: &str) -> bool {
        match self {
            Self::CaseSensitive => declared == mentioned,
            Self::CaseInsensitiveOnWindows => declared.eq_ignore_ascii_case(mentioned),
        }
    }
}

struct Mention<'project> {
    name: String,
    span: Span,
    kind: MentionKind,
    matching: NameMatching,
    chain: Vec<EnvironmentBlock<'project>>,
}

struct ScopedObstacle<'project> {
    chain: Vec<EnvironmentBlock<'project>>,
    span: Span,
    obstacle: Obstacle,
}

enum Obstacle {
    ScriptShellIsUnchecked(UncheckedScriptShell),
    ScriptShellStopsBeforeTheScript,
    JobFailsOnItsEmptyDefaultShell,
    ScriptReadsNamesItCannotList(UnlistedEnvironmentReadForm),
    ScriptLanguageWithoutReader(String),
    ScriptComesFromAnExpression,
    ExpressionReadsTheWholeEnvironment,
    ExpressionReadsAComputedKey,
    ExpressionHasSyntaxErrors,
    StepKindIsUndetermined,
}

struct ScriptText<'project> {
    text: String,
    span: Span,
    chain: Vec<EnvironmentBlock<'project>>,
}

struct EnvironmentIndex<'project> {
    source: &'project SourceText,
    blocks: Vec<EnvironmentBlock<'project>>,
    mentions: Vec<Mention<'project>>,
    obstacles: Vec<ScopedObstacle<'project>>,
    expression_text_in_scripts: Vec<ScriptText<'project>>,
    alias_uses: &'project [AliasUseSite],
}

pub fn environment_variable_rename(
    path: &Path,
    text: &str,
    cursor: ByteOffset,
    new_name: Option<&str>,
) -> Result<Option<EnvironmentVariableRename>, RenameRefusal> {
    let Some(project) = project_of(path, text) else {
        return Ok(None);
    };
    let graph_and_expressions = CallGraphAndTypedExpressions::new(&project);
    let Some(index) = project
        .documents()
        .first()
        .and_then(|document| EnvironmentIndex::of(document, &graph_and_expressions))
    else {
        return Ok(None);
    };
    let Some((variable, span_at_cursor, target)) = index.target_at(cursor)? else {
        return Ok(None);
    };
    let edits = index
        .edits(&variable, &target, new_name)
        .map_err(|reason| RenameRefusal {
            variable: variable.clone(),
            reason,
        })?;
    Ok(Some(EnvironmentVariableRename {
        variable,
        span_at_cursor,
        edits,
    }))
}

pub(crate) fn environment_variable_links<'project>(
    document: &'project ProjectDocument,
    graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
) -> Vec<(Span, Vec<Span>)> {
    let Some(index) = EnvironmentIndex::of(document, graph_and_expressions) else {
        return Vec::new();
    };
    index
        .mentions
        .iter()
        .filter(|mention| {
            matches!(
                mention.kind,
                MentionKind::ExpressionRead | MentionKind::ScriptRead
            )
        })
        .filter_map(|mention| {
            match binding_spelled(&mention.chain, &mention.name, mention.matching) {
                Binding::Declared(spans) => Some((
                    mention.span,
                    spans
                        .into_iter()
                        .map(|span| {
                            name_span_in_source(index.source, span, &mention.name).unwrap_or(span)
                        })
                        .collect(),
                )),
                Binding::UndeterminedBlock(_) | Binding::NotDeclared => None,
            }
        })
        .collect()
}

fn project_of(path: &Path, text: &str) -> Option<Project> {
    let segments: Vec<String> = path
        .iter()
        .map(|segment| segment.to_string_lossy().into_owned())
        .collect();
    let repository_path = segments
        .get(segments.len().saturating_sub(3)..)
        .unwrap_or_default()
        .join("/");
    let (kind, role) = classify_named_file(&repository_path);
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(path.to_string_lossy(), text, kind, role)
        .ok()?;
    Some(builder.build())
}

fn job_environment(job: &Job) -> Option<&Templated<EnvironmentVariables>> {
    match &job.kind {
        JobKind::StepRunning(step_running) => step_running.environment_variables.as_ref(),
        JobKind::ReusableWorkflowCall(_) => None,
    }
}

fn container_environment(
    container: &Templated<Container>,
) -> Option<&Templated<EnvironmentVariables>> {
    match container {
        Templated::Literal(container) => match &container.value {
            Container::Configured(configuration) => configuration.environment_variables.as_ref(),
            Container::Image(_) => None,
        },
        Templated::SingleExpression(_) | Templated::Interpolated(_) => None,
    }
}

fn job_container_environment(
    step_running: &StepRunningJob,
) -> Option<&Templated<EnvironmentVariables>> {
    step_running
        .container
        .as_ref()
        .and_then(container_environment)
}

fn block(
    scope: BlockScope,
    variables: Option<&Templated<EnvironmentVariables>>,
) -> Option<EnvironmentBlock<'_>> {
    variables.map(|variables| EnvironmentBlock { scope, variables })
}

/// A workflow's `env` reaches the jobs of its own file and no workflow they call.
///
/// For a workflow `env` variable read in a job of the file and in a called workflow, the caller
/// printed `[caller-value]` for the variable and the `env` context, and the callee printed
/// `[unset]` and `[]`.
fn job_chain<'project>(
    workflow: &'project Workflow,
    job: &'project Job,
) -> Vec<EnvironmentBlock<'project>> {
    [
        block(BlockScope::Job, job_environment(job)),
        block(
            BlockScope::Workflow,
            workflow.environment_variables.as_ref(),
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// A step evaluates its own `env` values against the `env` context that holds the job's variables,
/// and its other expressions against a context that also holds its own.
///
/// - [`StepsRunner.cs`, lines 104 to 124][step-environment]
///
/// [step-environment]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/StepsRunner.cs#L104-L124
fn step_expression_chain<'project>(
    site: &StepSite<'project>,
    evaluates_the_step_environment: bool,
) -> Vec<EnvironmentBlock<'project>> {
    let own = block(BlockScope::Step, site.step.environment_variables())
        .filter(|_| !evaluates_the_step_environment);
    let outer = match site.owner {
        StepSequenceOwner::Job { workflow, job } => job_chain(workflow, job),
        StepSequenceOwner::CompositeAction { .. } => Vec::new(),
    };
    own.into_iter().chain(outer).collect()
}

/// A job container receives its `env` when it is created, and each step runs in it through
/// `docker exec` with the step's environment, which takes precedence.
///
/// - the container `env`: [`DockerCommandManager.cs`, line 133][container-environment]
/// - the step environment: [`StepHost.cs`, line 211][step-environment]
///
/// [container-environment]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Container/DockerCommandManager.cs#L133
/// [step-environment]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/StepHost.cs#L211
fn shell_chain<'project>(site: &StepSite<'project>) -> Vec<EnvironmentBlock<'project>> {
    let mut chain = step_expression_chain(site, false);
    if let StepSequenceOwner::Job { job, .. } = site.owner
        && let JobKind::StepRunning(step_running) = &job.kind
    {
        chain.extend(block(
            BlockScope::JobContainer,
            job_container_environment(step_running),
        ));
    }
    chain
}

fn expression_chain<'project>(
    occurrence: &ExpressionOccurrence<'project>,
) -> Option<Vec<EnvironmentBlock<'project>>> {
    if !occurrence
        .site
        .availability()
        .allows_context(ContextName::Env)
    {
        return None;
    }
    let chain = match occurrence.owner {
        ExpressionOwner::Job { workflow, job } => job_chain(workflow, job),
        ExpressionOwner::Step(site) => step_expression_chain(
            &site,
            matches!(
                occurrence.site,
                ExpressionSite::JobStepEnvironmentVariables
                    | ExpressionSite::CompositeStepEnvironmentVariables
            ),
        ),
        ExpressionOwner::Workflow { .. } | ExpressionOwner::ActionManifest { .. } => Vec::new(),
    };
    Some(chain)
}

fn name_span_in_source(source: &SourceText, span: Span, name: &str) -> Option<Span> {
    let text = source
        .text()
        .get(span.start().to_usize()..span.end().to_usize())?;
    if text == name {
        return Some(span);
    }
    let inner_start = ByteOffset::new(span.start().to_u32() + 1);
    let quoted = ['\'', '"'].iter().any(|quote| {
        text.strip_prefix(*quote)
            .and_then(|rest| rest.strip_suffix(*quote))
            == Some(name)
    });
    quoted
        .then(|| {
            Span::new(
                inner_start,
                ByteOffset::new(inner_start.to_u32() + span.len() - 2),
            )
        })
        .flatten()
}

impl<'project> EnvironmentIndex<'project> {
    fn of(
        document: &'project ProjectDocument,
        graph_and_expressions: &CallGraphAndTypedExpressions<'project>,
    ) -> Option<Self> {
        let workflow = document.workflow();
        let alias_uses = match (workflow, document.action_manifest()) {
            (Some(workflow), _) => workflow.alias_uses.as_slice(),
            (None, Some(manifest)) => manifest.alias_uses.as_slice(),
            (None, None) => return None,
        };
        let mut index = Self {
            source: document.source(),
            blocks: Vec::new(),
            mentions: Vec::new(),
            obstacles: Vec::new(),
            expression_text_in_scripts: Vec::new(),
            alias_uses,
        };
        if let Some(workflow) = workflow {
            index.add_workflow_blocks(workflow);
        }
        let sites: Vec<StepSite<'project>> = graph_and_expressions
            .call_graph()
            .step_sites()
            .into_iter()
            .filter(|site| site.document.id() == document.id())
            .collect();
        for site in &sites {
            index
                .blocks
                .extend(block(BlockScope::Step, site.step.environment_variables()));
            index.add_step(graph_and_expressions.call_graph(), site);
        }
        for occurrence in graph_and_expressions.expressions().expression_occurrences() {
            if occurrence.document.id() == document.id() {
                index.add_expression(occurrence);
            }
        }
        Some(index)
    }

    fn add_workflow_blocks(&mut self, workflow: &'project Workflow) {
        self.blocks.extend(block(
            BlockScope::Workflow,
            workflow.environment_variables.as_ref(),
        ));
        for job in workflow.jobs.iter().flat_map(|jobs| &jobs.jobs) {
            self.blocks
                .extend(block(BlockScope::Job, job_environment(job)));
            let JobKind::StepRunning(step_running) = &job.kind else {
                continue;
            };
            self.blocks.extend(block(
                BlockScope::JobContainer,
                job_container_environment(step_running),
            ));
            let services = step_running
                .services
                .iter()
                .filter_map(|services| match services {
                    Templated::Literal(services) => Some(&services.value.entries),
                    Templated::SingleExpression(_) | Templated::Interpolated(_) => None,
                });
            for entry in services.flatten() {
                if let TemplatedMappingEntry::Named { value, .. } = entry {
                    self.blocks.extend(block(
                        BlockScope::ServiceContainer,
                        container_environment(value),
                    ));
                }
            }
        }
    }

    fn add_step(&mut self, call_graph: &ProjectCallGraph<'project>, site: &StepSite<'project>) {
        match &site.step.execution {
            StepExecution::RunScript(run) => self.add_run_script(call_graph, site, run),
            StepExecution::Ambiguous(_) | StepExecution::Undetermined => {
                self.obstacles.push(ScopedObstacle {
                    chain: shell_chain(site),
                    span: site.step.span,
                    obstacle: Obstacle::StepKindIsUndetermined,
                });
            }
            StepExecution::UsesAction(_)
            | StepExecution::WaitForBackgroundSteps(_)
            | StepExecution::WaitForAllBackgroundSteps(_)
            | StepExecution::CancelBackgroundStep(_) => {}
        }
    }

    fn add_run_script(
        &mut self,
        call_graph: &ProjectCallGraph<'project>,
        site: &StepSite<'project>,
        run: &'project RunScriptStep,
    ) {
        let chain = shell_chain(site);
        let (Some(script_value), Some(script)) = (&run.script, &run.script_text) else {
            return;
        };
        let script_span = script_value.span();
        if let Templated::SingleExpression(_) = script_value {
            self.obstacles.push(ScopedObstacle {
                chain,
                span: script_span,
                obstacle: Obstacle::ScriptComesFromAnExpression,
            });
            return;
        }
        let platform = match site.owner {
            StepSequenceOwner::Job { job, .. } => runner_knowledge_of_job(job).platform,
            StepSequenceOwner::CompositeAction { .. } => RunnerPlatform::Undetermined(
                UndeterminedRunnerPlatform::CompositeActionWithoutAKnownCaller,
            ),
        };
        let matching = match platform {
            RunnerPlatform::MacOsOrLinux => NameMatching::CaseSensitive,
            RunnerPlatform::Windows | RunnerPlatform::Undetermined(_) => {
                NameMatching::CaseInsensitiveOnWindows
            }
        };
        let source_span_of = |byte_range: std::ops::Range<usize>| {
            ByteOffset::from_usize(byte_range.start)
                .zip(ByteOffset::from_usize(byte_range.end))
                .and_then(|(start, end)| Span::new(start, end))
                .and_then(|span| script.source_map.source_span_of(span))
                .unwrap_or(script_span)
        };
        let possible_shells = call_graph.possible_shells_of_step(site);
        if possible_shells.is_empty() {
            self.obstacles.push(ScopedObstacle {
                chain,
                span: script_span,
                obstacle: Obstacle::JobFailsOnItsEmptyDefaultShell,
            });
            return;
        }
        for choice in distinct_script_reader_choices(&possible_shells, &CustomShells::default()) {
            let language = match choice {
                ScriptReaderChoice::ReadsTheScriptAs(language) => language,
                ScriptReaderChoice::ShellStopsBeforeTheScript => {
                    self.obstacles.push(ScopedObstacle {
                        chain: chain.clone(),
                        span: script_span,
                        obstacle: Obstacle::ScriptShellStopsBeforeTheScript,
                    });
                    continue;
                }
                ScriptReaderChoice::LanguageWithoutReader { language, .. } => {
                    self.obstacles.push(ScopedObstacle {
                        chain: chain.clone(),
                        span: script_span,
                        obstacle: Obstacle::ScriptLanguageWithoutReader(language.to_string()),
                    });
                    continue;
                }
                ScriptReaderChoice::Unread(unchecked) => {
                    self.obstacles.push(ScopedObstacle {
                        chain: chain.clone(),
                        span: script_span,
                        obstacle: Obstacle::ScriptShellIsUnchecked(unchecked),
                    });
                    continue;
                }
            };
            let reading = read_script(&script.text, language);
            for unlisted in reading.unlisted_environment_reads {
                self.obstacles.push(ScopedObstacle {
                    chain: chain.clone(),
                    span: source_span_of(unlisted.byte_range),
                    obstacle: Obstacle::ScriptReadsNamesItCannotList(unlisted.form.clone()),
                });
            }
            for mention in reading.environment_variables {
                let source_span = source_span_of(mention.name_byte_range);
                let kind = match mention.access {
                    EnvironmentVariableAccess::Read
                        if name_span_in_source(self.source, source_span, &mention.name)
                            == Some(source_span) =>
                    {
                        MentionKind::ScriptRead
                    }
                    EnvironmentVariableAccess::Read => MentionKind::NameWrittenWithYamlEscapes,
                    EnvironmentVariableAccess::Set => MentionKind::ScriptAssignment,
                    EnvironmentVariableAccess::OtherForm
                    | EnvironmentVariableAccess::ReadWithEscapedSpelling => {
                        MentionKind::ScriptReadInAnotherForm
                    }
                };
                self.mentions.push(Mention {
                    name: mention.name,
                    span: source_span,
                    kind,
                    matching,
                    chain: chain.clone(),
                });
            }
        }
    }

    fn add_expression(&mut self, occurrence: &ExpressionOccurrence<'project>) {
        let embedded = occurrence.expression;
        if let (
            ExpressionSite::JobStepRunScript | ExpressionSite::CompositeStepRunScript,
            ExpressionOwner::Step(site),
        ) = (occurrence.site, occurrence.owner)
        {
            for expression in embedded.expression.self_and_descendants_in_preorder() {
                if let ExpressionKind::StringLiteral(text) = &expression.kind {
                    self.expression_text_in_scripts.push(ScriptText {
                        text: text.clone(),
                        span: embedded
                            .source_span_of(expression.span)
                            .unwrap_or(embedded.delimited_span),
                        chain: shell_chain(&site),
                    });
                }
            }
        }
        let Some(chain) = expression_chain(occurrence) else {
            return;
        };
        if !embedded.syntax_errors.is_empty() {
            self.obstacles.push(ScopedObstacle {
                chain: chain.clone(),
                span: embedded.delimited_span,
                obstacle: Obstacle::ExpressionHasSyntaxErrors,
            });
        }
        let mut consumed: BTreeSet<Span> = BTreeSet::new();
        for expression in embedded.expression.self_and_descendants_in_preorder() {
            let (receiver, read) = if let ExpressionKind::PropertyDereference {
                receiver,
                property,
            } = &expression.kind
            {
                (receiver, Some((property.spelling.clone(), property.span)))
            } else if let ExpressionKind::IndexAccess { operand, index } = &expression.kind {
                (operand, string_literal_read(index))
            } else {
                continue;
            };
            if !is_environment_context(receiver) {
                continue;
            }
            consumed.insert(receiver.span);
            let span = embedded
                .source_span_of(expression.span)
                .unwrap_or(embedded.delimited_span);
            let Some((name, name_span)) = read else {
                self.obstacles.push(ScopedObstacle {
                    chain: chain.clone(),
                    span,
                    obstacle: Obstacle::ExpressionReadsAComputedKey,
                });
                continue;
            };
            let source_span = embedded.source_span_of(name_span).unwrap_or(span);
            let kind = if name_span_in_source(self.source, source_span, &name) == Some(source_span)
            {
                MentionKind::ExpressionRead
            } else {
                MentionKind::NameWrittenWithYamlEscapes
            };
            self.mentions.push(Mention {
                name,
                span: source_span,
                kind,
                matching: NameMatching::CaseInsensitiveOnWindows,
                chain: chain.clone(),
            });
        }
        for expression in embedded.expression.self_and_descendants_in_preorder() {
            if is_environment_context(expression) && !consumed.contains(&expression.span) {
                self.obstacles.push(ScopedObstacle {
                    chain: chain.clone(),
                    span: embedded
                        .source_span_of(expression.span)
                        .unwrap_or(embedded.delimited_span),
                    obstacle: Obstacle::ExpressionReadsTheWholeEnvironment,
                });
            }
        }
    }

    fn line_of(&self, span: Span) -> u32 {
        self.source
            .line_column(span.start(), LANGUAGE_SERVER_COLUMN_UNIT)
            .map_or(0, |position| position.one_based_line)
    }

    fn key_at(&self, cursor: ByteOffset) -> Option<(String, Span, BTreeSet<Span>)> {
        for environment in &self.blocks {
            let Templated::Literal(mapping) = environment.variables else {
                continue;
            };
            for entry in &mapping.value.entries {
                let TemplatedMappingEntry::Named { name, .. } = entry else {
                    continue;
                };
                if name.span.start() <= cursor && cursor <= name.span.end() {
                    let DeclarationLookup::Declares { key_spans, .. } =
                        environment.lookup(&name.value)
                    else {
                        continue;
                    };
                    return Some((
                        name.value.clone(),
                        name.span,
                        key_spans.into_iter().collect(),
                    ));
                }
            }
        }
        None
    }

    fn target_at(
        &self,
        cursor: ByteOffset,
    ) -> Result<Option<(String, Span, BTreeSet<Span>)>, RenameRefusal> {
        if let Some((name, key_span, target)) = self.key_at(cursor) {
            let span = name_span_in_source(self.source, key_span, &name).unwrap_or(key_span);
            return Ok(Some((name, span, target)));
        }
        let Some(mention) = self.mentions.iter().find(|mention| {
            matches!(
                mention.kind,
                MentionKind::ExpressionRead | MentionKind::ScriptRead
            ) && mention.span.start() <= cursor
                && cursor <= mention.span.end()
        }) else {
            return Ok(None);
        };
        let refusal = |reason| RenameRefusal {
            variable: mention.name.clone(),
            reason,
        };
        match binding(&mention.chain, &mention.name) {
            Binding::Declared(target) => Ok(Some((mention.name.clone(), mention.span, target))),
            Binding::UndeterminedBlock(block_span) => {
                Err(refusal(RefusalReason::BlockTakesKeysFromAnExpression {
                    line: self.line_of(block_span),
                }))
            }
            Binding::NotDeclared => Err(refusal(RefusalReason::NotDeclaredInThisFile)),
        }
    }

    fn reached(
        &self,
        chain: &[EnvironmentBlock<'_>],
        name: &str,
        target: &BTreeSet<Span>,
    ) -> Result<bool, RefusalReason> {
        match reach(chain, name, target) {
            Reach::Target => Ok(true),
            Reach::Elsewhere => Ok(false),
            Reach::UndeterminedBlockBefore(block_span) => {
                Err(RefusalReason::BlockTakesKeysFromAnExpression {
                    line: self.line_of(block_span),
                })
            }
        }
    }

    fn edits(
        &self,
        name: &str,
        target: &BTreeSet<Span>,
        new_name: Option<&str>,
    ) -> Result<Vec<Span>, RefusalReason> {
        if let Some(prefix) = reserved_prefix(name) {
            return Err(RefusalReason::NameReadByTheRunner {
                role: NameRole::Renamed,
                prefix,
            });
        }
        let declaring: Vec<&EnvironmentBlock<'project>> = self
            .blocks
            .iter()
            .filter(|environment| environment.declares_any_of(name, target))
            .collect();
        self.check_declaring_blocks(name, target, &declaring)?;
        let mut edits: BTreeSet<Span> = BTreeSet::new();
        for span in target {
            let line = self.line_of(*span);
            let name_span = name_span_in_source(self.source, *span, name)
                .ok_or(RefusalReason::NameWrittenWithYamlEscapes { line })?;
            edits.insert(name_span);
        }
        let mut renamed_chains: Vec<&[EnvironmentBlock<'project>]> = Vec::new();
        let mut spans_elsewhere: BTreeSet<Span> = BTreeSet::new();
        for mention in &self.mentions {
            let same_name = mention.name == name;
            let other_case = mention.matching == NameMatching::CaseInsensitiveOnWindows
                && !same_name
                && mention.name.eq_ignore_ascii_case(name);
            if !same_name && !other_case {
                continue;
            }
            if !self.reached(&mention.chain, name, target)? {
                if same_name {
                    spans_elsewhere.insert(mention.span);
                }
                continue;
            }
            let line = self.line_of(mention.span);
            match (other_case, mention.kind) {
                (true, MentionKind::ExpressionRead) => {
                    return Err(RefusalReason::ExpressionSpellsTheNameInAnotherCase {
                        line,
                        spelling: mention.name.clone(),
                    });
                }
                (true, _) => {
                    return Err(RefusalReason::ScriptSpellsTheNameInAnotherCase {
                        line,
                        spelling: mention.name.clone(),
                    });
                }
                (false, MentionKind::ExpressionRead | MentionKind::ScriptRead) => {
                    edits.insert(mention.span);
                    renamed_chains.push(&mention.chain);
                }
                (false, MentionKind::ScriptReadInAnotherForm) => {
                    return Err(RefusalReason::ScriptNamesTheVariableInAnotherForm { line });
                }
                (false, MentionKind::ScriptAssignment) => {
                    return Err(RefusalReason::ScriptAssignsTheVariable { line });
                }
                (false, MentionKind::NameWrittenWithYamlEscapes) => {
                    return Err(RefusalReason::NameWrittenWithYamlEscapes { line });
                }
            }
        }
        if let Some(span) = spans_elsewhere.intersection(&edits).next() {
            return Err(RefusalReason::AliasedTextMeansDifferentVariables {
                line: self.line_of(*span),
            });
        }
        for scoped in &self.obstacles {
            if let Obstacle::ScriptReadsNamesItCannotList(
                UnlistedEnvironmentReadForm::NamesWithPrefix(prefix),
            ) = &scoped.obstacle
                && !name.starts_with(prefix.as_str())
                && !new_name.is_some_and(|new_name| new_name.starts_with(prefix.as_str()))
            {
                continue;
            }
            if self.reached(&scoped.chain, name, target)? {
                return Err(self.obstacle_reason(scoped));
            }
        }
        for script_text in &self.expression_text_in_scripts {
            if script_text.text.contains(name) && self.reached(&script_text.chain, name, target)? {
                return Err(RefusalReason::ExpressionWritesTheNameIntoTheScript {
                    line: self.line_of(script_text.span),
                });
            }
        }
        if let Some(new_name) = new_name {
            self.check_new_name(name, target, new_name, &declaring, &renamed_chains)?;
        }
        Ok(edits.into_iter().collect())
    }

    fn check_declaring_blocks(
        &self,
        name: &str,
        target: &BTreeSet<Span>,
        declaring: &[&EnvironmentBlock<'project>],
    ) -> Result<(), RefusalReason> {
        for environment in declaring {
            let line = self.line_of(environment.variables.span());
            if let DeclarationLookup::Declares {
                takes_keys_from_an_expression: true,
                ..
            } = environment.lookup(name)
            {
                return Err(RefusalReason::DeclaringBlockTakesKeysFromAnExpression { line });
            }
            match environment.scope {
                BlockScope::ServiceContainer => {
                    return Err(RefusalReason::ServiceContainerEnvironment { line });
                }
                BlockScope::Workflow
                | BlockScope::Job
                | BlockScope::Step
                | BlockScope::JobContainer => {}
            }
        }
        let alias_uses = self
            .alias_uses
            .iter()
            .filter(|alias_use| {
                target
                    .iter()
                    .any(|span| alias_use.anchored_node.contains_span(*span))
            })
            .count();
        if alias_uses > 0 && declaring.len() != alias_uses + 1 {
            let first = target
                .iter()
                .next()
                .copied()
                .unwrap_or(Span::empty_at(ByteOffset::new(0)));
            return Err(RefusalReason::AnchorReusedOutsideTheScope {
                line: self.line_of(first),
            });
        }
        Ok(())
    }

    fn obstacle_reason(&self, scoped: &ScopedObstacle<'_>) -> RefusalReason {
        let line = self.line_of(scoped.span);
        match &scoped.obstacle {
            Obstacle::ScriptShellIsUnchecked(shell) => RefusalReason::ScriptShellIsUnchecked {
                line,
                shell: shell.clone(),
            },
            Obstacle::ScriptShellStopsBeforeTheScript => {
                RefusalReason::ScriptShellStopsBeforeTheScript { line }
            }
            Obstacle::JobFailsOnItsEmptyDefaultShell => {
                RefusalReason::JobFailsOnItsEmptyDefaultShell { line }
            }
            Obstacle::ScriptReadsNamesItCannotList(form) => {
                RefusalReason::ScriptReadsNamesItCannotList {
                    line,
                    form: form.clone(),
                }
            }
            Obstacle::ScriptComesFromAnExpression => {
                RefusalReason::ScriptComesFromAnExpression { line }
            }
            Obstacle::ScriptLanguageWithoutReader(language) => {
                RefusalReason::ScriptLanguageWithoutReader {
                    line,
                    language: language.clone(),
                }
            }
            Obstacle::ExpressionReadsTheWholeEnvironment => {
                RefusalReason::ExpressionReadsTheWholeEnvironment { line }
            }
            Obstacle::ExpressionReadsAComputedKey => {
                RefusalReason::ExpressionReadsAComputedKey { line }
            }
            Obstacle::ExpressionHasSyntaxErrors => {
                RefusalReason::ExpressionHasSyntaxErrors { line }
            }
            Obstacle::StepKindIsUndetermined => RefusalReason::StepKindIsUndetermined { line },
        }
    }

    fn check_new_name(
        &self,
        name: &str,
        target: &BTreeSet<Span>,
        new_name: &str,
        declaring: &[&EnvironmentBlock<'project>],
        renamed_chains: &[&[EnvironmentBlock<'project>]],
    ) -> Result<(), RefusalReason> {
        if let Some(wording) = invalid_environment_variable_name_wording(new_name) {
            return Err(RefusalReason::InvalidNewName(wording));
        }
        let Ok(new_name) = ShellVariableName::parse(new_name) else {
            return Err(RefusalReason::NewNameIsNoShellVariableName {
                new_name: new_name.to_owned(),
            });
        };
        let new_name = new_name.as_str();
        if let Some(prefix) = reserved_prefix(new_name) {
            return Err(RefusalReason::NameReadByTheRunner {
                role: NameRole::NewName,
                prefix,
            });
        }
        let taken = |span: Span| RefusalReason::NewNameTaken {
            new_name: new_name.to_owned(),
            line: self.line_of(span),
        };
        for environment in declaring {
            if let DeclarationLookup::Declares { key_spans, .. } = environment.lookup(new_name)
                && let Some(span) = key_spans.first()
            {
                return Err(taken(*span));
            }
        }
        for chain in renamed_chains {
            match binding(chain, new_name) {
                Binding::Declared(spans) => {
                    let span = spans
                        .first()
                        .copied()
                        .unwrap_or(Span::empty_at(ByteOffset::new(0)));
                    return Err(taken(span));
                }
                Binding::UndeterminedBlock(block_span) => return Err(taken(block_span)),
                Binding::NotDeclared => {}
            }
        }
        for mention in &self.mentions {
            if mention.name == new_name && self.reached(&mention.chain, name, target)? {
                return Err(taken(mention.span));
            }
        }
        Ok(())
    }
}

fn string_literal_read(index: &Expression) -> Option<(String, Span)> {
    let ExpressionKind::StringLiteral(name) = &index.kind else {
        return None;
    };
    let inner = Span::new(
        ByteOffset::new(index.span.start().to_u32() + 1),
        ByteOffset::new(index.span.end().to_u32().saturating_sub(1)),
    )?;
    Some((name.clone(), inner))
}

fn shell_input_other_than_the_script_file_reason(
    input: ShellInputOtherThanTheScriptFile,
) -> &'static str {
    match input {
        ShellInputOtherThanTheScriptFile::ScriptPathAsTheCommandString => {
            ", where the step passes the script path as the command string"
        }
        ShellInputOtherThanTheScriptFile::CommandStringOtherThanTheScriptPath => {
            ", where the shell runs the command string after -c in place of the script"
        }
        ShellInputOtherThanTheScriptFile::StandardInput => {
            ", where the shell reads its commands from standard input"
        }
        ShellInputOtherThanTheScriptFile::ScriptFileOtherThanTheScriptPath => {
            ", where the shell runs the file named before {0} in place of the script"
        }
        ShellInputOtherThanTheScriptFile::NoOperand => ", whose arguments hold no {0}",
        ShellInputOtherThanTheScriptFile::HelpOrVersionOutput => {
            ", where --help or --version makes the shell exit before the script"
        }
        ShellInputOtherThanTheScriptFile::ProgramFromAnInterpreterOption => {
            ", where an option hands the interpreter a program in place of the script"
        }
    }
}

fn undetermined_platform_reason(reason: UndeterminedRunnerPlatform) -> &'static str {
    match reason {
        UndeterminedRunnerPlatform::JobCallsAReusableWorkflow => {
            "and its job calls a reusable workflow"
        }
        UndeterminedRunnerPlatform::JobWithoutRunsOn => "and its job has no runs-on",
        UndeterminedRunnerPlatform::RunsOnFromAnExpression => {
            "whose platform depends on a runs-on expression"
        }
        UndeterminedRunnerPlatform::RunsOnLabelsWithoutAKnownPlatform => {
            "whose runs-on labels name no known platform"
        }
        UndeterminedRunnerPlatform::RunsOnLabelsOfDifferentPlatforms => {
            "whose runs-on labels name Windows and Linux or macOS"
        }
        UndeterminedRunnerPlatform::CompositeActionWithoutAKnownCaller => {
            "which the caller of the composite action chooses"
        }
        UndeterminedRunnerPlatform::WorkflowDefaultsForEveryJob => {
            "which differs between the jobs under workflow defaults"
        }
    }
}

fn unchecked_shell_description(shell: &UncheckedScriptShell) -> String {
    match shell {
        UncheckedScriptShell::UnsupportedInvocation { command, reason } => match reason {
            UnsupportedShellInvocation::UnrecognizedInterpreter => {
                format!(
                    "runs under shell \"{command}\", whose script language the server does not know"
                )
            }
            UnsupportedShellInvocation::RunBlockIsNotReadAsScriptFile(input) => format!(
                "runs under shell \"{command}\"{}",
                shell_input_other_than_the_script_file_reason(*input)
            ),
            UnsupportedShellInvocation::UndeterminedArguments(
                UndeterminedShellArguments::TemplateExpression,
            ) => format!("runs under shell \"{command}\", whose arguments hold an expression"),
            UnsupportedShellInvocation::UndeterminedArguments(
                UndeterminedShellArguments::SingleQuoteOutsideUnixArgumentRules,
            ) => format!(
                "runs under shell \"{command}\" outside Linux and macOS runners, where the program decides the meaning of single quotes"
            ),
            UnsupportedShellInvocation::UndeterminedArguments(
                UndeterminedShellArguments::OptionOutsideTheInterpreterTable,
            ) => format!(
                "runs under shell \"{command}\", whose options lie outside the options the server knows for that shell"
            ),
        },
        UncheckedScriptShell::UnknownCommand(UnknownStepShell::SelectedByExpression) => {
            "runs under a shell chosen by an expression".to_owned()
        }
        UncheckedScriptShell::UnknownCommand(
            UnknownStepShell::RunnerDefaultOnUndeterminedPlatform(reason),
        ) => format!(
            "runs in the default shell of its runner, {}",
            undetermined_platform_reason(*reason)
        ),
        UncheckedScriptShell::UnknownCommand(UnknownStepShell::Undetermined(
            UndeterminedShell::RunDefaultsWrittenAsExpression,
        )) => "runs under run defaults written as an expression".to_owned(),
        UncheckedScriptShell::UnknownCommand(
            UnknownStepShell::DefaultInAnUndeterminedJobContainer,
        ) => "runs in a job whose container image is an expression or missing".to_owned(),
        UncheckedScriptShell::UnknownCommand(UnknownStepShell::Undetermined(
            UndeterminedShell::CompositeStepWithoutShell,
        )) => "belongs to a composite action step without a shell".to_owned(),
    }
}

fn unlisted_read_description(form: &UnlistedEnvironmentReadForm) -> String {
    match form {
        UnlistedEnvironmentReadForm::NamesWithPrefix(prefix) => {
            format!("lists the variables whose names start with \"{prefix}\"")
        }
        UnlistedEnvironmentReadForm::ComputedName => {
            "reads a variable by a computed name".to_owned()
        }
        UnlistedEnvironmentReadForm::WholeEnvironment => "reads the whole environment".to_owned(),
        UnlistedEnvironmentReadForm::EvaluatedCode => "evaluates code built at run time".to_owned(),
        UnlistedEnvironmentReadForm::IndirectExpansion => {
            "expands a variable whose name another variable holds".to_owned()
        }
        UnlistedEnvironmentReadForm::EnvironmentListingCommand => {
            "runs a command that lists the environment".to_owned()
        }
        UnlistedEnvironmentReadForm::UnsetOfAComputedName => {
            "unsets a variable whose name is computed".to_owned()
        }
        UnlistedEnvironmentReadForm::AssignmentToAComputedName(builtin) => {
            format!("assigns a variable whose name is computed with \"{builtin}\"")
        }
        UnlistedEnvironmentReadForm::NestingDeeperThanTheReaderFollows => {
            "nests commands deeper than the reader follows".to_owned()
        }
        UnlistedEnvironmentReadForm::ScriptFailsToParse { message } => {
            format!("fails to parse: {message}")
        }
        UnlistedEnvironmentReadForm::UnclosedOpeningBracesPastTheReadingLimit => format!(
            "leaves more than {UNCLOSED_OPENING_BRACE_LIMIT} opening braces unclosed, too many to read"
        ),
    }
}

fn is_environment_context(expression: &Expression) -> bool {
    matches!(
        &expression.kind,
        ExpressionKind::ContextAccess(identifier) if identifier.case_insensitive_name() == "env"
    )
}

fn reserved_prefix(name: &str) -> Option<&'static str> {
    PREFIXES_READ_BY_THE_RUNNER_AND_ACTIONS
        .into_iter()
        .find(|prefix| name.starts_with(prefix))
}

pub fn refusal_message(refusal: &RenameRefusal) -> String {
    let wording = refusal_wording(refusal);
    let statement = wording.statement();
    match wording.help() {
        Some(help) => formatdoc! {r#"
            {statement}

            help: {help}"#},
        None => statement.to_owned(),
    }
}

fn refusal_wording(refusal: &RenameRefusal) -> DiagnosticWording {
    let variable = &refusal.variable;
    let by_hand = format!("rename \"{variable}\" by hand where you know every reader");
    let fix_then_rename = "fix it, then rename again";
    match &refusal.reason {
        RefusalReason::NotDeclaredInThisFile => DiagnosticWording::stating(format!(
            "no env block of this file declares \"{variable}\""
        ))
        .with_help("rename a variable at its declaration or at a use of a declared variable"),
        RefusalReason::NameReadByTheRunner { role, prefix } => {
            let statement = format!(
                "the runner and actions read variables whose names start with \"{prefix}\""
            );
            match role {
                NameRole::Renamed => DiagnosticWording::stating(statement).with_help(by_hand),
                NameRole::NewName => DiagnosticWording::stating(statement)
                    .with_help(format!("choose a new name without the prefix \"{prefix}\"")),
            }
        }
        RefusalReason::InvalidNewName(wording) => wording.clone(),
        RefusalReason::NewNameIsNoShellVariableName { new_name } => {
            DiagnosticWording::stating(format!(
                "a shell reads \"{new_name}\" as something other than one variable name"
            ))
            .with_help(
                "a name starts with an ASCII letter or \"_\" and continues with ASCII letters, digits and \"_\"",
            )
        }
        RefusalReason::NewNameTaken { new_name, line } => DiagnosticWording::stating(format!(
            "\"{new_name}\" is already declared or read on line {line}, where \"{variable}\" is visible"
        ))
        .with_help("choose a name that is free wherever the variable is visible"),
        RefusalReason::DeclaringBlockTakesKeysFromAnExpression { line } => {
            DiagnosticWording::stating(format!(
                "the env block on line {line} also takes keys from an expression"
            ))
            .with_help("write every key of that block as text")
        }
        RefusalReason::BlockTakesKeysFromAnExpression { line } => {
            DiagnosticWording::stating(format!(
                "the env block on line {line} takes keys from an expression and may declare \"{variable}\""
            ))
            .with_help("write every key of that block as text")
        }
        RefusalReason::AnchorReusedOutsideTheScope { line } => DiagnosticWording::stating(
            format!("the YAML anchor around line {line} is reused where the rename cannot follow it"),
        )
        .with_help("copy the anchored content to each place that reuses it"),
        RefusalReason::AliasedTextMeansDifferentVariables { line } => {
            DiagnosticWording::stating(format!(
                "the text on line {line} is reused through a YAML alias, and \"{variable}\" in it means different variables"
            ))
            .with_help("copy the anchored content to each place that reuses it")
        }
        RefusalReason::ServiceContainerEnvironment { line } => DiagnosticWording::stating(
            format!("the service container on line {line} passes its env to the program of its image"),
        )
        .with_help(by_hand),
        RefusalReason::ScriptShellIsUnchecked { line, shell } => {
            DiagnosticWording::stating(format!(
                "the run script on line {line} {}",
                unchecked_shell_description(shell)
            ))
            .with_help(by_hand)
        }
        RefusalReason::ScriptShellStopsBeforeTheScript { line } => {
            DiagnosticWording::stating(format!(
                "the run script on line {line} runs under a shell whose arguments stop it before it reads the script"
            ))
            .with_help("fix the shell, then rename again")
        }
        RefusalReason::JobFailsOnItsEmptyDefaultShell { line } => {
            DiagnosticWording::stating(format!(
                "the run script on line {line} never runs, and its job fails on an empty default shell"
            ))
            .with_help("fix the shell, then rename again")
        }
        RefusalReason::ScriptLanguageWithoutReader { line, language } => {
            DiagnosticWording::stating(format!(
                "the run script on line {line} is in {language}, a language without a reader"
            ))
            .with_help(by_hand)
        }
        RefusalReason::ScriptReadsNamesItCannotList { line, form } => {
            let wording = DiagnosticWording::stating(format!(
                "the run script on line {line} {}",
                unlisted_read_description(form)
            ));
            if let UnlistedEnvironmentReadForm::ScriptFailsToParse { .. } = form {
                wording.with_help(fix_then_rename)
            } else {
                wording.with_help(by_hand)
            }
        }
        RefusalReason::ScriptSpellsTheNameInAnotherCase { line, spelling } => {
            DiagnosticWording::stating(format!(
                "the run script on line {line} names \"{spelling}\", and Windows runners match it to \"{variable}\""
            ))
            .with_help(format!("write \"{variable}\" in the script"))
        }
        RefusalReason::ScriptComesFromAnExpression { line } => DiagnosticWording::stating(
            format!("the run script on line {line} comes from an expression"),
        )
        .with_help(by_hand),
        RefusalReason::ScriptAssignsTheVariable { line } => DiagnosticWording::stating(format!(
            "the run script on line {line} assigns or declares \"{variable}\""
        ))
        .with_help(by_hand),
        RefusalReason::ScriptNamesTheVariableInAnotherForm { line } => {
            DiagnosticWording::stating(format!(
                "the run script on line {line} names \"{variable}\" in a form the server cannot rename"
            ))
            .with_help(by_hand)
        }
        RefusalReason::ExpressionWritesTheNameIntoTheScript { line } => {
            DiagnosticWording::stating(format!(
                "an expression on line {line} writes \"{variable}\" into the run script as text"
            ))
            .with_help(by_hand)
        }
        RefusalReason::ExpressionReadsTheWholeEnvironment { line } => {
            DiagnosticWording::stating(format!(
                "the expression on line {line} reads the whole env context"
            ))
            .with_help(format!("read each variable by name, as in env.{variable}"))
        }
        RefusalReason::ExpressionReadsAComputedKey { line } => DiagnosticWording::stating(
            format!("the expression on line {line} reads env with a computed key"),
        )
        .with_help(format!("read each variable by name, as in env.{variable}")),
        RefusalReason::ExpressionHasSyntaxErrors { line } => DiagnosticWording::stating(format!(
            "the expression on line {line} has syntax errors"
        ))
        .with_help(fix_then_rename),
        RefusalReason::ExpressionSpellsTheNameInAnotherCase { line, spelling } => {
            DiagnosticWording::stating(format!(
                "the expression on line {line} reads env.{spelling}, and Windows runners match it to \"{variable}\""
            ))
            .with_help(format!("write env.{variable}"))
        }
        RefusalReason::NameWrittenWithYamlEscapes { line } => DiagnosticWording::stating(format!(
            "\"{variable}\" on line {line} is written with YAML escapes"
        ))
        .with_help("write the name as plain text"),
        RefusalReason::StepKindIsUndetermined { line } => DiagnosticWording::stating(format!(
            "the step on line {line} has both or neither of run and uses"
        ))
        .with_help(fix_then_rename),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_literal_shell_with_an_expression_in_its_arguments_is_named() {
        similar_asserts::assert_eq!(
            actual: unchecked_shell_description(&UncheckedScriptShell::UnsupportedInvocation {
                command: "bash ${{ vars.FLAGS }} {0}".to_owned(),
                reason: UnsupportedShellInvocation::UndeterminedArguments(
                    UndeterminedShellArguments::TemplateExpression,
                ),
            }),
            expected: "runs under shell \"bash ${{ vars.FLAGS }} {0}\", whose arguments hold an expression"
        );
    }
}
