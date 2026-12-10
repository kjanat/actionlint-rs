use actionlint_expression_syntax::scan_template_expressions;
use actionlint_project_model::{
    DocumentId, DocumentKind, EffectiveShell, Project, ProjectDocument, SettingOrigin,
    UndeterminedShell, UsesLocation,
};
use actionlint_rule_api::{
    CallGraphAndTypedExpressions, RunScript, ScopeOwner, StepSettings, Subject,
};
use actionlint_script_analysis::{
    ShellArgumentPlatform, ShellCommandOrigin, ShellDialect, ShellInvocation, ShellOptionGroup,
    ShellOptionState, UndeterminedShellArguments, UnsupportedShellInvocation,
    analyze_shell_invocation, sh_family_dialect, shell_interpreter_name,
    template_string_alternatives,
};
use actionlint_source_text::{SourceText, Span};
use actionlint_workflow_model::{
    AliasUseSite, InheritedEnvironment, Job, JobKind, RunnerPlatform, Spanned, Step, StepExecution,
    StepSequenceOwner, Templated, TemplatedMappingEntry, TextSourceOrigin, TextWithSourceMap,
};

use crate::bindings::actionlint::plugin::types::{self, Document, Occurrence, SubjectKind};

pub(crate) struct SubjectOccurrence<'project> {
    pub document: DocumentId,
    pub occurrence: Occurrence,
    pub alias_uses: &'project [AliasUseSite],
    pub called_through: Vec<UsesLocation>,
}

pub(crate) struct SubjectOccurrences<'project> {
    document_files: Vec<SubjectOccurrence<'project>>,
    jobs: Vec<SubjectOccurrence<'project>>,
    steps: Vec<SubjectOccurrence<'project>>,
    run_scripts: Vec<SubjectOccurrence<'project>>,
}

impl<'project> SubjectOccurrences<'project> {
    pub fn collect(project: &'project Project) -> Self {
        let graph_and_expressions = CallGraphAndTypedExpressions::new(project);
        let document_files = project
            .documents()
            .iter()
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
            .map(|occurrence| {
                let view = occurrence.view();
                let composite = matches!(
                    occurrence.scope().owner,
                    ScopeOwner::Steps(StepSequenceOwner::CompositeAction { .. })
                );
                SubjectOccurrence {
                    document: occurrence.scope().document.id(),
                    occurrence: Occurrence::RunScript(run_script_view(
                        view.step,
                        view.run.script.as_ref(),
                        view.script,
                        occurrence.inherited(),
                        composite,
                    )),
                    alias_uses: occurrence.scope().alias_uses,
                    called_through: occurrence.called_through().to_vec(),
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
        subject: SubjectKind,
        document: DocumentId,
    ) -> impl Iterator<Item = &SubjectOccurrence<'project>> {
        let occurrences = match subject {
            SubjectKind::DocumentFile => &self.document_files,
            SubjectKind::Job => &self.jobs,
            SubjectKind::Step => &self.steps,
            SubjectKind::RunScript => &self.run_scripts,
        };
        occurrences
            .iter()
            .filter(move |occurrence| occurrence.document == document)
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

fn run_script_view(
    step: &Step,
    script_value: Option<&Templated<String>>,
    script: &TextWithSourceMap,
    settings: &StepSettings<'_>,
    composite: bool,
) -> types::RunScript {
    types::RunScript {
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
                    TextSourceOrigin::EscapeSequence => types::SourceSegmentKind::EscapeSequence,
                    TextSourceOrigin::LineBreaks => types::SourceSegmentKind::LineBreaks,
                },
            })
            .collect(),
        templates: script_templates(&script.text),
        shell: effective_shell(settings.shell, settings.runner.platform),
        platform: match settings.runner.platform {
            RunnerPlatform::MacOsOrLinux => types::RunnerPlatform::LinuxOrMacos,
            RunnerPlatform::Windows => types::RunnerPlatform::Windows,
            RunnerPlatform::Undetermined => types::RunnerPlatform::Undetermined,
        },
        environment: environment_names(&settings.environment, composite),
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

const CONTAINER_DEFAULT_COMMAND: &str = "sh";

fn effective_shell(shell: EffectiveShell<'_>, platform: RunnerPlatform) -> types::EffectiveShell {
    let argument_platform = match platform {
        RunnerPlatform::MacOsOrLinux => ShellArgumentPlatform::Unix,
        RunnerPlatform::Windows | RunnerPlatform::Undetermined => {
            ShellArgumentPlatform::WindowsOrUndetermined
        }
    };
    let undetermined = types::EffectiveShell::Undetermined;
    let (command_line, origin, command_origin, argument_platform) = match shell {
        EffectiveShell::Selected {
            selection: Templated::Literal(selection),
            origin,
        } => (
            selection.value.as_str(),
            match origin {
                SettingOrigin::Step => types::ShellOrigin::Step,
                SettingOrigin::JobDefaults => types::ShellOrigin::JobDefaults,
                SettingOrigin::WorkflowDefaults => types::ShellOrigin::WorkflowDefaults,
            },
            ShellCommandOrigin::Selected,
            argument_platform,
        ),
        EffectiveShell::Selected {
            selection: Templated::SingleExpression(_) | Templated::Interpolated(_),
            ..
        } => return undetermined(types::UndeterminedShell::WrittenAsExpression),
        // The runner runs a script without a shell through bash on Linux and macOS.
        //
        // - [`ScriptHandler.cs`, line 201][default-shell]
        //
        // [default-shell]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ScriptHandler.cs#L201
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::MacOsOrLinux,
        } => (
            BASH_COMMAND,
            types::ShellOrigin::RunnerDefault,
            ShellCommandOrigin::RunnerDefault,
            argument_platform,
        ),
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Windows,
        } => return undetermined(types::UndeterminedShell::RunnerDefaultOnWindows),
        EffectiveShell::RunnerDefault {
            platform: RunnerPlatform::Undetermined,
        } => return undetermined(types::UndeterminedShell::RunnerDefaultOnUndeterminedPlatform),
        EffectiveShell::JobContainerDefault => (
            CONTAINER_DEFAULT_COMMAND,
            types::ShellOrigin::JobContainerDefault,
            ShellCommandOrigin::RunnerDefault,
            ShellArgumentPlatform::Unix,
        ),
        EffectiveShell::Undetermined(reason) => {
            return undetermined(match reason {
                UndeterminedShell::CompositeStepWithoutShell => {
                    types::UndeterminedShell::CompositeStepWithoutShell
                }
                UndeterminedShell::RunDefaultsWrittenAsExpression => {
                    types::UndeterminedShell::RunDefaultsWrittenAsExpression
                }
                UndeterminedShell::JobContainerUndetermined => {
                    types::UndeterminedShell::JobContainerUndetermined
                }
            });
        }
    };
    let interpreter = shell_interpreter_name(command_line);
    let sh_family = sh_family_dialect(interpreter).map(|dialect| types::ShFamilyShell {
        dialect: match dialect {
            ShellDialect::Bash => types::ShellDialect::Bash,
            ShellDialect::Sh => types::ShellDialect::Sh,
        },
        input: script_input(analyze_shell_invocation(
            command_line,
            command_origin,
            argument_platform,
        )),
    });
    types::EffectiveShell::Command(types::ShellCommand {
        command_line: command_line.to_owned(),
        origin,
        interpreter: interpreter.to_owned(),
        sh_family,
    })
}

fn script_input(invocation: ShellInvocation) -> types::ShellScriptInput {
    match invocation {
        ShellInvocation::ReadsRunBlockAsScriptFile { startup, .. } => {
            types::ShellScriptInput::ScriptFile(
                startup
                    .settings()
                    .iter()
                    .map(|setting| types::ShellOption {
                        group: match setting.group {
                            ShellOptionGroup::Set => types::ShellOptionGroup::Set,
                            ShellOptionGroup::Shopt => types::ShellOptionGroup::Shopt,
                        },
                        name: setting.name.to_owned(),
                        enabled: setting.state == ShellOptionState::Enabled,
                    })
                    .collect(),
            )
        }
        ShellInvocation::StopsBeforeTheScript(_) => types::ShellScriptInput::InvalidArguments,
        ShellInvocation::Unsupported(UnsupportedShellInvocation::RunBlockIsNotReadAsScriptFile)
        | ShellInvocation::Unsupported(UnsupportedShellInvocation::UnrecognizedInterpreter) => {
            types::ShellScriptInput::OtherInput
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
    use actionlint_project_model::{DocumentRole, ProjectBuilder};
    use indoc::indoc;

    use super::*;

    const WORKFLOW: &str = indoc! {r#"
        on: push
        jobs:
          build:
            name: Build ${{ github.ref }}
            runs-on: ubuntu-latest
            steps:
              - id: greet
                name: Greet
                run: echo hi
                shell: bash
              - uses: actions/checkout@v4
              - name: Nothing to do
          call:
            uses: ./.github/workflows/reusable.yml
    "#};

    const MANIFEST: &str = indoc! {r#"
        name: Composite
        description: d
        runs:
          using: composite
          steps:
            - run: echo composite
              shell: bash
    "#};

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
        let collected = SubjectOccurrences::collect(&project);
        let in_document = |subject, document| -> Vec<Occurrence> {
            collected
                .in_document(subject, document)
                .map(|found| found.occurrence.clone())
                .collect()
        };
        similar_asserts::assert_eq!(
            actual: in_document(SubjectKind::DocumentFile, workflow),
            expected: [Occurrence::DocumentFile]
        );
        similar_asserts::assert_eq!(actual: in_document(SubjectKind::Job, manifest), expected: []);
        let jobs = in_document(SubjectKind::Job, workflow);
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
        let steps = in_document(SubjectKind::Step, workflow);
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
        let composite = in_document(SubjectKind::Step, manifest);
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
        SubjectOccurrences::collect(project)
            .in_document(SubjectKind::RunScript, document)
            .map(|found| {
                let Occurrence::RunScript(script) = &found.occurrence else {
                    panic!("{:?}", found.occurrence);
                };
                script.clone()
            })
            .collect()
    }

    fn under(text: &str, start: u32, end: u32) -> &str {
        &text[usize::try_from(start).unwrap()..usize::try_from(end).unwrap()]
    }

    #[test]
    fn a_run_script_arrives_decoded_with_segments_that_point_at_its_source() {
        let workflow = indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: "echo \"$HOME\"\techo ${{ matrix.x }}"
        "#};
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
        let workflow = indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ github.ref == 'main' && '--fast' || '' }}
                  - run: echo plain
        "#};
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

    fn command(
        command_line: &str,
        origin: types::ShellOrigin,
        interpreter: &str,
        sh_family: Option<types::ShFamilyShell>,
    ) -> types::EffectiveShell {
        types::EffectiveShell::Command(types::ShellCommand {
            command_line: command_line.to_owned(),
            origin,
            interpreter: interpreter.to_owned(),
            sh_family,
        })
    }

    #[test]
    fn the_effective_shell_names_its_command_origin_interpreter_and_startup_options() {
        let workflow = indoc! {r#"
            on: push
            defaults:
              run:
                shell: sh
            jobs:
              from-workflow-defaults:
                runs-on: ubuntu-latest
                steps:
                  - run: echo 1
                  - run: print(1)
                    shell: python
                  - run: echo 2
                    shell: bash -eo pipefail -c {0}
              from-job-defaults:
                runs-on: ubuntu-latest
                defaults:
                  run:
                    shell: bash --noprofile -x {0}
                steps:
                  - run: echo 3
              in-a-container:
                runs-on: ubuntu-latest
                container: alpine:3
                defaults:
                  run:
                    shell: ${{ matrix.shell }}
                steps:
                  - run: echo 4
        "#};
        let other = indoc! {r#"
            on: push
            jobs:
              on-linux:
                runs-on: ubuntu-latest
                steps:
                  - run: echo 5
              in-a-container:
                runs-on: ubuntu-latest
                container: alpine:3
                steps:
                  - run: echo 6
              on-windows:
                runs-on: windows-latest
                steps:
                  - run: echo 7
              on-a-label:
                runs-on: my-runner
                steps:
                  - run: echo 8
        "#};
        let shells_and_platforms =
            |text: &str| -> Vec<(types::EffectiveShell, types::RunnerPlatform)> {
                run_scripts_of(text)
                    .into_iter()
                    .map(|script| (script.shell, script.platform))
                    .collect()
            };
        similar_asserts::assert_eq!(
            actual: shells_and_platforms(workflow),
            expected: [
                (
                    command(
                        "sh",
                        types::ShellOrigin::WorkflowDefaults,
                        "sh",
                        Some(sh_family(types::ShellDialect::Sh, &[("errexit", true)]))
                    ),
                    types::RunnerPlatform::LinuxOrMacos
                ),
                (
                    command("python", types::ShellOrigin::Step, "python", None),
                    types::RunnerPlatform::LinuxOrMacos
                ),
                (
                    command(
                        "bash -eo pipefail -c {0}",
                        types::ShellOrigin::Step,
                        "bash",
                        Some(types::ShFamilyShell {
                            dialect: types::ShellDialect::Bash,
                            input: types::ShellScriptInput::OtherInput,
                        })
                    ),
                    types::RunnerPlatform::LinuxOrMacos
                ),
                (
                    command(
                        "bash --noprofile -x {0}",
                        types::ShellOrigin::JobDefaults,
                        "bash",
                        Some(sh_family(types::ShellDialect::Bash, &[("xtrace", true)]))
                    ),
                    types::RunnerPlatform::LinuxOrMacos
                ),
                (
                    types::EffectiveShell::Undetermined(
                        types::UndeterminedShell::WrittenAsExpression
                    ),
                    types::RunnerPlatform::LinuxOrMacos
                ),
            ]
        );
        similar_asserts::assert_eq!(
            actual: shells_and_platforms(other),
            expected: [
                (
                    command(
                        "bash",
                        types::ShellOrigin::RunnerDefault,
                        "bash",
                        Some(sh_family(types::ShellDialect::Bash, &[("errexit", true)]))
                    ),
                    types::RunnerPlatform::LinuxOrMacos
                ),
                (
                    command(
                        "sh",
                        types::ShellOrigin::JobContainerDefault,
                        "sh",
                        Some(sh_family(types::ShellDialect::Sh, &[("errexit", true)]))
                    ),
                    types::RunnerPlatform::LinuxOrMacos
                ),
                (
                    types::EffectiveShell::Undetermined(
                        types::UndeterminedShell::RunnerDefaultOnWindows
                    ),
                    types::RunnerPlatform::Windows
                ),
                (
                    types::EffectiveShell::Undetermined(
                        types::UndeterminedShell::RunnerDefaultOnUndeterminedPlatform
                    ),
                    types::RunnerPlatform::Undetermined
                ),
            ]
        );
    }

    #[test]
    fn the_environment_names_list_the_declared_names_then_the_runtime_names() {
        let workflow = indoc! {r#"
            on: push
            env:
              FIRST: 1
            jobs:
              build:
                runs-on: ubuntu-latest
                env:
                  SECOND: 2
                steps:
                  - run: echo literal
                    env:
                      FIRST: again
                  - run: echo computed
                    env:
                      ${{ matrix.name }}: 3
        "#};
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
        let composite = indoc! {r#"
            name: Composite
            description: d
            runs:
              using: composite
              steps:
                - run: echo composite
                  shell: bash
        "#};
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
