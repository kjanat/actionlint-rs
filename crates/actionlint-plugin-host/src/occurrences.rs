use actionlint_diagnostic::Location;
use actionlint_github_actions_expressions::string_alternatives::template_string_alternatives;
use actionlint_github_actions_expressions::syntax::scan_template_expressions;
use actionlint_project_model::DocumentId;
use actionlint_project_model::EffectiveShell;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectDocument;
use actionlint_project_model::SettingOrigin;
use actionlint_project_model::UsesLocation;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_project_model::step_shells::ScriptLanguage;
use actionlint_project_model::step_shells::ShFamilyShellInput;
use actionlint_project_model::step_shells::ShellDialect;
use actionlint_project_model::step_shells::ShellInputOtherThanTheScriptFile;
use actionlint_project_model::step_shells::ShellOptionGroup;
use actionlint_project_model::step_shells::ShellOptionSetting;
use actionlint_project_model::step_shells::ShellOptionState;
use actionlint_project_model::step_shells::ShellOutcome;
use actionlint_project_model::step_shells::StepShellCommand;
use actionlint_project_model::step_shells::StepShellOrigin;
use actionlint_project_model::step_shells::UndeterminedShellArguments;
use actionlint_project_model::step_shells::UnknownScriptLanguageReason;
use actionlint_project_model::step_shells::UnsupportedShellInvocation;
use actionlint_project_model::step_shells::run_script_environment_names;
use actionlint_project_model::step_shells::shell_outcomes;
use actionlint_project_model::typed_expressions::CallGraphAndTypedExpressions;
use actionlint_rule_analysis::rule_interface::ScopeOwner;
use actionlint_rule_analysis::rule_interface::Subject;
use actionlint_rule_analysis::subjects::RunScript;
use actionlint_rule_analysis::subjects::StepSettings;
use actionlint_source_text::SourceText;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::AliasUseSite;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::Spanned;
use actionlint_workflow_documents::model::Step;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TextSourceOrigin;
use actionlint_workflow_documents::model::TextWithSourceMap;
use actionlint_workflow_documents::model_queries::RunnerPlatform;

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

pub(crate) enum ScriptShellOutcome {
    Language {
        language: ScriptLanguage,
        occurrence: Box<Occurrence>,
    },
    ScriptLanguageUnknown(UnknownScriptLanguageReason),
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
                let composite = match scope.owner {
                    ScopeOwner::Steps(StepSequenceOwner::CompositeAction { .. }) => true,
                    ScopeOwner::Steps(StepSequenceOwner::Job { .. })
                    | ScopeOwner::DocumentFile
                    | ScopeOwner::Workflow { .. }
                    | ScopeOwner::Job { .. }
                    | ScopeOwner::ActionManifest { .. } => false,
                };
                let source = scope.document.source();
                let script = ScriptWithoutShell::of(
                    view.step,
                    view.run.script.as_ref(),
                    view.script,
                    settings,
                    composite,
                );
                let outcomes =
                    shell_outcomes(settings.shell, &settings.possible_shells, source, shells)
                        .into_iter()
                        .map(|outcome| match outcome {
                            ShellOutcome::Command { language, shell } => {
                                ScriptShellOutcome::Language {
                                    occurrence: Box::new(Occurrence::RunScript(
                                        script.with_shell(&language, plugin_shell_command(shell)),
                                    )),
                                    language,
                                }
                            }
                            ShellOutcome::ScriptLanguageUnknown(reason) => {
                                ScriptShellOutcome::ScriptLanguageUnknown(reason)
                            }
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
                        ScriptShellOutcome::Language { .. }
                        | ScriptShellOutcome::ScriptLanguageUnknown(_) => None,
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
        let environment = run_script_environment_names(&settings.environment, composite);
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
            environment: types::EnvironmentNames {
                names: environment.names,
                complete: environment.complete,
            },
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

fn written_shell_span(shell: EffectiveShell<'_>) -> Option<Span> {
    match shell {
        EffectiveShell::Selected { selection, .. } => Some(selection.span()),
        EffectiveShell::Default(_) | EffectiveShell::Undetermined(_) => None,
    }
}

fn plugin_shell_command(shell: StepShellCommand) -> types::ShellCommand {
    types::ShellCommand {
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
    use actionlint_project_model::DocumentRole;
    use actionlint_project_model::ProjectBuilder;
    use actionlint_project_model::step_shells::ShFamilyShell;
    use actionlint_workflow_documents::model_queries::UndeterminedRunnerPlatform;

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
                ScriptShellOutcome::ScriptLanguageUnknown(reason) => panic!("{reason:?}"),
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

    #[test]
    fn a_run_script_carries_its_platform_and_a_note_stands_at_the_shell_or_else_at_the_step() {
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
            Checked(String, types::ShellOrigin, types::RunnerPlatform),
            Unchecked(UnknownScriptLanguageReason),
        }
        let outcomes: Vec<(&str, &str, Vec<Outcome>)> = occurrences
            .run_scripts_in(document)
            .map(|found| {
                let outcomes = found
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
                            similar_asserts::assert_eq!(
                                actual: script.language.as_str(),
                                expected: language.as_str()
                            );
                            Outcome::Checked(
                                script.language.clone(),
                                script.shell.origin,
                                script.platform,
                            )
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
                        types::RunnerPlatform::LinuxOrMacos,
                    )],
                ),
                (
                    "run: echo windows",
                    "run: echo windows",
                    vec![Outcome::Checked(
                        "pwsh".to_owned(),
                        types::ShellOrigin::RunnerDefault,
                        types::RunnerPlatform::Windows,
                    )],
                ),
                (
                    "run: echo container",
                    "run: echo container",
                    vec![Outcome::Checked(
                        "sh".to_owned(),
                        types::ShellOrigin::JobContainerDefault,
                        types::RunnerPlatform::LinuxOrMacos,
                    )],
                ),
                (
                    "python",
                    "run: print(1)\n        shell: python",
                    vec![Outcome::Checked(
                        "python".to_owned(),
                        types::ShellOrigin::Step,
                        types::RunnerPlatform::Undetermined,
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
    fn a_run_script_of_a_composite_action_lists_the_path_of_the_action_in_its_environment() {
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
                    let names = script.environment.names;
                    (
                        names.iter().any(|name| name == "GITHUB_ACTION_PATH"),
                        script.environment.complete,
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
        let plugin_shell_from = |origin| types::ShellCommand {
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
            .map(|origin| plugin_shell_command(shell_from(origin))),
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
            plugin_shell_command(StepShellCommand {
                sh_family: Some(ShFamilyShell { dialect, input }),
                ..shell_from(StepShellOrigin::RunnerDefault)
            })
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
