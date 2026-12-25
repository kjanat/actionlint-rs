use actionlint_diagnostic::Location;
use actionlint_github_actions_expressions::string_alternatives::template_string_alternatives;
use actionlint_github_actions_expressions::syntax::{
    Expression, ExpressionKind, scan_template_expressions,
};
use actionlint_project_model::step_shells::{
    CustomShells, ScriptLanguage, ShellArgumentPlatform, ShellCommandOrigin, ShellDialect,
    ShellInputOtherThanTheScriptFile, ShellInvocation, ShellLanguage, ShellOptionGroup,
    ShellOptionSetting, ShellOptionState, UndeterminedShellArguments, UnsupportedShellInvocation,
    analyze_shell_invocation, sh_family_dialect, shell_interpreter_name, shell_language,
};
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_project_model::{
    DocumentId, DocumentKind, EffectiveShell, InheritedEnvironment, Project, ProjectDocument,
    SettingOrigin, UndeterminedShell, UsesLocation,
};
use actionlint_rule_api::{RunScript, ScopeOwner, StepSettings, Subject};
use actionlint_source_text::{SourceText, Span};
use actionlint_workflow_documents::model::{
    AliasUseSite, EmbeddedExpression, InterpolatedSegment, Job, JobKind, RawValue, RawValueKind,
    ScalarValue, Spanned, Step, StepExecution, StepSequenceOwner, Templated, TemplatedMappingEntry,
    TextSourceOrigin, TextWithSourceMap,
};
use actionlint_workflow_documents::model_queries::{
    MatrixDomains, MatrixKeyDomain, MatrixKeyPresence, MatrixKeyValues, RunnerPlatform,
    matrix_combinations_of, matrix_domains_of,
};

use crate::bindings::actionlint::plugin::types::{self, Document, Occurrence};
use crate::host::PluginRuleSubject;
use crate::unchecked_scripts::UncheckedScriptReason;

pub(crate) struct SubjectOccurrence<'project> {
    pub document: DocumentId,
    pub occurrence: Occurrence,
    pub alias_uses: &'project [AliasUseSite],
    pub called_through: Vec<UsesLocation>,
}

pub(crate) enum ScriptShellOutcome {
    Language {
        language: ScriptLanguage,
        occurrence: Box<Occurrence>,
    },
    Unchecked(UncheckedScriptReason),
}

pub(crate) struct RunScriptOccurrence<'project> {
    pub document: DocumentId,
    pub alias_uses: &'project [AliasUseSite],
    pub called_through: Vec<UsesLocation>,
    pub outcomes: Vec<ScriptShellOutcome>,
    pub shell_location: Location,
    pub step_location: Location,
}

pub(crate) struct OccurrenceToCheck<'found> {
    pub occurrence: &'found Occurrence,
    pub alias_uses: &'found [AliasUseSite],
    pub called_through: &'found [UsesLocation],
}

pub(crate) struct SubjectOccurrences<'project> {
    document_files: Vec<SubjectOccurrence<'project>>,
    jobs: Vec<SubjectOccurrence<'project>>,
    steps: Vec<SubjectOccurrence<'project>>,
    run_scripts: Vec<RunScriptOccurrence<'project>>,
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
        let steps = graph_and_expressions
            .call_graph()
            .step_sites()
            .into_iter()
            .filter(|site| reports_its_own_findings(site.document))
            .map(|site| SubjectOccurrence {
                document: site.document.id(),
                occurrence: Occurrence::Step(step_view(
                    site.document.source(),
                    site.owner,
                    site.step,
                )),
                alias_uses: &site.step.alias_uses,
                called_through: Vec::new(),
            })
            .collect();
        let run_scripts = RunScript::occurrences(&graph_and_expressions)
            .iter()
            .filter(|occurrence| reports_its_own_findings(occurrence.scope().document))
            .map(|occurrence| {
                let view = occurrence.view();
                let scope = occurrence.scope();
                let settings = occurrence.inherited();
                let (composite, job) = match scope.owner {
                    ScopeOwner::Steps(StepSequenceOwner::CompositeAction { .. }) => (true, None),
                    ScopeOwner::Steps(StepSequenceOwner::Job { job, .. }) => (false, Some(job)),
                    ScopeOwner::DocumentFile
                    | ScopeOwner::Workflow { .. }
                    | ScopeOwner::Job { .. }
                    | ScopeOwner::ActionManifest { .. } => (false, None),
                };
                let source = scope.document.source();
                let script = ScriptWithoutShell::of(
                    view.step,
                    view.run.script.as_ref(),
                    view.script,
                    settings,
                    composite,
                );
                let outcomes = shell_outcomes(settings, job, source, shells)
                    .into_iter()
                    .map(|outcome| match outcome {
                        ShellOutcome::Command { language, shell } => ScriptShellOutcome::Language {
                            occurrence: Box::new(Occurrence::RunScript(
                                script.with_shell(&language, shell),
                            )),
                            language,
                        },
                        ShellOutcome::Unchecked(reason) => ScriptShellOutcome::Unchecked(reason),
                    })
                    .collect();
                RunScriptOccurrence {
                    document: scope.document.id(),
                    alias_uses: scope.alias_uses,
                    called_through: occurrence.called_through().to_vec(),
                    outcomes,
                    shell_location: Location {
                        source: source.id(),
                        span: written_shell_span(settings.shell).unwrap_or(view.step.span),
                    },
                    step_location: Location {
                        source: source.id(),
                        span: view.step.span,
                    },
                }
            })
            .collect();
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
                occurrence: &found.occurrence,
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
        self.run_scripts_in(document)
            .flat_map(|found| {
                found
                    .outcomes
                    .iter()
                    .filter_map(move |outcome| match outcome {
                        ScriptShellOutcome::Language {
                            language,
                            occurrence,
                        } if subject.reads_script_language(language) => Some(OccurrenceToCheck {
                            occurrence: occurrence.as_ref(),
                            alias_uses: found.alias_uses,
                            called_through: &found.called_through,
                        }),
                        ScriptShellOutcome::Language { .. } | ScriptShellOutcome::Unchecked(_) => {
                            None
                        }
                    })
            })
            .collect()
    }

    pub fn run_scripts_in(
        &self,
        document: DocumentId,
    ) -> impl Iterator<Item = &RunScriptOccurrence<'project>> {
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

fn step_view(source: &SourceText, owner: StepSequenceOwner<'_>, step: &Step) -> types::Step {
    types::Step {
        span: plugin_span(step.span),
        id: step.id.as_ref().map(spanned_text),
        name: step.name.as_ref().map(|name| templated_text(source, name)),
        owner: match owner {
            StepSequenceOwner::Job { job, .. } => types::StepOwner::Job(spanned_text(&job.id)),
            StepSequenceOwner::CompositeAction { .. } => types::StepOwner::CompositeAction,
        },
        execution: match &step.execution {
            StepExecution::RunScript(run) => types::StepExecution::RunScript(types::RunStep {
                script: run
                    .script
                    .as_ref()
                    .map(|script| templated_text(source, script)),
                shell: run
                    .shell
                    .as_ref()
                    .map(|shell| templated_text(source, shell)),
            }),
            StepExecution::UsesAction(uses) => {
                types::StepExecution::UsesAction(types::UsesAction {
                    reference: uses
                        .uses
                        .as_ref()
                        .map(|specification| spanned_text(&specification.text)),
                })
            }
            StepExecution::WaitForBackgroundSteps(_)
            | StepExecution::WaitForAllBackgroundSteps(_)
            | StepExecution::CancelBackgroundStep(_)
            | StepExecution::Ambiguous(_)
            | StepExecution::Undetermined => types::StepExecution::Other,
        },
    }
}

struct ScriptWithoutShell {
    step: types::Span,
    span: types::Span,
    text: String,
    segments: Vec<types::SourceSegment>,
    templates: Vec<types::ScriptTemplate>,
    platform: types::RunnerPlatform,
    environment: types::EnvironmentNames,
}

impl ScriptWithoutShell {
    fn of(
        step: &Step,
        script_value: Option<&Templated<String>>,
        script: &TextWithSourceMap,
        settings: &StepSettings<'_>,
        composite: bool,
    ) -> Self {
        Self {
            step: plugin_span(step.span),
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
                        TextSourceOrigin::EscapeSequence => {
                            types::SourceSegmentKind::EscapeSequence
                        }
                        TextSourceOrigin::LineBreaks => types::SourceSegmentKind::LineBreaks,
                    },
                })
                .collect(),
            templates: script_templates(&script.text),
            platform: match settings.runner.platform {
                RunnerPlatform::MacOsOrLinux => types::RunnerPlatform::LinuxOrMacos,
                RunnerPlatform::Windows => types::RunnerPlatform::Windows,
                RunnerPlatform::Undetermined(_) => types::RunnerPlatform::Undetermined,
            },
            environment: environment_names(&settings.environment, composite),
        }
    }

    fn with_shell(
        &self,
        language: &ScriptLanguage,
        shell: types::ShellCommand,
    ) -> types::RunScript {
        types::RunScript {
            step: self.step,
            span: self.span,
            text: self.text.clone(),
            segments: self.segments.clone(),
            templates: self.templates.clone(),
            language: language.as_str().to_owned(),
            shell,
            platform: self.platform,
            environment: self.environment.clone(),
        }
    }
}

fn script_templates(text: &str) -> Vec<types::ScriptTemplate> {
    scan_template_expressions(text)
        .terminated_expressions
        .into_iter()
        .map(|location| types::ScriptTemplate {
            text: text_range(location.delimited_span),
            alternatives: text
                .get(location.inner_span.start().to_usize()..location.inner_span.end().to_usize())
                .and_then(template_string_alternatives),
        })
        .collect()
}

const BASH_COMMAND: &str = "bash";

const WINDOWS_DEFAULT_COMMAND: &str = "pwsh";

const CONTAINER_DEFAULT_COMMAND: &str = "sh";

const MAXIMUM_SHELL_OUTCOMES: usize = 32;

const MATRIX_CONTEXT: &str = "matrix";

enum ShellOutcome {
    Command {
        language: ScriptLanguage,
        shell: types::ShellCommand,
    },
    Unchecked(UncheckedScriptReason),
}

fn written_shell_span(shell: EffectiveShell<'_>) -> Option<Span> {
    match shell {
        EffectiveShell::Selected { selection, .. } => Some(selection.span()),
        EffectiveShell::RunnerDefault { .. }
        | EffectiveShell::JobContainerDefault
        | EffectiveShell::Undetermined(_) => None,
    }
}

fn shell_origin(origin: SettingOrigin) -> types::ShellOrigin {
    match origin {
        SettingOrigin::Step => types::ShellOrigin::Step,
        SettingOrigin::JobDefaults => types::ShellOrigin::JobDefaults,
        SettingOrigin::WorkflowDefaults => types::ShellOrigin::WorkflowDefaults,
    }
}

fn shell_outcomes(
    settings: &StepSettings<'_>,
    job: Option<&Job>,
    source: &SourceText,
    shells: &CustomShells,
) -> Vec<ShellOutcome> {
    let argument_platform = match settings.runner.platform {
        RunnerPlatform::MacOsOrLinux => ShellArgumentPlatform::Unix,
        RunnerPlatform::Windows | RunnerPlatform::Undetermined(_) => {
            ShellArgumentPlatform::WindowsOrUndetermined
        }
    };
    let selected = |command_line: &str, origin| {
        command_outcome(
            command_line,
            shell_origin(origin),
            ShellCommandOrigin::Selected,
            argument_platform,
            shells,
        )
    };
    match settings.shell {
        EffectiveShell::Selected { selection, origin } => {
            match literal_command_lines(selection, job) {
                Some(command_lines) => command_lines
                    .iter()
                    .map(|command_line| selected(command_line, origin))
                    .collect(),
                None => vec![ShellOutcome::Unchecked(
                    UncheckedScriptReason::ShellSetAtRunTime {
                        shell: source
                            .slice(selection.span())
                            .unwrap_or_default()
                            .to_owned(),
                    },
                )],
            }
        }
        // The runner runs a script without a shell through bash on Linux and macOS.
        //
        // - [`ScriptHandler.cs`, line 201][default-shell]
        //
        // [default-shell]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandler.cs#L201
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::MacOsOrLinux,
        } => vec![command_outcome(
            BASH_COMMAND,
            types::ShellOrigin::RunnerDefault,
            ShellCommandOrigin::RunnerDefault,
            argument_platform,
            shells,
        )],
        // The runner runs a script without a shell through pwsh on Windows.
        //
        // - [`ScriptHandler.cs`, line 190][windows-default-shell]
        //
        // [windows-default-shell]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Runner.Worker/Handlers/ScriptHandler.cs#L190
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Windows,
        } => vec![command_outcome(
            WINDOWS_DEFAULT_COMMAND,
            types::ShellOrigin::RunnerDefault,
            ShellCommandOrigin::RunnerDefault,
            argument_platform,
            shells,
        )],
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Undetermined(reason),
        } => vec![ShellOutcome::Unchecked(
            UncheckedScriptReason::RunnerPlatformUnknown { reason },
        )],
        EffectiveShell::JobContainerDefault => vec![command_outcome(
            CONTAINER_DEFAULT_COMMAND,
            types::ShellOrigin::JobContainerDefault,
            ShellCommandOrigin::RunnerDefault,
            ShellArgumentPlatform::Unix,
            shells,
        )],
        EffectiveShell::Undetermined(UndeterminedShell::CompositeStepWithoutShell) => Vec::new(),
        EffectiveShell::Undetermined(UndeterminedShell::RunDefaultsWrittenAsExpression) => {
            vec![ShellOutcome::Unchecked(
                UncheckedScriptReason::RunDefaultsSetAtRunTime,
            )]
        }
        EffectiveShell::Undetermined(UndeterminedShell::JobContainerUndetermined) => {
            vec![ShellOutcome::Unchecked(
                UncheckedScriptReason::JobContainerUnknown,
            )]
        }
    }
}

fn literal_command_lines(selection: &Templated<String>, job: Option<&Job>) -> Option<Vec<String>> {
    let Some(combinations) = job
        .and_then(matrix_combinations_of)
        .filter(|combinations| !combinations.is_empty())
    else {
        let keys_with_several_values: Vec<String> = matrix_keys_in(selection)
            .into_iter()
            .filter(|key| {
                job.and_then(|job| matrix_key_outcomes(key, job))
                    .is_none_or(|values| values.len() > 1)
            })
            .collect();
        let varying_key = match keys_with_several_values.as_slice() {
            [] => None,
            [key] => Some(key),
            [_, _, ..] => return None,
        };
        let Some(varying_key) = varying_key else {
            return command_lines_with(selection, |expression| {
                template_string_alternatives(&expression.text)
                    .or_else(|| matrix_key_outcomes(&matrix_key(&expression.expression)?, job?))
            });
        };
        let mut command_lines: Vec<String> = Vec::new();
        for value in matrix_key_outcomes(varying_key, job?)? {
            let with_this_value = command_lines_with(selection, |expression| {
                template_string_alternatives(&expression.text).or_else(|| {
                    let key = matrix_key(&expression.expression)?;
                    if key == *varying_key {
                        Some(vec![value.clone()])
                    } else {
                        matrix_key_outcomes(&key, job?)
                    }
                })
            })?;
            for command_line in with_this_value {
                if command_lines.contains(&command_line) {
                    continue;
                }
                if command_lines.len() == MAXIMUM_SHELL_OUTCOMES {
                    return None;
                }
                command_lines.push(command_line);
            }
        }
        return Some(command_lines);
    };
    let mut command_lines: Vec<String> = Vec::new();
    for combination in &combinations {
        let in_combination = command_lines_with(selection, |expression| {
            template_string_alternatives(&expression.text).or_else(|| {
                let key = matrix_key(&expression.expression)?;
                let (_, value) = combination.iter().find(|(name, _)| *name == key)?;
                Some(vec![string_value(value)?])
            })
        })?;
        for command_line in in_combination {
            if command_lines.contains(&command_line) {
                continue;
            }
            if command_lines.len() == MAXIMUM_SHELL_OUTCOMES {
                return None;
            }
            command_lines.push(command_line);
        }
    }
    Some(command_lines)
}

fn command_lines_with(
    selection: &Templated<String>,
    expression_outcomes: impl Fn(&EmbeddedExpression) -> Option<Vec<String>>,
) -> Option<Vec<String>> {
    let parts: Vec<Vec<String>> = match selection {
        Templated::Literal(literal) => vec![vec![literal.value.clone()]],
        Templated::SingleExpression(expression) => vec![expression_outcomes(expression)?],
        Templated::Interpolated(interpolated) => interpolated
            .segments
            .iter()
            .map(|segment| match segment {
                InterpolatedSegment::Text(text) => Some(vec![text.value.clone()]),
                InterpolatedSegment::Expression(expression) => expression_outcomes(expression),
            })
            .collect::<Option<_>>()?,
    };
    let mut command_lines = vec![String::new()];
    for alternatives in parts {
        let mut extended: Vec<String> = Vec::new();
        for command_line in &command_lines {
            for alternative in &alternatives {
                let joined = format!("{command_line}{alternative}");
                if extended.contains(&joined) {
                    continue;
                }
                if extended.len() == MAXIMUM_SHELL_OUTCOMES {
                    return None;
                }
                extended.push(joined);
            }
        }
        command_lines = extended;
    }
    Some(command_lines)
}

fn matrix_keys_in(selection: &Templated<String>) -> Vec<String> {
    let expressions: Vec<&EmbeddedExpression> = match selection {
        Templated::Literal(_) => Vec::new(),
        Templated::SingleExpression(expression) => vec![expression],
        Templated::Interpolated(interpolated) => interpolated
            .segments
            .iter()
            .filter_map(|segment| match segment {
                InterpolatedSegment::Text(_) => None,
                InterpolatedSegment::Expression(expression) => Some(expression),
            })
            .collect(),
    };
    let mut keys: Vec<String> = Vec::new();
    for key in expressions
        .into_iter()
        .filter_map(|expression| matrix_key(&expression.expression))
    {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

fn matrix_key(expression: &Expression) -> Option<String> {
    let ExpressionKind::PropertyDereference { receiver, property } = &expression.kind else {
        return None;
    };
    let ExpressionKind::ContextAccess(context) = &receiver.kind else {
        return None;
    };
    if context.case_insensitive_name() != MATRIX_CONTEXT {
        return None;
    }
    Some(property.case_insensitive_name().to_owned())
}

fn string_value(value: &RawValue) -> Option<String> {
    match &value.kind {
        RawValueKind::Scalar(ScalarValue::String(text)) => Some(text.clone()),
        RawValueKind::Scalar(_)
        | RawValueKind::SingleExpression(_)
        | RawValueKind::Interpolated(_)
        | RawValueKind::Sequence(_)
        | RawValueKind::Mapping(_)
        | RawValueKind::Unavailable => None,
    }
}

fn matrix_key_outcomes(key: &str, job: &Job) -> Option<Vec<String>> {
    let MatrixDomains::Keys(keys) = matrix_domains_of(job) else {
        return None;
    };
    let Some(MatrixKeyDomain {
        values: MatrixKeyValues::Enumerated(values),
        presence: MatrixKeyPresence::InEveryCombination,
        ..
    }) = keys.iter().find(|domain| domain.name == key)
    else {
        return None;
    };
    values.iter().map(|value| string_value(value)).collect()
}

fn command_outcome(
    command_line: &str,
    origin: types::ShellOrigin,
    command_origin: ShellCommandOrigin,
    argument_platform: ShellArgumentPlatform,
    shells: &CustomShells,
) -> ShellOutcome {
    let interpreter = shell_interpreter_name(command_line);
    let (language, sh_family) = match shell_language(command_line, shells) {
        ShellLanguage::BuiltinShell(language) => (
            language,
            sh_family_dialect(interpreter).map(|dialect| types::ShFamilyShell {
                dialect: plugin_shell_dialect(dialect),
                input: script_input(analyze_shell_invocation(
                    command_line,
                    command_origin,
                    argument_platform,
                )),
            }),
        ),
        ShellLanguage::CustomShell(custom) => (
            custom.language().clone(),
            custom
                .language()
                .sh_family_dialect()
                .map(|dialect| types::ShFamilyShell {
                    dialect: plugin_shell_dialect(dialect),
                    input: types::ShellScriptInput::ScriptFile(
                        custom
                            .shell_command_options()
                            .iter()
                            .map(shell_option)
                            .collect(),
                    ),
                }),
        ),
        ShellLanguage::UnknownCustomShell => {
            return ShellOutcome::Unchecked(UncheckedScriptReason::UnknownShell {
                command: command_line.to_owned(),
            });
        }
    };
    ShellOutcome::Command {
        language,
        shell: types::ShellCommand {
            command_line: command_line.to_owned(),
            origin,
            interpreter: interpreter.to_owned(),
            sh_family,
        },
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

fn script_input(invocation: ShellInvocation) -> types::ShellScriptInput {
    match invocation {
        ShellInvocation::ReadsRunBlockAsScriptFile {
            shell_command_options,
            ..
        } => types::ShellScriptInput::ScriptFile(
            shell_command_options
                .settings()
                .iter()
                .map(shell_option)
                .collect(),
        ),
        ShellInvocation::StopsBeforeTheScript(_) => types::ShellScriptInput::InvalidArguments,
        ShellInvocation::Unsupported(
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
        ShellInvocation::Unsupported(UnsupportedShellInvocation::UnrecognizedInterpreter) => {
            types::ShellScriptInput::OtherInput(
                types::ShellInputOtherThanTheScriptFile::UnrecognizedInterpreter,
            )
        }
        ShellInvocation::Unsupported(UnsupportedShellInvocation::UndeterminedArguments(reason)) => {
            types::ShellScriptInput::UndeterminedArguments(match reason {
                UndeterminedShellArguments::TemplateExpression => {
                    types::UndeterminedShellArguments::Expression
                }
                UndeterminedShellArguments::SingleQuoteOutsideUnixArgumentRules => {
                    types::UndeterminedShellArguments::SingleQuoteOutsideUnixArgumentRules
                }
                UndeterminedShellArguments::OptionOutsideTheInterpreterTable => {
                    types::UndeterminedShellArguments::OptionOutsideTheInterpreterTable
                }
            })
        }
    }
}

const RUNTIME_ENVIRONMENT_NAMES: &[&str] = &[
    "CI",
    "GITHUB_ACTION",
    "GITHUB_ACTIONS",
    "GITHUB_ACTION_REF",
    "GITHUB_ACTION_REPOSITORY",
    "GITHUB_ACTOR",
    "GITHUB_ACTOR_ID",
    "GITHUB_API_URL",
    "GITHUB_BASE_REF",
    "GITHUB_ENV",
    "GITHUB_EVENT_NAME",
    "GITHUB_EVENT_PATH",
    "GITHUB_GRAPHQL_URL",
    "GITHUB_HEAD_REF",
    "GITHUB_JOB",
    "GITHUB_OUTPUT",
    "GITHUB_PATH",
    "GITHUB_REF",
    "GITHUB_REF_NAME",
    "GITHUB_REF_PROTECTED",
    "GITHUB_REF_TYPE",
    "GITHUB_REPOSITORY",
    "GITHUB_REPOSITORY_ID",
    "GITHUB_REPOSITORY_OWNER",
    "GITHUB_REPOSITORY_OWNER_ID",
    "GITHUB_RETENTION_DAYS",
    "GITHUB_RUN_ATTEMPT",
    "GITHUB_RUN_ID",
    "GITHUB_RUN_NUMBER",
    "GITHUB_SERVER_URL",
    "GITHUB_SHA",
    "GITHUB_STATE",
    "GITHUB_STEP_SUMMARY",
    "GITHUB_TRIGGERING_ACTOR",
    "GITHUB_WORKFLOW",
    "GITHUB_WORKFLOW_REF",
    "GITHUB_WORKFLOW_SHA",
    "GITHUB_WORKSPACE",
    "RUNNER_ARCH",
    "RUNNER_DEBUG",
    "RUNNER_ENVIRONMENT",
    "RUNNER_NAME",
    "RUNNER_OS",
    "RUNNER_TEMP",
    "RUNNER_TOOL_CACHE",
];

const COMPOSITE_ONLY_RUNTIME_ENVIRONMENT_NAMES: &[&str] = &["GITHUB_ACTION_PATH"];

fn environment_names(
    environment: &InheritedEnvironment<'_>,
    composite: bool,
) -> types::EnvironmentNames {
    let mut complete = matches!(environment, InheritedEnvironment::Known { .. });
    let mut names: Vec<String> = Vec::new();
    for block in environment.blocks() {
        let Templated::Literal(mapping) = block else {
            complete = false;
            continue;
        };
        for entry in &mapping.value.entries {
            match entry {
                TemplatedMappingEntry::Named { name, .. } => names.push(name.value.clone()),
                TemplatedMappingEntry::ComputedName { .. }
                | TemplatedMappingEntry::Inserted { .. } => complete = false,
            }
        }
    }
    let runtime = RUNTIME_ENVIRONMENT_NAMES.iter().chain(
        COMPOSITE_ONLY_RUNTIME_ENVIRONMENT_NAMES
            .iter()
            .filter(|_| composite),
    );
    names.extend(runtime.map(|name| (*name).to_owned()));
    let mut unique: Vec<String> = Vec::with_capacity(names.len());
    for name in names {
        if !unique.contains(&name) {
            unique.push(name);
        }
    }
    types::EnvironmentNames {
        names: unique,
        complete,
    }
}

#[cfg(test)]
mod tests {
    use actionlint_project_model::step_shells::CustomShell;
    use actionlint_project_model::{DocumentRole, ProjectBuilder};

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
        similar_asserts::assert_eq!(actual: run.id, expected: Some(spanned_in(WORKFLOW, "greet")));
        similar_asserts::assert_eq!(actual: run.name, expected: Some(spanned_in(WORKFLOW, "Greet")));
        similar_asserts::assert_eq!(
            actual: run.owner,
            expected: types::StepOwner::Job(spanned_in(WORKFLOW, "build"))
        );
        similar_asserts::assert_eq!(
            actual: run.execution,
            expected: types::StepExecution::RunScript(types::RunStep {
                script: Some(spanned_in(WORKFLOW, "echo hi")),
                shell: Some(spanned_in(WORKFLOW, "bash")),
            })
        );
        similar_asserts::assert_eq!(
            actual: uses.execution,
            expected: types::StepExecution::UsesAction(types::UsesAction {
                reference: Some(spanned_in(WORKFLOW, "actions/checkout@v4")),
            })
        );
        similar_asserts::assert_eq!(actual: uses.name, expected: None);
        similar_asserts::assert_eq!(actual: other.execution, expected: types::StepExecution::Other);
        let composite = in_document(PluginRuleSubject::Step, manifest);
        let [Occurrence::Step(composite)] = composite.as_slice() else {
            panic!("{composite:?}");
        };
        similar_asserts::assert_eq!(actual: composite.owner, expected: types::StepOwner::CompositeAction);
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
    fn a_workflow_reached_only_through_a_call_gives_no_occurrence_of_any_subject() {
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
                            types::StepExecution::Other => "other step".to_owned(),
                        },
                        Occurrence::RunScript(script) => format!("run script {}", script.text),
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
        SubjectOccurrences::collect(project, &CustomShells::default())
            .run_scripts_in(document)
            .flat_map(|found| &found.outcomes)
            .map(|outcome| match outcome {
                ScriptShellOutcome::Language { occurrence, .. } => match occurrence.as_ref() {
                    Occurrence::RunScript(script) => script.clone(),
                    other @ (Occurrence::DocumentFile
                    | Occurrence::Job(_)
                    | Occurrence::Step(_)) => panic!("{other:?}"),
                },
                ScriptShellOutcome::Unchecked(reason) => panic!("{reason}"),
            })
            .collect()
    }

    fn under(text: &str, start: u32, end: u32) -> &str {
        &text[usize::try_from(start).unwrap()..usize::try_from(end).unwrap()]
    }

    #[test]
    fn a_run_script_arrives_decoded_with_segments_that_point_at_its_source() {
        let workflow = include_str!("occurrences_fixtures/run-script-with-escapes-workflow.yml");
        let [script] = run_scripts_of(workflow).try_into().unwrap();
        similar_asserts::assert_eq!(actual: script.text, expected: "echo \"$HOME\"\techo ${{ matrix.x }}");
        let segments: Vec<(&str, &str, types::SourceSegmentKind)> = script
            .segments
            .iter()
            .map(|segment| {
                (
                    under(&script.text, segment.text.start, segment.text.end),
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
            actual: under(workflow, script.step.start, script.step.end),
            expected: "run: \"echo \\\"$HOME\\\"\\techo ${{ matrix.x }}\""
        );
        similar_asserts::assert_eq!(
            actual: under(workflow, script.span.start, script.span.end),
            expected: "\"echo \\\"$HOME\\\"\\techo ${{ matrix.x }}\""
        );
        let templates: Vec<(&str, Option<Vec<String>>)> = script
            .templates
            .iter()
            .map(|template| {
                (
                    under(&script.text, template.text.start, template.text.end),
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
                            under(&script.text, template.text.start, template.text.end).to_owned(),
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

    fn sh_family(dialect: types::ShellDialect, options: &[(&str, bool)]) -> types::ShFamilyShell {
        types::ShFamilyShell {
            dialect,
            input: types::ShellScriptInput::ScriptFile(
                options
                    .iter()
                    .map(|(name, enabled)| types::ShellOption {
                        group: types::ShellOptionGroup::Set,
                        name: (*name).to_owned(),
                        enabled: *enabled,
                    })
                    .collect(),
            ),
        }
    }

    #[derive(Debug, PartialEq)]
    enum Outcome {
        Checked {
            language: String,
            shell: types::ShellCommand,
            platform: types::RunnerPlatform,
        },
        Unchecked {
            note: String,
            at: String,
        },
    }

    fn checked(
        language: &str,
        command_line: &str,
        origin: types::ShellOrigin,
        interpreter: &str,
        sh_family: Option<types::ShFamilyShell>,
    ) -> Outcome {
        Outcome::Checked {
            language: language.to_owned(),
            shell: types::ShellCommand {
                command_line: command_line.to_owned(),
                origin,
                interpreter: interpreter.to_owned(),
                sh_family,
            },
            platform: types::RunnerPlatform::LinuxOrMacos,
        }
    }

    fn unchecked(note: &str, at: &str) -> Outcome {
        Outcome::Unchecked {
            note: note.to_owned(),
            at: at.to_owned(),
        }
    }

    fn outcomes_of(workflow: &str, shells: &CustomShells) -> Vec<Vec<Outcome>> {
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
        SubjectOccurrences::collect(&project, shells)
            .run_scripts_in(document)
            .map(|found| {
                found
                    .outcomes
                    .iter()
                    .map(|outcome| match outcome {
                        ScriptShellOutcome::Language {
                            language,
                            occurrence,
                        } => {
                            let Occurrence::RunScript(script) = occurrence.as_ref() else {
                                panic!("{occurrence:?}");
                            };
                            similar_asserts::assert_eq!(actual: script.language.as_str(), expected: language.as_str());
                            Outcome::Checked {
                                language: script.language.clone(),
                                shell: script.shell.clone(),
                                platform: script.platform,
                            }
                        }
                        ScriptShellOutcome::Unchecked(reason) => unchecked(
                            &reason.to_string(),
                            &workflow[found.shell_location.span.start().to_usize()
                                ..found.shell_location.span.end().to_usize()],
                        ),
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn the_language_and_shell_of_a_script_follow_its_command_origin_and_shell_options() {
        let workflow = include_str!("occurrences_fixtures/shells-by-origin-workflow.yml");
        let other = include_str!("occurrences_fixtures/shells-by-runner-workflow.yml");
        let shells = CustomShells::default();
        similar_asserts::assert_eq!(
            actual: outcomes_of(workflow, &shells),
            expected: [
                vec![checked(
                    "sh",
                    "sh",
                    types::ShellOrigin::WorkflowDefaults,
                    "sh",
                    Some(sh_family(types::ShellDialect::Sh, &[("errexit", true)]))
                )],
                vec![checked("python", "python", types::ShellOrigin::Step, "python", None)],
                vec![checked(
                    "bash",
                    "bash -eo pipefail -c {0}",
                    types::ShellOrigin::Step,
                    "bash",
                    Some(types::ShFamilyShell {
                        dialect: types::ShellDialect::Bash,
                        input: types::ShellScriptInput::OtherInput(
                            types::ShellInputOtherThanTheScriptFile::ScriptPathAsTheCommandString,
                        ),
                    })
                )],
                vec![checked(
                    "bash",
                    "bash --noprofile -x {0}",
                    types::ShellOrigin::JobDefaults,
                    "bash",
                    Some(sh_family(types::ShellDialect::Bash, &[("xtrace", true)]))
                )],
                vec![unchecked(
                    r#""${{ matrix.shell }}": not checked (shell set at run time)"#,
                    "${{ matrix.shell }}"
                )],
            ]
        );
        similar_asserts::assert_eq!(
            actual: outcomes_of(other, &shells),
            expected: [
                vec![checked(
                    "bash",
                    "bash",
                    types::ShellOrigin::RunnerDefault,
                    "bash",
                    Some(sh_family(types::ShellDialect::Bash, &[("errexit", true)]))
                )],
                vec![checked(
                    "sh",
                    "sh",
                    types::ShellOrigin::JobContainerDefault,
                    "sh",
                    Some(sh_family(types::ShellDialect::Sh, &[("errexit", true)]))
                )],
                vec![Outcome::Checked {
                    language: "pwsh".to_owned(),
                    shell: types::ShellCommand {
                        command_line: "pwsh".to_owned(),
                        origin: types::ShellOrigin::RunnerDefault,
                        interpreter: "pwsh".to_owned(),
                        sh_family: None,
                    },
                    platform: types::RunnerPlatform::Windows,
                }],
                vec![unchecked(
                    r#""run": not checked (runs-on names no platform)"#,
                    "run: echo 8"
                )],
            ]
        );
    }

    #[test]
    fn the_shells_table_gives_a_custom_shell_its_language_and_shell_options() {
        let workflow = include_str!("occurrences_fixtures/custom-shells-workflow.yml");
        let language = |name: &str| ScriptLanguage::new(name).unwrap();
        let shells = CustomShells::new(vec![
            CustomShell::new("nix develop -c bash {0}", language("bash"))
                .with_shell_command_options(vec![ShellOptionSetting {
                    group: ShellOptionGroup::Set,
                    name: "errexit",
                    state: ShellOptionState::Enabled,
                }]),
            CustomShell::new("actions-shell rust-script {0}", language("rust")),
        ]);
        similar_asserts::assert_eq!(
            actual: outcomes_of(workflow, &shells),
            expected: [
                vec![checked(
                    "bash",
                    "nix  develop -c bash {0}",
                    types::ShellOrigin::Step,
                    "nix",
                    Some(sh_family(types::ShellDialect::Bash, &[("errexit", true)]))
                )],
                vec![checked(
                    "rust",
                    "actions-shell rust-script {0}",
                    types::ShellOrigin::Step,
                    "actions-shell",
                    None
                )],
                vec![unchecked(
                    r#""/opt/py/bin/python3 {0}": not checked (unknown shell)"#,
                    "/opt/py/bin/python3 {0}"
                )],
            ]
        );
    }

    #[test]
    fn a_shell_expression_with_literal_outcomes_gives_one_script_per_outcome() {
        let workflow = include_str!("occurrences_fixtures/shell-expressions-workflow.yml");
        let bash_with = |command_line: &str, option: &str| {
            checked(
                "bash",
                command_line,
                types::ShellOrigin::Step,
                "bash",
                Some(sh_family(types::ShellDialect::Bash, &[(option, true)])),
            )
        };
        similar_asserts::assert_eq!(
            actual: outcomes_of(workflow, &CustomShells::default()),
            expected: [
                vec![
                    checked(
                        "bash",
                        "bash",
                        types::ShellOrigin::Step,
                        "bash",
                        Some(types::ShFamilyShell {
                            dialect: types::ShellDialect::Bash,
                            input: types::ShellScriptInput::ScriptFile(vec![
                                types::ShellOption {
                                    group: types::ShellOptionGroup::Set,
                                    name: "errexit".to_owned(),
                                    enabled: true,
                                },
                                types::ShellOption {
                                    group: types::ShellOptionGroup::Set,
                                    name: "pipefail".to_owned(),
                                    enabled: true,
                                },
                            ]),
                        })
                    ),
                    checked("pwsh", "pwsh", types::ShellOrigin::Step, "pwsh", None),
                ],
                vec![bash_with("bash -e {0}", "errexit"), bash_with("bash -x {0}", "xtrace")],
                vec![
                    checked(
                        "sh",
                        "sh",
                        types::ShellOrigin::Step,
                        "sh",
                        Some(sh_family(types::ShellDialect::Sh, &[("errexit", true)]))
                    ),
                    unchecked(
                        r#""nix-shell {0}": not checked (unknown shell)"#,
                        "${{ github.ref == 'main' && 'sh' || 'nix-shell {0}' }}"
                    ),
                ],
                vec![unchecked(
                    r#""${{ inputs.shell }}": not checked (shell set at run time)"#,
                    "${{ inputs.shell }}"
                )],
                vec![unchecked(
                    r#""defaults.run": not checked (set at run time)"#,
                    "run: echo 5"
                )],
                vec![unchecked(
                    r#""run": not checked (job container unknown)"#,
                    "run: echo 6"
                )],
            ]
        );
    }

    #[test]
    fn a_matrix_key_repeated_in_a_shell_takes_one_value_in_each_outcome() {
        let workflow =
            include_str!("occurrences_fixtures/repeated-matrix-key-in-shell-workflow.yml");
        let shell = "./tools/${{ matrix.tool }}/${{ matrix.tool }} {0}";
        similar_asserts::assert_eq!(
            actual: outcomes_of(workflow, &CustomShells::default()),
            expected: [vec![
                unchecked(r#""./tools/bash/bash {0}": not checked (unknown shell)"#, shell),
                unchecked(r#""./tools/python/python {0}": not checked (unknown shell)"#, shell),
            ]]
        );
    }

    #[test]
    fn a_shell_with_too_many_or_non_text_outcomes_is_set_at_run_time() {
        let workflow = include_str!("occurrences_fixtures/shells-set-at-run-time-workflow.yml");
        let set_at_run_time = |shell: &str| {
            vec![unchecked(
                &format!(r#""{shell}": not checked (shell set at run time)"#),
                shell,
            )]
        };
        similar_asserts::assert_eq!(
            actual: outcomes_of(workflow, &CustomShells::default()),
            expected: [
                set_at_run_time("${{ matrix.first }} ${{ matrix.second }}"),
                set_at_run_time("${{ matrix.number }}"),
                set_at_run_time("${{ matrix.extra }}"),
                set_at_run_time("${{ matrix.missing }}"),
                set_at_run_time("${{ fromJSON(inputs.shells).first }}"),
            ]
        );
    }

    #[test]
    fn a_composite_step_has_no_outcome_without_a_shell_and_no_matrix_for_its_shell_expression() {
        let composite = include_str!("occurrences_fixtures/composite-shell-expressions-action.yml");
        let mut builder = ProjectBuilder::new();
        let manifest = builder
            .add_document(
                "action.yml",
                composite,
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName,
            )
            .unwrap();
        let project = builder.build();
        let outcomes: Vec<Vec<String>> =
            SubjectOccurrences::collect(&project, &CustomShells::default())
                .run_scripts_in(manifest)
                .map(|found| {
                    found
                        .outcomes
                        .iter()
                        .map(|outcome| match outcome {
                            ScriptShellOutcome::Language { language, .. } => {
                                language.as_str().to_owned()
                            }
                            ScriptShellOutcome::Unchecked(reason) => reason.to_string(),
                        })
                        .collect()
                })
                .collect();
        similar_asserts::assert_eq!(
            actual: outcomes,
            expected: [
                vec![],
                vec!["sh".to_owned(), "bash".to_owned()],
                vec![r#""${{ matrix.shell }}": not checked (shell set at run time)"#.to_owned()],
            ]
        );
    }

    #[test]
    fn the_environment_names_list_the_declared_names_then_the_runtime_names() {
        let workflow = include_str!("occurrences_fixtures/environment-names-workflow.yml");
        let environments: Vec<(Vec<String>, bool)> = run_scripts_of(workflow)
            .into_iter()
            .map(|script| (script.environment.names, script.environment.complete))
            .collect();
        let with_runtime = |declared: &[&str]| -> Vec<String> {
            declared
                .iter()
                .chain(RUNTIME_ENVIRONMENT_NAMES)
                .map(|name| (*name).to_owned())
                .collect()
        };
        similar_asserts::assert_eq!(
            actual: environments,
            expected: [
                (with_runtime(&["FIRST", "SECOND"]), true),
                (with_runtime(&["FIRST", "SECOND"]), false),
            ]
        );
        let composite = include_str!("occurrences_fixtures/composite-with-bash-action.yml");
        let mut builder = ProjectBuilder::new();
        let manifest = builder
            .add_document(
                "action.yml",
                composite,
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName,
            )
            .unwrap();
        let project = builder.build();
        let names: Vec<Vec<String>> = run_scripts_in(&project, manifest)
            .into_iter()
            .map(|script| {
                script
                    .environment
                    .names
                    .into_iter()
                    .filter(|name| name == "GITHUB_ACTION_PATH")
                    .collect()
            })
            .collect();
        similar_asserts::assert_eq!(actual: names, expected: [vec!["GITHUB_ACTION_PATH".to_owned()]]);
    }
}
