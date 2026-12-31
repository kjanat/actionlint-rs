use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_expressions::string_alternatives::template_string_alternatives;
use actionlint_expressions::syntax::parse_expression;
use actionlint_expressions::syntax::scan_template_expressions;
use actionlint_linter::interface::ScopeOwner;
use actionlint_linter::interface::Subject;
use actionlint_linter::subjects::Step as StepSubject;
use actionlint_semantic::DocumentId;
use actionlint_semantic::EffectiveShell;
use actionlint_semantic::EnvironmentTarget;
use actionlint_semantic::MatrixOfJob;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectDocument;
use actionlint_semantic::SettingOrigin;
use actionlint_semantic::StepEnvironments;
use actionlint_semantic::StepReference;
use actionlint_semantic::UnknownEnvironment;
use actionlint_semantic::UsesLocation;
use actionlint_semantic::expressions::CallGraphAndTypedExpressions;
use actionlint_semantic::shells::CustomShells;
use actionlint_semantic::shells::ScriptLanguage;
use actionlint_semantic::shells::ShFamilyShellInput;
use actionlint_semantic::shells::ShellDialect;
use actionlint_semantic::shells::ShellInputOtherThanTheScriptFile;
use actionlint_semantic::shells::ShellOptionGroup;
use actionlint_semantic::shells::ShellOptionSetting;
use actionlint_semantic::shells::ShellOptionState;
use actionlint_semantic::shells::ShellOutcome;
use actionlint_semantic::shells::StepShellCommand;
use actionlint_semantic::shells::StepShellOrigin;
use actionlint_semantic::shells::UndeterminedShellArguments;
use actionlint_semantic::shells::UnknownScriptLanguageReason;
use actionlint_semantic::shells::UnsupportedShellInvocation;
use actionlint_semantic::shells::possible_shells_on_runner;
use actionlint_semantic::shells::runtime_names;
use actionlint_semantic::shells::shell_outcomes;
use actionlint_workflow::model::AliasUseSite;
use actionlint_workflow::model::DocumentKind;
use actionlint_workflow::model::Job;
use actionlint_workflow::model::JobKind;
use actionlint_workflow::model::Spanned;
use actionlint_workflow::model::Step;
use actionlint_workflow::model::StepExecution;
use actionlint_workflow::model::StepSequenceOwner;
use actionlint_workflow::model::Templated;
use actionlint_workflow::model::TextSourceOrigin;
use actionlint_workflow::model::TextWithSourceMap;
use actionlint_workflow::model_queries::RunnerHosting;
use actionlint_workflow::model_queries::RunnerKnowledge;
use actionlint_workflow::model_queries::RunnerLabelsOfCombination;
use actionlint_workflow::model_queries::RunnerOperatingSystem;
use actionlint_workflow::model_queries::RunnerPlatform;
use actionlint_workflow::model_queries::ScheduledJobRunner;
use actionlint_workflow::model_queries::matrix_key_name;
use std::collections::HashMap;

use crate::bindings::actionlint::plugin::types::Document;
use crate::bindings::actionlint::plugin::types::Occurrence;
use crate::bindings::actionlint::plugin::types::{self};
use crate::host::PluginRuleSubject;

pub(crate) struct SubjectOccurrence<'project> {
    pub document: DocumentId,
    pub occurrence: Occurrence,
    pub alias_uses: &'project [AliasUseSite],
    pub called_through: Vec<UsesLocation>,
}

#[derive(PartialEq, Eq)]
pub(crate) enum ScriptShellOutcome {
    Language(ScriptLanguage),
    ScriptLanguageUnknown(UnknownScriptLanguageReason),
}

pub(crate) struct RunScriptOccurrence {
    pub document: DocumentId,
    pub outcomes: Vec<ScriptShellOutcome>,
    pub shell_location: Location,
    pub step_location: Location,
}

pub(crate) struct OccurrenceToCheck<'found> {
    pub occurrence: Occurrence,
    pub alias_uses: &'found [AliasUseSite],
    pub called_through: &'found [UsesLocation],
}

pub(crate) struct SubjectOccurrences<'project> {
    document_files: Vec<SubjectOccurrence<'project>>,
    jobs: Vec<SubjectOccurrence<'project>>,
    steps: Vec<SubjectOccurrence<'project>>,
    run_scripts: Vec<RunScriptOccurrence>,
}

impl<'project> SubjectOccurrences<'project> {
    pub fn collect(project: &'project Project, shells: &CustomShells) -> Self {
        let graph_and_expressions = CallGraphAndTypedExpressions::new(project);
        let called_workflows = project.workflows_reached_only_through_calls();
        let reports_its_own_findings =
            |document: &ProjectDocument| !called_workflows.contains(&document.id());
        let document_files = project
            .documents()
            .iter()
            .filter(|document| reports_its_own_findings(document))
            .map(|document| SubjectOccurrence {
                document: document.id(),
                occurrence: Occurrence::DocumentFile,
                alias_uses: &[],
                called_through: Vec::new(),
            })
            .collect();
        let jobs = project
            .documents()
            .iter()
            .filter(|document| reports_its_own_findings(document))
            .flat_map(|document| {
                document
                    .workflow()
                    .and_then(|workflow| workflow.jobs.as_ref())
                    .map_or(&[][..], |jobs| jobs.jobs.as_slice())
                    .iter()
                    .map(move |job| SubjectOccurrence {
                        document: document.id(),
                        occurrence: Occurrence::Job(job_view(document.source(), job)),
                        alias_uses: &[],
                        called_through: Vec::new(),
                    })
            })
            .collect();
        let graph = graph_and_expressions.call_graph();
        let configured;
        let environments = if shells.shells().is_empty() {
            graph.step_environments()
        } else {
            configured = StepEnvironments::build(graph, shells);
            &configured
        };
        let occurrences = StepSubject::occurrences(&graph_and_expressions);
        let mut caller_jobs = HashMap::new();
        for occurrence in &occurrences {
            if let ScopeOwner::Steps(StepSequenceOwner::Job { job, .. }) = occurrence.scope().owner
                && let StepExecution::UsesAction(action) = &occurrence.view().execution
                && let Some(reference) = &action.uses
            {
                let document = occurrence.scope().document.id();
                caller_jobs.insert(
                    UsesLocation {
                        document,
                        span: reference.occurrence_span(),
                    },
                    graph.matrices_of_jobs().of_job(document, job),
                );
            }
        }
        let mut steps = Vec::new();
        let mut run_scripts = Vec::new();
        for occurrence in &occurrences {
            let scope = occurrence.scope();
            if !reports_its_own_findings(scope.document) {
                continue;
            }
            let ScopeOwner::Steps(owner) = scope.owner else {
                unreachable!()
            };
            let step = *occurrence.view();
            let document = scope.document.id();
            let source = scope.document.source();
            let settings = occurrence.inherited();
            let called_through = occurrence.called_through();
            let reference = StepReference {
                document,
                step_span: step.span,
            };
            let matrix = match owner {
                StepSequenceOwner::Job { job, .. } => {
                    Some(graph.matrices_of_jobs().of_job(document, job))
                }
                StepSequenceOwner::CompositeAction { .. } => None,
            };
            let jobs = matrix
                .iter()
                .chain(
                    called_through
                        .iter()
                        .filter(|_| matrix.is_none())
                        .filter_map(|location| caller_jobs.get(location)),
                )
                .map(|job| job.as_ref());
            let targets = step_targets(
                settings,
                jobs,
                matrix.is_none(),
                source,
                shells,
                matches!(step.execution, StepExecution::RunScript(_)),
            );
            let site = graph.step_site(reference);
            let per_target = |target: &ExecutionTarget<'_>| {
                site.map(|site| {
                    environments.environment_for_target(
                        graph,
                        site,
                        called_through,
                        &target.environment,
                    )
                })
            };
            let environment = match targets.as_slice() {
                [only] if !only.environment.rows.is_empty() => per_target(only),
                _ => {
                    site.map(|site| environments.environment_at(graph, site, called_through, true))
                }
            }
            .unwrap_or_else(|| actionlint_semantic::ScriptEnvironment {
                unknown_names: vec![UnknownEnvironment::Caller],
                ..Default::default()
            });
            let runners = || targets.iter().map(|target| target.runner.clone()).collect();
            let execution = match &step.execution {
                StepExecution::RunScript(run) => {
                    let script = run
                        .script_text
                        .as_ref()
                        .map(|script| script_view(step, run.script.as_ref(), script));
                    let mut outcomes = Vec::new();
                    let several_targets = targets.len() > 1;
                    let run_targets = targets
                        .into_iter()
                        .map(|target| {
                            let selected = if several_targets {
                                per_target(&target)
                            } else {
                                None
                            };
                            let templates = script.as_ref().map_or_else(Vec::new, |script| {
                                script_templates(
                                    &script.text,
                                    matrix.as_deref(),
                                    &target.environment,
                                    selected.as_ref().unwrap_or(&environment),
                                )
                            });
                            let variables = selected
                                .filter(|selected| selected.variables != environment.variables)
                                .map(|selected| {
                                    plugin_variables(project, selected.variables.into_values())
                                });
                            target.into_view(
                                templates,
                                variables,
                                &mut outcomes,
                                environments
                                    .effects(reference)
                                    .map(|effects| effects.as_ref()),
                            )
                        })
                        .collect();
                    if script.is_some() {
                        run_scripts.push(RunScriptOccurrence {
                            document,
                            outcomes,
                            shell_location: Location {
                                source: source.id(),
                                span: written_shell_span(settings.shell).unwrap_or(step.span),
                            },
                            step_location: Location {
                                source: source.id(),
                                span: step.span,
                            },
                        });
                    }
                    types::StepExecution::RunScript(types::RunStep {
                        script,
                        declared_shell: run
                            .shell
                            .as_ref()
                            .map(|shell| templated_text(source, shell)),
                        targets: run_targets,
                    })
                }
                StepExecution::UsesAction(uses) => {
                    types::StepExecution::UsesAction(types::UsesAction {
                        reference: uses
                            .uses
                            .as_ref()
                            .map(|specification| spanned_text(&specification.text)),
                        runners: runners(),
                    })
                }
                StepExecution::WaitForBackgroundSteps(_)
                | StepExecution::WaitForAllBackgroundSteps(_)
                | StepExecution::CancelBackgroundStep(_)
                | StepExecution::Ambiguous(_)
                | StepExecution::Undetermined => types::StepExecution::Other(runners()),
            };
            let context = types::StepContext {
                span: plugin_span(step.span),
                line: line(source, step.span),
                id: step.id.as_ref().map(spanned_text),
                name: step.name.as_ref().map(|name| templated_text(source, name)),
                owner: match owner {
                    StepSequenceOwner::Job { job, .. } => {
                        types::StepOwner::Job(spanned_text(&job.id))
                    }
                    StepSequenceOwner::CompositeAction { .. } => types::StepOwner::CompositeAction,
                },
                called_through: called_through
                    .iter()
                    .filter_map(|at| {
                        let source = project.document(at.document)?.source();
                        Some(source_location(source, at.span))
                    })
                    .collect(),
                environment: plugin_environment(project, environment, matrix.is_none()),
            };
            steps.push(SubjectOccurrence {
                document,
                occurrence: Occurrence::Step(types::Step { context, execution }),
                alias_uses: scope.alias_uses,
                called_through: called_through.to_vec(),
            });
        }
        Self {
            document_files,
            jobs,
            steps,
            run_scripts,
        }
    }

    pub fn in_document(
        &self,
        subject: &PluginRuleSubject,
        document: DocumentId,
    ) -> Vec<OccurrenceToCheck<'_>> {
        let occurrences = match subject {
            PluginRuleSubject::DocumentFile => &self.document_files,
            PluginRuleSubject::Job => &self.jobs,
            PluginRuleSubject::Step => &self.steps,
            PluginRuleSubject::RunScript { .. } => {
                return self.run_script_occurrences(subject, document);
            }
        };
        occurrences
            .iter()
            .filter(|found| found.document == document)
            .map(|found| OccurrenceToCheck {
                occurrence: found.occurrence.clone(),
                alias_uses: found.alias_uses,
                called_through: &found.called_through,
            })
            .collect()
    }

    fn run_script_occurrences(
        &self,
        subject: &PluginRuleSubject,
        document: DocumentId,
    ) -> Vec<OccurrenceToCheck<'_>> {
        let mut selected = Vec::new();
        for found in self.steps.iter().filter(|found| found.document == document) {
            let Occurrence::Step(step) = &found.occurrence else {
                continue;
            };
            let types::StepExecution::RunScript(run) = &step.execution else {
                continue;
            };
            let Some(script) = &run.script else { continue };
            for target in &run.targets {
                for outcome in &target.possible_shells {
                    let types::ShellOutcome::Command(shell) = outcome else {
                        continue;
                    };
                    if subject.reads_script_language(&shell.language) {
                        let mut context = step.context.clone();
                        if let Some(variables) = &target.variables {
                            context.environment.variables.clone_from(variables);
                        }
                        selected.push(OccurrenceToCheck {
                            occurrence: Occurrence::RunScript(types::RunScript {
                                step: context,
                                runner: target.runner.clone(),
                                source: script.clone(),
                                templates: target.templates.clone(),
                                shell: shell.clone(),
                            }),
                            alias_uses: found.alias_uses,
                            called_through: &found.called_through,
                        });
                    }
                }
            }
        }
        selected
    }

    pub fn run_scripts_in(
        &self,
        document: DocumentId,
    ) -> impl Iterator<Item = &RunScriptOccurrence> {
        self.run_scripts
            .iter()
            .filter(move |found| found.document == document)
    }
}

pub(crate) fn plugin_document(document: &ProjectDocument) -> Document {
    Document {
        path: document.source().name().to_owned(),
        kind: match document.kind() {
            DocumentKind::Workflow => types::DocumentKind::Workflow,
            DocumentKind::ActionManifest => types::DocumentKind::ActionManifest,
        },
        text: document.source().text().to_owned(),
    }
}

pub(crate) fn plugin_span(span: Span) -> types::Span {
    types::Span {
        start: span.start().to_u32(),
        end: span.end().to_u32(),
    }
}

fn text_range(span: Span) -> types::TextRange {
    types::TextRange {
        start: span.start().to_u32(),
        end: span.end().to_u32(),
    }
}

fn spanned_text(spanned: &Spanned<String>) -> types::SpannedText {
    types::SpannedText {
        text: spanned.value.clone(),
        span: plugin_span(spanned.span),
    }
}

fn templated_text(source: &SourceText, templated: &Templated<String>) -> types::SpannedText {
    match templated {
        Templated::Literal(literal) => spanned_text(literal),
        Templated::SingleExpression(_) | Templated::Interpolated(_) => types::SpannedText {
            text: source
                .slice(templated.span())
                .unwrap_or_default()
                .to_owned(),
            span: plugin_span(templated.span()),
        },
    }
}

fn job_view(source: &SourceText, job: &Job) -> types::Job {
    types::Job {
        span: plugin_span(job.span),
        id: spanned_text(&job.id),
        name: job.name.as_ref().map(|name| templated_text(source, name)),
        kind: match job.kind {
            JobKind::StepRunning(_) => types::JobKind::StepRunning,
            JobKind::ReusableWorkflowCall(_) => types::JobKind::ReusableWorkflowCall,
        },
    }
}

fn line(source: &SourceText, span: Span) -> u32 {
    source
        .line_column(span.start(), ColumnUnit::Utf8Bytes)
        .map_or(1, |at| at.one_based_line)
}

fn source_location(source: &SourceText, span: Span) -> types::SourceLocation {
    types::SourceLocation {
        path: source.name().to_owned(),
        line: line(source, span),
        span: plugin_span(span),
    }
}

struct ExecutionTarget<'job> {
    runner: types::Runner,
    environment: EnvironmentTarget<'job>,
    shells: Vec<ShellOutcome>,
}

impl ExecutionTarget<'_> {
    fn into_view(
        self,
        templates: Vec<types::ScriptTemplate>,
        variables: Option<Vec<types::EnvironmentVariable>>,
        coverage: &mut Vec<ScriptShellOutcome>,
        effects: Option<&actionlint_semantic::StepEffects>,
    ) -> types::RunTarget {
        let mut possible_shells = Vec::new();
        for choice in self.shells {
            let (outcome, checked) = match choice {
                ShellOutcome::Command { language, shell } => (
                    types::ShellOutcome::Command(plugin_shell_command(shell, &language, effects)),
                    ScriptShellOutcome::Language(language),
                ),
                ShellOutcome::ScriptLanguageUnknown(reason) => (
                    unknown_shell(&reason),
                    ScriptShellOutcome::ScriptLanguageUnknown(reason),
                ),
            };
            if !coverage.contains(&checked) {
                coverage.push(checked);
            }
            if !possible_shells.contains(&outcome) {
                possible_shells.push(outcome);
            }
        }
        if possible_shells.is_empty() {
            possible_shells.push(types::ShellOutcome::MissingShell);
        }
        types::RunTarget {
            runner: self.runner,
            possible_shells,
            variables,
            templates,
        }
    }
}

fn step_targets<'matrix, 'job: 'matrix>(
    settings: &actionlint_linter::subjects::StepSettings<'_>,
    jobs: impl Iterator<Item = &'matrix MatrixOfJob<'job>>,
    composite: bool,
    source: &SourceText,
    shells: &CustomShells,
    run: bool,
) -> Vec<ExecutionTarget<'job>> {
    let mut targets: Vec<ExecutionTarget<'job>> = Vec::new();
    for matrix in jobs {
        let fallback;
        let scheduled = if let Some(runners) = matrix.scheduled_runners() {
            runners
        } else {
            fallback = ScheduledJobRunner::without_matrix(matrix.job());
            fallback.as_slice()
        };
        for (row, scheduled) in scheduled.iter().enumerate() {
            let knowledge = if matches!(scheduled.labels, RunnerLabelsOfCombination::Undetermined) {
                settings.runner
            } else {
                scheduled.knowledge()
            };
            let runner = runner_view(Some(scheduled), knowledge, settings.operating_system);
            let choices = if !run {
                Vec::new()
            } else if matrix.combinations().is_some() && matrix.job().strategy.is_some() {
                let possible = possible_shells_on_runner(
                    settings.shell,
                    knowledge,
                    scheduled,
                    matrix.job(),
                    composite,
                );
                shell_outcomes(settings.shell, &possible, source, shells)
            } else {
                shell_outcomes(settings.shell, &settings.possible_shells, source, shells)
            };
            if let Some(target) = targets
                .iter_mut()
                .find(|target| target.runner == runner && target.shells == choices)
            {
                target.environment.rows.push((matrix.job(), row));
            } else {
                targets.push(ExecutionTarget {
                    runner,
                    environment: EnvironmentTarget {
                        platform: knowledge.platform,
                        rows: vec![(matrix.job(), row)],
                    },
                    shells: choices,
                });
            }
        }
    }
    if targets.is_empty() {
        targets.push(ExecutionTarget {
            runner: runner_view(None, settings.runner, settings.operating_system),
            environment: EnvironmentTarget {
                platform: settings.runner.platform,
                rows: Vec::new(),
            },
            shells: if run {
                shell_outcomes(settings.shell, &settings.possible_shells, source, shells)
            } else {
                Vec::new()
            },
        });
    }
    targets
}

fn runner_view(
    scheduled: Option<&ScheduledJobRunner<'_>>,
    knowledge: RunnerKnowledge,
    os: RunnerOperatingSystem,
) -> types::Runner {
    let (labels, labels_complete, group) = match scheduled.map(|runner| &runner.labels) {
        Some(RunnerLabelsOfCombination::Known {
            labels,
            runner_group,
        }) => (labels.clone(), true, runner_group.clone()),
        Some(RunnerLabelsOfCombination::Partial {
            labels,
            runner_group,
        }) => (labels.clone(), false, runner_group.clone()),
        _ => (Vec::new(), false, None),
    };
    types::Runner {
        labels,
        labels_complete,
        group,
        os: match scheduled.map_or(os, ScheduledJobRunner::operating_system) {
            RunnerOperatingSystem::Linux => types::OperatingSystem::Linux,
            RunnerOperatingSystem::LinuxWithoutDockerDaemon => {
                types::OperatingSystem::LinuxWithoutDockerDaemon
            }
            RunnerOperatingSystem::MacOs => types::OperatingSystem::Macos,
            RunnerOperatingSystem::Windows => types::OperatingSystem::Windows,
            RunnerOperatingSystem::Undetermined => match knowledge.platform {
                RunnerPlatform::MacOsOrLinux => types::OperatingSystem::LinuxOrMacos,
                RunnerPlatform::Windows => types::OperatingSystem::Windows,
                RunnerPlatform::Undetermined(_) => types::OperatingSystem::Undetermined,
            },
        },
        hosting: match knowledge.hosting {
            RunnerHosting::GitHubHosted => types::RunnerHosting::GithubHosted,
            RunnerHosting::SelfHosted => types::RunnerHosting::SelfHosted,
            RunnerHosting::Undetermined => types::RunnerHosting::Undetermined,
        },
    }
}

fn unknown_shell(reason: &UnknownScriptLanguageReason) -> types::ShellOutcome {
    match reason {
        UnknownScriptLanguageReason::UnknownShell { command } => {
            types::ShellOutcome::UnknownShell(command.clone())
        }
        UnknownScriptLanguageReason::ShellSetAtRunTime { shell } => {
            types::ShellOutcome::ShellExpression(shell.clone())
        }
        UnknownScriptLanguageReason::RunnerPlatformUnknown { .. } => {
            types::ShellOutcome::UnknownRunner
        }
        UnknownScriptLanguageReason::RunDefaultsSetAtRunTime => {
            types::ShellOutcome::UnknownDefaults
        }
        UnknownScriptLanguageReason::JobContainerUnknown => types::ShellOutcome::UnknownContainer,
    }
}

fn script_view(
    step: &Step,
    script_value: Option<&Templated<String>>,
    script: &TextWithSourceMap,
) -> types::Script {
    types::Script {
        span: plugin_span(script_value.map_or(step.span, Templated::span)),
        text: script.text.clone(),
        segments: script
            .source_map
            .segments()
            .iter()
            .map(|segment| types::SourceSegment {
                text: text_range(segment.text_range),
                document: plugin_span(segment.source),
                kind: match segment.origin {
                    TextSourceOrigin::CopiedFromSource => types::SourceSegmentKind::Copied,
                    TextSourceOrigin::EscapeSequence => types::SourceSegmentKind::EscapeSequence,
                    TextSourceOrigin::LineBreaks => types::SourceSegmentKind::LineBreaks,
                },
            })
            .collect(),
    }
}

fn origin(project: &Project, at: Location) -> types::SourceLocation {
    source_location(
        project
            .source(at.source)
            .expect("environment source belongs to the project"),
        at.span,
    )
}

fn plugin_variables(
    project: &Project,
    variables: impl Iterator<Item = actionlint_semantic::EnvironmentVariable>,
) -> Vec<types::EnvironmentVariable> {
    variables
        .map(|variable| types::EnvironmentVariable {
            name: variable.name,
            always_set: variable.always_set,
            values: variable.values.map(|values| {
                let mut unique = actionlint_diagnostics::DistinctValues::default();
                for value in values {
                    unique.add(value);
                }
                unique.into_vec()
            }),
            origins: variable
                .origins
                .into_iter()
                .map(|at| origin(project, at))
                .collect(),
        })
        .collect()
}

fn plugin_environment(
    project: &Project,
    env: actionlint_semantic::ScriptEnvironment,
    composite: bool,
) -> types::ScriptEnvironment {
    types::ScriptEnvironment {
        runtime_names: runtime_names(composite),
        variables: plugin_variables(project, env.variables.into_values()),
        unknown_names: env
            .unknown_names
            .into_iter()
            .map(|reason| match reason {
                UnknownEnvironment::Caller => types::UnknownEnvironment::Caller,
                UnknownEnvironment::Computed(at) => {
                    types::UnknownEnvironment::Computed(origin(project, at))
                }
                UnknownEnvironment::Script(at) => {
                    types::UnknownEnvironment::Script(origin(project, at))
                }
                UnknownEnvironment::Action(at) => {
                    types::UnknownEnvironment::Action(origin(project, at))
                }
            })
            .collect(),
    }
}

fn script_templates(
    text: &str,
    matrix: Option<&MatrixOfJob<'_>>,
    target: &EnvironmentTarget<'_>,
    environment: &actionlint_semantic::ScriptEnvironment,
) -> Vec<types::ScriptTemplate> {
    scan_template_expressions(text)
        .terminated_expressions
        .into_iter()
        .filter_map(|location| {
            let inner = text.get(
                location.inner_span.start().to_usize()..location.inner_span.end().to_usize(),
            )?;
            let alternatives = template_string_alternatives(inner).or_else(|| {
                let parsed = parse_expression(inner);
                if !parsed.errors.is_empty() {
                    return None;
                }
                if let Some(key) = matrix_key_name(&parsed.expression) {
                    let matrix = matrix?;
                    return matrix.template_column(&key, target.rows_of(matrix.job()));
                }
                let name = actionlint_semantic::expressions::environment_variable_name(
                    &parsed.expression,
                )?;
                environment.values_of(name, target.platform)
            });
            Some(types::ScriptTemplate {
                text: text_range(location.delimited_span),
                alternatives,
            })
        })
        .collect()
}

fn written_shell_span(shell: EffectiveShell<'_>) -> Option<Span> {
    match shell {
        EffectiveShell::Selected { selection, .. } => Some(selection.span()),
        EffectiveShell::Default(_) | EffectiveShell::Undetermined(_) => None,
    }
}

fn plugin_shell_command(
    shell: StepShellCommand,
    language: &ScriptLanguage,
    effects: Option<&actionlint_semantic::StepEffects>,
) -> types::ShellCommand {
    let successful_status_reads = shell.sh_family.as_ref().and_then(|family| {
        let ShFamilyShellInput::ScriptFile(options) = &family.input else {
            return None;
        };
        effects?
            .successful_status_reads(family.dialect, options)?
            .iter()
            .map(|range| {
                Some(types::TextRange {
                    start: range.start.try_into().ok()?,
                    end: range.end.try_into().ok()?,
                })
            })
            .collect()
    });

    types::ShellCommand {
        language: language.as_str().to_owned(),
        invocation: shell.invocation_template(),
        successful_status_reads,
        command_line: shell.command_line,
        origin: match shell.origin {
            StepShellOrigin::Selected(SettingOrigin::Step) => types::ShellOrigin::Step,
            StepShellOrigin::Selected(SettingOrigin::JobDefaults) => {
                types::ShellOrigin::JobDefaults
            }
            StepShellOrigin::Selected(SettingOrigin::WorkflowDefaults) => {
                types::ShellOrigin::WorkflowDefaults
            }
            StepShellOrigin::RunnerDefault => types::ShellOrigin::RunnerDefault,
            StepShellOrigin::JobContainerDefault => types::ShellOrigin::JobContainerDefault,
        },
        interpreter: shell.interpreter,
        sh_family: shell.sh_family.map(|sh_family| types::ShFamilyShell {
            dialect: plugin_shell_dialect(sh_family.dialect),
            input: plugin_script_input(&sh_family.input),
        }),
    }
}

fn plugin_shell_dialect(dialect: ShellDialect) -> types::ShellDialect {
    match dialect {
        ShellDialect::Bash => types::ShellDialect::Bash,
        ShellDialect::Sh => types::ShellDialect::Sh,
    }
}

fn shell_option(setting: &ShellOptionSetting) -> types::ShellOption {
    types::ShellOption {
        group: match setting.group {
            ShellOptionGroup::Set => types::ShellOptionGroup::Set,
            ShellOptionGroup::Shopt => types::ShellOptionGroup::Shopt,
        },
        name: setting.name.to_owned(),
        enabled: setting.state == ShellOptionState::Enabled,
    }
}

fn plugin_script_input(input: &ShFamilyShellInput) -> types::ShellScriptInput {
    match input {
        ShFamilyShellInput::ScriptFile(options) => {
            types::ShellScriptInput::ScriptFile(options.iter().map(shell_option).collect())
        }
        ShFamilyShellInput::InvalidArguments => types::ShellScriptInput::InvalidArguments,
        ShFamilyShellInput::Unsupported(
            UnsupportedShellInvocation::RunBlockIsNotReadAsScriptFile(input),
        ) => types::ShellScriptInput::OtherInput(match input {
            ShellInputOtherThanTheScriptFile::ScriptPathAsTheCommandString => {
                types::ShellInputOtherThanTheScriptFile::ScriptPathAsTheCommandString
            }
            ShellInputOtherThanTheScriptFile::CommandStringOtherThanTheScriptPath => {
                types::ShellInputOtherThanTheScriptFile::CommandStringOtherThanTheScriptPath
            }
            ShellInputOtherThanTheScriptFile::StandardInput => {
                types::ShellInputOtherThanTheScriptFile::StandardInput
            }
            ShellInputOtherThanTheScriptFile::ScriptFileOtherThanTheScriptPath => {
                types::ShellInputOtherThanTheScriptFile::ScriptFileOtherThanTheScriptPath
            }
            ShellInputOtherThanTheScriptFile::NoOperand => {
                types::ShellInputOtherThanTheScriptFile::NoOperand
            }
            ShellInputOtherThanTheScriptFile::HelpOrVersionOutput => {
                types::ShellInputOtherThanTheScriptFile::HelpOrVersionOutput
            }
            ShellInputOtherThanTheScriptFile::ProgramFromAnInterpreterOption => {
                types::ShellInputOtherThanTheScriptFile::ProgramFromAnInterpreterOption
            }
        }),
        ShFamilyShellInput::Unsupported(UnsupportedShellInvocation::UnrecognizedInterpreter) => {
            types::ShellScriptInput::OtherInput(
                types::ShellInputOtherThanTheScriptFile::UnrecognizedInterpreter,
            )
        }
        ShFamilyShellInput::Unsupported(UnsupportedShellInvocation::UndeterminedArguments(
            reason,
        )) => types::ShellScriptInput::UndeterminedArguments(match reason {
            UndeterminedShellArguments::TemplateExpression => {
                types::UndeterminedShellArguments::Expression
            }
            UndeterminedShellArguments::SingleQuoteOutsideUnixArgumentRules => {
                types::UndeterminedShellArguments::SingleQuoteOutsideUnixArgumentRules
            }
            UndeterminedShellArguments::OptionOutsideTheInterpreterTable => {
                types::UndeterminedShellArguments::OptionOutsideTheInterpreterTable
            }
        }),
    }
}

#[cfg(test)]
mod tests {
    use actionlint_semantic::DocumentRole;
    use actionlint_semantic::ProjectBuilder;
    use actionlint_semantic::shells::ShFamilyShell;
    use actionlint_workflow::model_queries::UndeterminedRunnerPlatform;

    use super::*;

    const WORKFLOW: &str = include_str!("occurrences_fixtures/jobs-and-steps-workflow.yml");

    const MANIFEST: &str = include_str!("occurrences_fixtures/composite-action.yml");

    fn text(text: &str, start: u32, end: u32) -> types::SpannedText {
        types::SpannedText {
            text: text.to_owned(),
            span: types::Span { start, end },
        }
    }

    fn offset_of(haystack: &str, needle: &str) -> u32 {
        u32::try_from(haystack.find(needle).unwrap()).unwrap()
    }

    fn spanned_in(haystack: &str, needle: &str) -> types::SpannedText {
        let start = offset_of(haystack, needle);
        text(needle, start, start + u32::try_from(needle.len()).unwrap())
    }

    #[test]
    fn jobs_steps_and_documents_become_plugin_occurrences() {
        let mut builder = ProjectBuilder::new();
        let workflow = builder
            .add_document(
                ".github/workflows/ci.yml",
                WORKFLOW,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let manifest = builder
            .add_document(
                "action.yml",
                MANIFEST,
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName,
            )
            .unwrap();
        let project = builder.build();
        let collected = SubjectOccurrences::collect(&project, &CustomShells::default());
        let in_document = |subject, document| -> Vec<Occurrence> {
            collected
                .in_document(&subject, document)
                .into_iter()
                .map(|found| found.occurrence.clone())
                .collect()
        };
        similar_asserts::assert_eq!(
            actual: in_document(PluginRuleSubject::DocumentFile, workflow),
            expected: [Occurrence::DocumentFile]
        );
        similar_asserts::assert_eq!(actual: in_document(PluginRuleSubject::Job, manifest), expected: []);
        let jobs = in_document(PluginRuleSubject::Job, workflow);
        let [Occurrence::Job(build), Occurrence::Job(call)] = jobs.as_slice() else {
            panic!("{jobs:?}");
        };
        similar_asserts::assert_eq!(actual: build.id, expected: spanned_in(WORKFLOW, "build"));
        similar_asserts::assert_eq!(
            actual: build.name,
            expected: Some(spanned_in(WORKFLOW, "Build ${{ github.ref }}"))
        );
        similar_asserts::assert_eq!(actual: build.kind, expected: types::JobKind::StepRunning);
        similar_asserts::assert_eq!(actual: call.kind, expected: types::JobKind::ReusableWorkflowCall);
        similar_asserts::assert_eq!(actual: call.name, expected: None);
        let steps = in_document(PluginRuleSubject::Step, workflow);
        let [
            Occurrence::Step(run),
            Occurrence::Step(uses),
            Occurrence::Step(other),
        ] = steps.as_slice()
        else {
            panic!("{steps:?}");
        };
        similar_asserts::assert_eq!(actual: run.context.id, expected: Some(spanned_in(WORKFLOW, "greet")));
        similar_asserts::assert_eq!(actual: run.context.name, expected: Some(spanned_in(WORKFLOW, "Greet")));
        similar_asserts::assert_eq!(
            actual: run.context.owner,
            expected: types::StepOwner::Job(spanned_in(WORKFLOW, "build"))
        );
        let types::StepExecution::RunScript(script) = &run.execution else {
            panic!()
        };
        similar_asserts::assert_eq!(actual: script.script.as_ref().unwrap().text, expected: "echo hi");
        similar_asserts::assert_eq!(actual: script.declared_shell, expected: Some(spanned_in(WORKFLOW, "bash")));
        let types::StepExecution::UsesAction(action) = &uses.execution else {
            panic!()
        };
        similar_asserts::assert_eq!(actual: action.reference, expected: Some(spanned_in(WORKFLOW, "actions/checkout@v4")));
        similar_asserts::assert_eq!(actual: uses.context.name, expected: None);
        assert!(matches!(other.execution, types::StepExecution::Other(_)));
        let composite = in_document(PluginRuleSubject::Step, manifest);
        let [Occurrence::Step(composite)] = composite.as_slice() else {
            panic!("{composite:?}");
        };
        similar_asserts::assert_eq!(actual: composite.context.owner, expected: types::StepOwner::CompositeAction);
        let document = plugin_document(&project.documents()[1]);
        similar_asserts::assert_eq!(actual: document.path, expected: "action.yml");
        similar_asserts::assert_eq!(actual: document.kind, expected: types::DocumentKind::ActionManifest);
        similar_asserts::assert_eq!(actual: document.text, expected: MANIFEST);
        similar_asserts::assert_eq!(
            actual: plugin_document(&project.documents()[0]).kind,
            expected: types::DocumentKind::Workflow
        );
    }

    #[test]
    fn call_only_workflow_gives_no_occurrences() {
        let mut builder = ProjectBuilder::new();
        let add_workflow = |builder: &mut ProjectBuilder, name: &str| {
            builder
                .add_document(
                    name,
                    WORKFLOW,
                    DocumentKind::Workflow,
                    DocumentRole::WorkflowInWorkflowsDirectory,
                )
                .unwrap()
        };
        let requested = add_workflow(&mut builder, ".github/workflows/ci.yml");
        let called = add_workflow(&mut builder, ".github/workflows/called.yml");
        builder.record_document_reached_only_through_calls(called);
        let project = builder.build();
        let occurrences = SubjectOccurrences::collect(&project, &CustomShells::default());
        let occurrences_in = |document: DocumentId| -> Vec<String> {
            let subjects = [
                PluginRuleSubject::DocumentFile,
                PluginRuleSubject::Job,
                PluginRuleSubject::Step,
            ];
            let of_subjects = subjects.iter().flat_map(|subject| {
                occurrences
                    .in_document(subject, document)
                    .into_iter()
                    .map(|found| match found.occurrence {
                        Occurrence::DocumentFile => "document".to_owned(),
                        Occurrence::Job(job) => format!("job {}", job.id.text),
                        Occurrence::Step(step) => match &step.execution {
                            types::StepExecution::RunScript(run) => format!(
                                "run step {}",
                                run.script
                                    .as_ref()
                                    .map_or("", |script| script.text.as_str())
                            ),
                            types::StepExecution::UsesAction(uses) => format!(
                                "uses step {}",
                                uses.reference
                                    .as_ref()
                                    .map_or("", |reference| reference.text.as_str())
                            ),
                            types::StepExecution::Other(_) => "other step".to_owned(),
                        },
                        Occurrence::RunScript(script) => {
                            format!("run script {}", script.source.text)
                        }
                    })
                    .collect::<Vec<_>>()
            });
            let run_scripts = occurrences.run_scripts_in(document).map(|script| {
                format!(
                    "run script with shell {}",
                    project
                        .source(script.shell_location.source)
                        .and_then(|source| source.slice(script.shell_location.span))
                        .unwrap_or_default()
                )
            });
            of_subjects.chain(run_scripts).collect()
        };
        similar_asserts::assert_eq!(
            actual: occurrences_in(requested),
            expected: [
                "document",
                "job build",
                "job call",
                "run step echo hi",
                "uses step actions/checkout@v4",
                "other step",
                "run script with shell bash",
            ]
        );
        similar_asserts::assert_eq!(actual: occurrences_in(called), expected: Vec::<String>::new());
    }

    #[test]
    fn script_environment_tracks_origins_values_unknown_names_and_matrix_rows() {
        let scripts = run_scripts_of(
            r#"on: push
env:
  BUILD: outer
jobs:
  test:
    strategy:
      matrix:
        name: [one, two]
        os: [linux, mac]
        exclude:
          - name: one
            os: mac
    runs-on: ubuntu-latest
    steps:
      - run: echo BUILD=persistent >> "$GITHUB_ENV"
      - run: if check; then echo MAYBE=value >> "$GITHUB_ENV"; fi
      - run: echo "${{ matrix.name }} ${{ matrix.os }}"
        env:
          ARCH: ${{ matrix.os }}
          SECRET: ${{ secrets.VALUE }}
      - run: echo test
        env: ${{ fromJSON(vars.MORE) }}
"#,
        );
        let script = &scripts[2];
        let var = |name: &str| {
            script
                .step
                .environment
                .variables
                .iter()
                .find(|var| var.name == name)
                .unwrap()
        };
        similar_asserts::assert_eq!(actual: var("BUILD").values.as_deref().unwrap(), expected: ["persistent"]);
        assert!(var("BUILD").always_set);
        similar_asserts::assert_eq!(actual: var("BUILD").origins[0].path, expected: ".github/workflows/ci.yml");
        assert!(!var("MAYBE").always_set);
        similar_asserts::assert_eq!(actual: var("MAYBE").values.as_deref().unwrap(), expected: ["value"]);
        similar_asserts::assert_eq!(actual: var("ARCH").values.as_deref().unwrap(), expected: ["linux", "mac"]);
        similar_asserts::assert_eq!(actual: var("SECRET").values.as_ref(), expected: None);
        assert!(var("SECRET").always_set);
        assert!(script.step.environment.unknown_names.is_empty());
        assert!(matches!(
            scripts[3].step.environment.unknown_names.as_slice(),
            [types::UnknownEnvironment::Computed(_)]
        ));
        let mut rows: Vec<_> = script.templates[0]
            .alternatives
            .as_ref()
            .unwrap()
            .iter()
            .zip(script.templates[1].alternatives.as_ref().unwrap())
            .map(|(name, os)| (name.as_str(), os.as_str()))
            .collect();
        rows.sort_unstable();
        similar_asserts::assert_eq!(actual: rows, expected: [("one", "linux"), ("two", "linux"), ("two", "mac")]);
    }

    #[test]
    fn sibling_env_entries_read_the_previous_environment_and_the_script_sees_the_override() {
        let scripts = run_scripts_of(
            r#"on: push
jobs:
  test:
    runs-on: ubuntu-latest
    env:
      BUILD: outer
    steps:
      - run: echo "${{ env.BUILD }} ${{ env.COPY }}"
        env:
          BUILD: inner
          COPY: ${{ env.BUILD }}
      - run: |
          echo BUILD=first >> $GITHUB_ENV
          echo BUILD=last >> $GITHUB_ENV
      - run: echo "${{ env.BUILD }}"
"#,
        );
        let values = |index: usize| {
            scripts[index]
                .templates
                .iter()
                .flat_map(|template| template.alternatives.iter().flatten().map(String::as_str))
                .collect::<Vec<_>>()
        };
        similar_asserts::assert_eq!(actual: values(0), expected: ["inner", "outer"]);
        similar_asserts::assert_eq!(actual: values(2), expected: ["last"]);
    }

    #[test]
    fn unread_shell_commands_leave_the_next_environment_open() {
        let scripts = run_scripts_of(
            r#"on: push
jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - run: |
          echo BUILD=value >> "$GITHUB_ENV"
          echo "unterminated
      - run: echo "$BUILD"
"#,
        );
        assert!(matches!(
            scripts[1].step.environment.unknown_names.as_slice(),
            [types::UnknownEnvironment::Script(_)]
        ));
    }

    #[test]
    fn deferred_records_keep_the_first_key_and_last_value_before_merging_into_linux_env() {
        let scripts = run_scripts_of(
            r#"on: push
jobs:
  test:
    runs-on: ubuntu-latest
    env:
      color: base
    steps:
      - id: worker
        background: true
        run: |
          echo COLOR=first >> "$GITHUB_ENV"
          echo color=last >> "$GITHUB_ENV"
      - wait: worker
      - run: echo "$color $COLOR"
"#,
        );
        let variables = &scripts[1].step.environment.variables;
        for (name, value) in [("color", "base"), ("COLOR", "last")] {
            let var = variables.iter().find(|var| var.name == name).unwrap();
            similar_asserts::assert_eq!(actual: var.values.as_deref().unwrap(), expected: [value]);
        }
    }

    #[test]
    fn matrix_commands_follow_the_runner_and_shell_that_execute_them() {
        let workflow = r#"on: push
jobs:
  test:
    strategy:
      matrix:
        include:
          - {os: ubuntu-latest, cmd: 'echo ok', shell: bash}
          - {os: ubuntu-latest, cmd: 'echo again', shell: bash}
          - {os: windows-latest, cmd: 'Write-Host $env:VERSION', shell: pwsh}
    runs-on: ${{ matrix.os }}
    steps:
      - run: ${{ matrix.cmd }}
      - run: ${{ matrix.cmd }}
        shell: ${{ matrix.shell }}
"#;
        let scripts = run_scripts_of(workflow);
        similar_asserts::assert_eq!(actual:scripts.len(),expected:4);
        for [linux, windows] in scripts.as_chunks::<2>().0 {
            similar_asserts::assert_eq!(actual:linux.shell.language,expected:"bash");
            similar_asserts::assert_eq!(actual:linux.runner.os,expected:types::OperatingSystem::Linux);
            similar_asserts::assert_eq!(actual:linux.templates[0].alternatives.as_deref().unwrap(),expected:["echo ok","echo again"]);
            similar_asserts::assert_eq!(actual:windows.shell.language,expected:"pwsh");
            similar_asserts::assert_eq!(actual:windows.runner.os,expected:types::OperatingSystem::Windows);
            similar_asserts::assert_eq!(actual:windows.templates[0].alternatives.as_deref().unwrap(),expected:["Write-Host $env:VERSION"]);
        }
    }

    #[test]
    fn template_columns_preserve_numbers_and_known_values_next_to_unknown_values() {
        let [script] = run_scripts_of(
            r#"on: push
jobs:
  test:
    runs-on: ubuntu-latest
    strategy:
      matrix: {tool: [node, deno], version: [22, 24]}
    steps:
      - run: echo ${{ matrix.tool }} ${{ matrix.version }} ${{ matrix.missing }}
"#,
        )
        .try_into()
        .unwrap();
        let [tools, versions, missing] = script.templates.as_slice() else {
            panic!()
        };
        let mut rows: Vec<_> = tools
            .alternatives
            .as_ref()
            .unwrap()
            .iter()
            .zip(versions.alternatives.as_ref().unwrap())
            .map(|(tool, version)| (tool.as_str(), version.as_str()))
            .collect();
        rows.sort_unstable();
        similar_asserts::assert_eq!(actual: rows, expected: [("deno","22"),("deno","24"),("node","22"),("node","24")]);
        assert!(missing.alternatives.is_none());
    }

    #[test]
    fn environment_templates_use_the_matrix_rows_selected_by_each_runner() {
        let workflow = r#"on: push
jobs:
  test:
    runs-on: ${{ matrix.os }}
    strategy:
      matrix:
        include:
          - {os: ubuntu-latest, cmd: 'echo ok', version: 22}
          - {os: ubuntu-latest, cmd: 'echo ok', version: 24}
          - {os: ubuntu-latest, cmd: 'echo again', version: 25}
          - {os: windows-latest, cmd: 'Write-Host $env:VERSION', version: 26}
    env:
      CMD: ${{ matrix.cmd }}
      PRINT: 'echo ${{ matrix.version }} on ${{ matrix.os }}'
      UNKNOWN: 'echo ${{ matrix.missing }}'
    steps:
      - run: ${{ env.CMD }} ${{ matrix.version }} ${{ env.PRINT }} ${{ env.UNKNOWN }}
"#;
        let [linux, windows] = run_scripts_of(workflow).try_into().unwrap();
        similar_asserts::assert_eq!(actual: linux.shell.language, expected: "bash");
        similar_asserts::assert_eq!(actual: linux.templates[0].alternatives.as_deref().unwrap(), expected: ["echo ok","echo ok","echo again"]);
        similar_asserts::assert_eq!(actual: linux.templates[1].alternatives.as_deref().unwrap(), expected: ["22","24","25"]);
        similar_asserts::assert_eq!(actual: linux.step.environment.variables[0].values.as_deref().unwrap(), expected: ["echo ok","echo again"]);
        similar_asserts::assert_eq!(actual: windows.shell.language, expected: "pwsh");
        similar_asserts::assert_eq!(actual: windows.templates[0].alternatives.as_deref().unwrap(), expected: ["Write-Host $env:VERSION"]);
        similar_asserts::assert_eq!(actual: windows.step.environment.variables[0].values.as_deref().unwrap(), expected: ["Write-Host $env:VERSION"]);
        similar_asserts::assert_eq!(actual: linux.templates[2].alternatives.as_deref().unwrap(), expected: ["echo 22 on ubuntu-latest","echo 24 on ubuntu-latest","echo 25 on ubuntu-latest"]);
        similar_asserts::assert_eq!(actual: windows.templates[2].alternatives.as_deref().unwrap(), expected: ["echo 26 on windows-latest"]);
        assert!(linux.templates[3].alternatives.is_none());
        assert!(windows.templates[3].alternatives.is_none());
    }

    #[test]
    fn composite_empty_shell_uses_the_caller_runner_and_its_environment() {
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                ".github/workflows/ci.yml",
                r#"on: push
jobs:
  test:
    runs-on: ${{ matrix.os }}
    strategy:
      matrix:
        os: [ubuntu-latest, windows-latest]
    steps:
      - uses: ./local
        env:
          SYSTEM: ${{ matrix.os }}
"#,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let manifest = builder
            .add_document(
                "local/action.yml",
                r#"name: example
description: example
runs:
  using: composite
  steps:
    - run: echo ${{ env.SYSTEM }}
      shell: ''
"#,
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName,
            )
            .unwrap();
        let action = builder
            .add_action(actionlint_semantic::Action {
                identity: actionlint_semantic::ActionIdentity::DirectoryInProject {
                    path: "local".to_owned(),
                },
                declaration: actionlint_semantic::ActionDeclaration::ManifestFile { manifest },
            })
            .unwrap();
        let site = builder.uses_sites().into_iter().next().unwrap().id;
        builder
            .resolve_uses(site, actionlint_semantic::UsesResolution::Action(action))
            .unwrap();
        let [linux, windows] = run_scripts_in(&builder.build(), manifest)
            .try_into()
            .unwrap();
        similar_asserts::assert_eq!(actual: linux.shell.language, expected: "bash");
        similar_asserts::assert_eq!(actual: linux.templates[0].alternatives.as_deref().unwrap(), expected: ["ubuntu-latest"]);
        similar_asserts::assert_eq!(actual: windows.shell.language, expected: "pwsh");
        similar_asserts::assert_eq!(actual: windows.templates[0].alternatives.as_deref().unwrap(), expected: ["windows-latest"]);
    }

    #[test]
    fn selected_bash_preserves_defaults_and_origin_with_partial_runner_labels() {
        let scripts = run_scripts_of(
            r#"on: push
defaults: {run: {shell: bash}}
jobs:
  first:
    strategy:
      matrix: ${{ fromJSON(inputs.targets) }}
    runs-on: ubuntu-latest
    steps:
      - run: echo workflow
      - run: echo step
        shell: bash
  second:
    runs-on: [self-hosted, linux, '${{ inputs.arch }}']
    defaults: {run: {shell: bash}}
    steps:
      - run: echo job
"#,
        );
        similar_asserts::assert_eq!(actual:scripts.len(),expected:3);
        for script in &scripts {
            similar_asserts::assert_eq!(actual:script.shell.invocation,expected:"bash --noprofile --norc -e -o pipefail {0}");
        }
        similar_asserts::assert_eq!(actual:scripts.iter().map(|script|script.shell.origin).collect::<Vec<_>>(), expected:[types::ShellOrigin::WorkflowDefaults,types::ShellOrigin::Step,types::ShellOrigin::JobDefaults]);
        similar_asserts::assert_eq!(actual:scripts[0].runner.labels,expected:["ubuntu-latest"]);
        similar_asserts::assert_eq!(actual:scripts[2].runner.labels,expected:["self-hosted","linux"]);
        assert!(!scripts[2].runner.labels_complete);
        similar_asserts::assert_eq!(actual:scripts[2].runner.hosting,expected:types::RunnerHosting::SelfHosted);
        similar_asserts::assert_eq!(actual:scripts[2].runner.os,expected:types::OperatingSystem::Linux);
    }

    fn run_scripts_of(workflow: &str) -> Vec<types::RunScript> {
        let mut builder = ProjectBuilder::new();
        let document = builder
            .add_document(
                ".github/workflows/ci.yml",
                workflow,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        run_scripts_in(&builder.build(), document)
    }

    fn run_scripts_in(project: &Project, document: DocumentId) -> Vec<types::RunScript> {
        let languages = ["bash", "sh", "pwsh", "powershell", "cmd", "python"]
            .map(|name| ScriptLanguage::new(name).unwrap())
            .to_vec();
        SubjectOccurrences::collect(project, &CustomShells::default())
            .in_document(&PluginRuleSubject::RunScript { languages }, document)
            .into_iter()
            .map(|found| match found.occurrence {
                Occurrence::RunScript(script) => script,
                Occurrence::DocumentFile | Occurrence::Job(_) | Occurrence::Step(_) => {
                    panic!("expected a run script")
                }
            })
            .collect()
    }

    fn under(text: &str, start: u32, end: u32) -> &str {
        &text[usize::try_from(start).unwrap()..usize::try_from(end).unwrap()]
    }

    #[test]
    fn run_script_arrives_decoded_with_segments_pointing_at_source() {
        let workflow = include_str!("occurrences_fixtures/run-script-with-escapes-workflow.yml");
        let [script] = run_scripts_of(workflow).try_into().unwrap();
        similar_asserts::assert_eq!(actual: script.source.text, expected: "echo \"$HOME\"\techo ${{ matrix.x }}");
        let segments: Vec<(&str, &str, types::SourceSegmentKind)> = script
            .source
            .segments
            .iter()
            .map(|segment| {
                (
                    under(&script.source.text, segment.text.start, segment.text.end),
                    under(workflow, segment.document.start, segment.document.end),
                    segment.kind,
                )
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: segments,
            expected: [
                ("echo ", "echo ", types::SourceSegmentKind::Copied),
                ("\"", "\\\"", types::SourceSegmentKind::EscapeSequence),
                ("$HOME", "$HOME", types::SourceSegmentKind::Copied),
                ("\"", "\\\"", types::SourceSegmentKind::EscapeSequence),
                ("\t", "\\t", types::SourceSegmentKind::EscapeSequence),
                ("echo ${{ matrix.x }}", "echo ${{ matrix.x }}", types::SourceSegmentKind::Copied),
            ]
        );
        similar_asserts::assert_eq!(
            actual: under(workflow, script.step.span.start, script.step.span.end),
            expected: "run: \"echo \\\"$HOME\\\"\\techo ${{ matrix.x }}\""
        );
        similar_asserts::assert_eq!(
            actual: under(workflow, script.source.span.start, script.source.span.end),
            expected: "\"echo \\\"$HOME\\\"\\techo ${{ matrix.x }}\""
        );
        let templates: Vec<(&str, Option<Vec<String>>)> = script
            .templates
            .iter()
            .map(|template| {
                (
                    under(&script.source.text, template.text.start, template.text.end),
                    template.alternatives.clone(),
                )
            })
            .collect();
        similar_asserts::assert_eq!(actual: templates, expected: [("${{ matrix.x }}", None)]);
    }

    #[test]
    fn a_template_with_literal_outcomes_lists_its_alternatives_and_a_plain_script_has_no_templates()
    {
        let workflow =
            include_str!("occurrences_fixtures/template-with-literal-outcomes-workflow.yml");
        let templates: Vec<Vec<(String, Option<Vec<String>>)>> = run_scripts_of(workflow)
            .iter()
            .map(|script| {
                script
                    .templates
                    .iter()
                    .map(|template| {
                        (
                            under(&script.source.text, template.text.start, template.text.end)
                                .to_owned(),
                            template.alternatives.clone(),
                        )
                    })
                    .collect()
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: templates,
            expected: [
                vec![(
                    "${{ github.ref == 'main' && '--fast' || '' }}".to_owned(),
                    Some(vec!["--fast".to_owned(), String::new()])
                )],
                vec![],
            ]
        );
    }

    #[test]
    fn run_script_carries_platform_and_note_stands_at_shell_or_step() {
        let workflow =
            include_str!("occurrences_fixtures/platforms-and-unknown-shells-workflow.yml");
        let mut builder = ProjectBuilder::new();
        let document = builder
            .add_document(
                ".github/workflows/ci.yml",
                workflow,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let project = builder.build();
        let occurrences = SubjectOccurrences::collect(&project, &CustomShells::default());
        let text_at = |location: Location| {
            project
                .source(location.source)
                .and_then(|source| source.slice(location.span))
                .unwrap_or_default()
        };
        #[derive(Debug, PartialEq)]
        enum Outcome {
            Checked(String, types::ShellOrigin, types::OperatingSystem),
            Unchecked(UnknownScriptLanguageReason),
        }
        let mut scripts = run_scripts_in(&project, document).into_iter();
        let outcomes: Vec<(&str, &str, Vec<Outcome>)> = occurrences
            .run_scripts_in(document)
            .map(|found| {
                let outcomes = found
                    .outcomes
                    .iter()
                    .map(|outcome| match outcome {
                        ScriptShellOutcome::Language(language) => {
                            let script=scripts.next().unwrap();
                            similar_asserts::assert_eq!(actual: script.shell.language.as_str(),expected: language.as_str());
                            Outcome::Checked(script.shell.language,script.shell.origin,script.runner.os)
                        }
                        ScriptShellOutcome::ScriptLanguageUnknown(reason) => {
                            Outcome::Unchecked(reason.clone())
                        }
                    })
                    .collect();
                (
                    text_at(found.shell_location),
                    text_at(found.step_location),
                    outcomes,
                )
            })
            .collect();
        similar_asserts::assert_eq!(
            actual: outcomes,
            expected: [
                (
                    "run: echo linux",
                    "run: echo linux",
                    vec![Outcome::Checked(
                        "bash".to_owned(),
                        types::ShellOrigin::RunnerDefault,
                        types::OperatingSystem::Linux,
                    )],
                ),
                (
                    "run: echo windows",
                    "run: echo windows",
                    vec![Outcome::Checked(
                        "pwsh".to_owned(),
                        types::ShellOrigin::RunnerDefault,
                        types::OperatingSystem::Windows,
                    )],
                ),
                (
                    "run: echo container",
                    "run: echo container",
                    vec![Outcome::Checked(
                        "sh".to_owned(),
                        types::ShellOrigin::JobContainerDefault,
                        types::OperatingSystem::Linux,
                    )],
                ),
                (
                    "python",
                    "run: print(1)\n        shell: python",
                    vec![Outcome::Checked(
                        "python".to_owned(),
                        types::ShellOrigin::Step,
                        types::OperatingSystem::Undetermined,
                    )],
                ),
                (
                    "run: echo label",
                    "run: echo label",
                    vec![Outcome::Unchecked(
                        UnknownScriptLanguageReason::RunnerPlatformUnknown {
                            reason: UndeterminedRunnerPlatform::RunsOnLabelsWithoutAKnownPlatform,
                        }
                    )],
                ),
                (
                    "${{ inputs.shell }}",
                    "run: echo defaults",
                    vec![Outcome::Unchecked(
                        UnknownScriptLanguageReason::ShellSetAtRunTime {
                            shell: "${{ inputs.shell }}".to_owned(),
                        }
                    )],
                ),
                (
                    "run: echo container expression",
                    "run: echo container expression",
                    vec![Outcome::Unchecked(
                        UnknownScriptLanguageReason::JobContainerUnknown
                    )],
                ),
            ]
        );
    }

    #[test]
    fn composite_action_run_script_lists_action_path_in_environment() {
        let mut builder = ProjectBuilder::new();
        let workflow = builder
            .add_document(
                ".github/workflows/ci.yml",
                WORKFLOW,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
        let manifest = builder
            .add_document(
                "action.yml",
                MANIFEST,
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName,
            )
            .unwrap();
        let project = builder.build();
        let environments = |document| -> Vec<(bool, bool)> {
            run_scripts_in(&project, document)
                .into_iter()
                .map(|script| {
                    let names = script.step.environment.runtime_names;
                    (
                        names.iter().any(|name| name == "GITHUB_ACTION_PATH"),
                        script.step.environment.unknown_names.is_empty(),
                    )
                })
                .collect()
        };
        similar_asserts::assert_eq!(actual: environments(workflow), expected: [(false, true)]);
        similar_asserts::assert_eq!(actual: environments(manifest), expected: [(true, false)]);
    }

    #[test]
    fn each_shell_origin_dialect_and_input_has_its_plugin_type() {
        let shell_from = |origin| StepShellCommand {
            command_line: "python {0}".to_owned(),
            origin,
            interpreter: "python".to_owned(),
            sh_family: None,
        };
        let language = ScriptLanguage::new("python").unwrap();
        let plugin_shell_from = |origin| types::ShellCommand {
            language: "python".to_owned(),
            invocation: "python {0}".to_owned(),
            successful_status_reads: None,
            command_line: "python {0}".to_owned(),
            origin,
            interpreter: "python".to_owned(),
            sh_family: None,
        };
        similar_asserts::assert_eq!(
            actual: [
                StepShellOrigin::Selected(SettingOrigin::Step),
                StepShellOrigin::Selected(SettingOrigin::JobDefaults),
                StepShellOrigin::Selected(SettingOrigin::WorkflowDefaults),
                StepShellOrigin::RunnerDefault,
                StepShellOrigin::JobContainerDefault,
            ]
            .map(|origin| plugin_shell_command(shell_from(origin),&language,None)),
            expected: [
                types::ShellOrigin::Step,
                types::ShellOrigin::JobDefaults,
                types::ShellOrigin::WorkflowDefaults,
                types::ShellOrigin::RunnerDefault,
                types::ShellOrigin::JobContainerDefault,
            ]
            .map(plugin_shell_from)
        );
        let sh_family_of = |dialect, input| {
            plugin_shell_command(
                StepShellCommand {
                    sh_family: Some(ShFamilyShell { dialect, input }),
                    ..shell_from(StepShellOrigin::RunnerDefault)
                },
                &language,
                None,
            )
            .sh_family
        };
        let options = ShFamilyShellInput::ScriptFile(vec![
            ShellOptionSetting {
                group: ShellOptionGroup::Set,
                name: "errexit",
                state: ShellOptionState::Enabled,
            },
            ShellOptionSetting {
                group: ShellOptionGroup::Shopt,
                name: "extglob",
                state: ShellOptionState::Disabled,
            },
        ]);
        similar_asserts::assert_eq!(
            actual: [
                sh_family_of(ShellDialect::Bash, options),
                sh_family_of(ShellDialect::Sh, ShFamilyShellInput::InvalidArguments),
            ],
            expected: [
                Some(types::ShFamilyShell {
                    dialect: types::ShellDialect::Bash,
                    input: types::ShellScriptInput::ScriptFile(vec![
                        types::ShellOption {
                            group: types::ShellOptionGroup::Set,
                            name: "errexit".to_owned(),
                            enabled: true,
                        },
                        types::ShellOption {
                            group: types::ShellOptionGroup::Shopt,
                            name: "extglob".to_owned(),
                            enabled: false,
                        },
                    ]),
                }),
                Some(types::ShFamilyShell {
                    dialect: types::ShellDialect::Sh,
                    input: types::ShellScriptInput::InvalidArguments,
                }),
            ]
        );
        let other_input = |input| {
            plugin_script_input(&ShFamilyShellInput::Unsupported(
                UnsupportedShellInvocation::RunBlockIsNotReadAsScriptFile(input),
            ))
        };
        let undetermined = |reason| {
            plugin_script_input(&ShFamilyShellInput::Unsupported(
                UnsupportedShellInvocation::UndeterminedArguments(reason),
            ))
        };
        similar_asserts::assert_eq!(
            actual: [
                other_input(ShellInputOtherThanTheScriptFile::ScriptPathAsTheCommandString),
                other_input(ShellInputOtherThanTheScriptFile::CommandStringOtherThanTheScriptPath),
                other_input(ShellInputOtherThanTheScriptFile::StandardInput),
                other_input(ShellInputOtherThanTheScriptFile::ScriptFileOtherThanTheScriptPath),
                other_input(ShellInputOtherThanTheScriptFile::NoOperand),
                other_input(ShellInputOtherThanTheScriptFile::HelpOrVersionOutput),
                other_input(ShellInputOtherThanTheScriptFile::ProgramFromAnInterpreterOption),
                plugin_script_input(&ShFamilyShellInput::Unsupported(
                    UnsupportedShellInvocation::UnrecognizedInterpreter
                )),
            ],
            expected: [
                types::ShellInputOtherThanTheScriptFile::ScriptPathAsTheCommandString,
                types::ShellInputOtherThanTheScriptFile::CommandStringOtherThanTheScriptPath,
                types::ShellInputOtherThanTheScriptFile::StandardInput,
                types::ShellInputOtherThanTheScriptFile::ScriptFileOtherThanTheScriptPath,
                types::ShellInputOtherThanTheScriptFile::NoOperand,
                types::ShellInputOtherThanTheScriptFile::HelpOrVersionOutput,
                types::ShellInputOtherThanTheScriptFile::ProgramFromAnInterpreterOption,
                types::ShellInputOtherThanTheScriptFile::UnrecognizedInterpreter,
            ]
            .map(types::ShellScriptInput::OtherInput)
        );
        similar_asserts::assert_eq!(
            actual: [
                undetermined(UndeterminedShellArguments::TemplateExpression),
                undetermined(UndeterminedShellArguments::SingleQuoteOutsideUnixArgumentRules),
                undetermined(UndeterminedShellArguments::OptionOutsideTheInterpreterTable),
            ],
            expected: [
                types::UndeterminedShellArguments::Expression,
                types::UndeterminedShellArguments::SingleQuoteOutsideUnixArgumentRules,
                types::UndeterminedShellArguments::OptionOutsideTheInterpreterTable,
            ]
            .map(types::ShellScriptInput::UndeterminedArguments)
        );
    }
}
