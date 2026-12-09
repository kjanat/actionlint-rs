use indoc::{formatdoc, indoc};
mod context_typing;
mod expression_occurrences;
mod matrix_domains;
mod outputs_of_unavailable_callees;
mod taint;

use actionlint_project_model::{
    Action, ActionDeclaration, ActionIdentity, DocumentId, DocumentKind, DocumentRole, Project,
    ProjectBuilder, StepReference, UsesLocation, UsesResolution, UsesSiteId,
};
use actionlint_semantic_facts::{
    EffectiveShell, EffectiveWorkingDirectory, InheritedEnvironment, RunnerHosting,
    RunnerKnowledge, RunnerOperatingSystem, RunnerPlatform, SemanticFacts, SettingOrigin,
    StaticCondition, StepPosition, StepSequenceInvocation, StepSite, UndeterminedShell,
    WorkspaceCheckout, runner_knowledge_of_job, static_condition,
};
use actionlint_workflow_model::{StepExecution, Templated};

fn workflow_project(text: &str) -> Project {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "workflow.yml",
            text,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    builder.build()
}

fn sites<'project>(facts: &SemanticFacts<'project>) -> Vec<StepSite<'project>> {
    facts.step_sites()
}

fn literal_text(value: &Templated<String>) -> &str {
    value.literal().unwrap().as_str()
}

#[test]
fn shells_and_directories_follow_step_job_workflow_and_runner_precedence() {
    let project = workflow_project(indoc! {r#"
            on: push
            defaults:
              run:
                shell: sh
                working-directory: top
            jobs:
              first:
                runs-on: windows-latest
                defaults:
                  run:
                    shell: pwsh
                    working-directory: middle
                steps:
                  - run: a
                    shell: bash
                    working-directory: step
                  - run: b
              second:
                runs-on: ubuntu-latest
                steps:
                  - run: c
              third:
                runs-on: ubuntu-latest
                defaults:
                  run: ${{ fromJSON('{}') }}
                steps:
                  - run: d
        "#});
    let facts = SemanticFacts::new(&project);
    let sites = sites(&facts);
    let shells: Vec<(Option<&str>, Option<SettingOrigin>)> = sites
        .iter()
        .map(|site| match facts.effective_shell(site) {
            EffectiveShell::Selected { selection, origin } => {
                (Some(literal_text(selection)), Some(origin))
            }
            EffectiveShell::RunnerDefault { .. }
            | EffectiveShell::JobContainerDefault
            | EffectiveShell::Undetermined(_) => (None, None),
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: shells,
        expected: [
            (Some("bash"), Some(SettingOrigin::Step)),
            (Some("pwsh"), Some(SettingOrigin::JobDefaults)),
            (Some("sh"), Some(SettingOrigin::WorkflowDefaults)),
            (None, None),
        ]
    );
    similar_asserts::assert_eq!(
        actual: facts.effective_shell(&sites[3]),
        expected: EffectiveShell::Undetermined(UndeterminedShell::RunDefaultsWrittenAsExpression)
    );
    let directories: Vec<Option<&str>> = sites
        .iter()
        .map(|site| match facts.effective_working_directory(site) {
            EffectiveWorkingDirectory::Selected { directory, .. } => Some(literal_text(directory)),
            EffectiveWorkingDirectory::Workspace | EffectiveWorkingDirectory::Undetermined => None,
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: directories,
        expected: [Some("step"), Some("middle"), Some("top"), None]
    );
    similar_asserts::assert_eq!(
        actual: facts.effective_working_directory(&sites[3]),
        expected: EffectiveWorkingDirectory::Undetermined
    );
}

#[test]
fn job_containers_run_scripts_without_a_shell_through_sh_and_composite_steps_need_one() {
    let project = workflow_project(indoc! {r#"
            on: push
            jobs:
              image:
                runs-on: ubuntu-latest
                container: node:22
                steps:
                  - run: a
              configured:
                runs-on: ubuntu-latest
                container:
                  image: node:22
                steps:
                  - run: b
              empty:
                runs-on: ubuntu-latest
                container: ''
                steps:
                  - run: c
              computed:
                runs-on: ubuntu-latest
                container: ${{ inputs.image }}
                steps:
                  - run: d
              computed-image:
                runs-on: ubuntu-latest
                container:
                  image: ${{ inputs.image }}
                steps:
                  - run: e
              without-image:
                runs-on: ubuntu-latest
                container:
                  options: --cpus 1
                steps:
                  - run: f
              empty-image:
                runs-on: ubuntu-latest
                container:
                  image: ''
                steps:
                  - run: g
        "#});
    let facts = SemanticFacts::new(&project);
    let host = EffectiveShell::RunnerDefault {
        platform: RunnerPlatform::MacOsOrLinux,
    };
    let shells: Vec<EffectiveShell<'_>> = sites(&facts)
        .iter()
        .map(|site| facts.effective_shell(site))
        .collect();
    similar_asserts::assert_eq!(
        actual: shells,
        expected: [
            EffectiveShell::JobContainerDefault,
            EffectiveShell::JobContainerDefault,
            host,
            EffectiveShell::Undetermined(UndeterminedShell::JobContainerUndetermined),
            EffectiveShell::Undetermined(UndeterminedShell::JobContainerUndetermined),
            EffectiveShell::Undetermined(UndeterminedShell::JobContainerUndetermined),
            host,
        ]
    );
    let manifest = {
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                "action.yml",
                indoc! {r#"
                    name: n
                    description: d
                    runs:
                      using: composite
                      steps:
                        - run: echo
                "#},
                DocumentKind::ActionManifest,
                DocumentRole::ActionManifestByFileName,
            )
            .unwrap();
        builder.build()
    };
    let manifest_facts = SemanticFacts::new(&manifest);
    let step = sites(&manifest_facts).pop().unwrap();
    similar_asserts::assert_eq!(
        actual: manifest_facts.effective_shell(&step),
        expected: EffectiveShell::Undetermined(UndeterminedShell::CompositeStepWithoutShell)
    );
}

#[test]
fn runner_defaults_and_workspace_directories_apply_without_settings() {
    let project = workflow_project(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: a
                  - uses: actions/checkout@v6
        "#});
    let facts = SemanticFacts::new(&project);
    let sites = sites(&facts);
    let described: Vec<_> = sites
        .iter()
        .map(|site| {
            (
                site.document.source().slice(site.step.span),
                facts.effective_shell(site),
                facts.effective_working_directory(site),
                facts.workspace_before(site, &only_invocation(&facts, site)),
            )
        })
        .collect();
    let runner_default = EffectiveShell::RunnerDefault {
        platform: RunnerPlatform::MacOsOrLinux,
    };
    similar_asserts::assert_eq!(
        actual: described,
        expected: [
            (
                Some("run: a"),
                runner_default,
                EffectiveWorkingDirectory::Workspace,
                WorkspaceCheckout::NothingCheckedOut,
            ),
            (
                Some("uses: actions/checkout@v6"),
                runner_default,
                EffectiveWorkingDirectory::Workspace,
                WorkspaceCheckout::Undetermined,
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: facts.step_site(sites[0].reference()).map(|site| site.reference()),
        expected: Some(sites[0].reference())
    );
    let reference_to_the_whole_file = StepReference {
        document: sites[0].document.id(),
        step_span: sites[0].document.source().full_span(),
    };
    similar_asserts::assert_eq!(
        actual: facts
            .step_site(reference_to_the_whole_file)
            .map(|site| site.reference()),
        expected: None
    );
}

#[test]
fn steps_in_parallel_groups_and_after_ambiguous_steps_have_no_known_workspace() {
    let project = workflow_project(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v6
                  - parallel:
                      - run: a
                      - parallel:
                          - run: b
                  - run: c
                    uses: actions/checkout@v6
                  - run: d
        "#});
    let facts = SemanticFacts::new(&project);
    let sites = sites(&facts);
    let described: Vec<_> = sites
        .iter()
        .map(|site| {
            (
                site.document.source().slice(site.step.span),
                matches!(site.position, StepPosition::InsideParallelGroup { .. }),
                facts.workspace_before(site, &only_invocation(&facts, site)),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: described,
        expected: [
            (
                Some("uses: actions/checkout@v6"),
                false,
                WorkspaceCheckout::NothingCheckedOut,
            ),
            (Some("run: a"), true, WorkspaceCheckout::Undetermined),
            (Some("run: b"), true, WorkspaceCheckout::Undetermined),
            (
                Some(indoc! {r#"
                    run: c
                            uses: actions/checkout@v6"#}),
                false,
                WorkspaceCheckout::Undetermined,
            ),
            (Some("run: d"), false, WorkspaceCheckout::Undetermined),
        ]
    );
}

const COMPOSITE_MANIFEST: &str = indoc! {r#"
    name: n
    description: d
    runs:
      using: composite
      steps:
        - run: echo
          shell: bash
          env:
            STEP: w
"#};

fn resolve_local_action(builder: &mut ProjectBuilder, uses: &str, manifest: DocumentId) {
    let action = builder
        .add_action(Action {
            identity: ActionIdentity::DirectoryInProject {
                path: uses.trim_start_matches("./").to_owned(),
            },
            declaration: ActionDeclaration::ManifestFile { manifest },
        })
        .unwrap();
    let sites: Vec<UsesSiteId> = builder
        .uses_sites()
        .into_iter()
        .filter(|site| site.specification.text.value == uses)
        .map(|site| site.id)
        .collect();
    for site in sites {
        builder
            .resolve_uses(site, UsesResolution::Action(action))
            .unwrap();
    }
}

fn composite_project(workflow: Option<&str>) -> Project {
    let mut builder = ProjectBuilder::new();
    if let Some(workflow) = workflow {
        builder
            .add_document(
                "workflow.yml",
                workflow,
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
    }
    let manifest = builder
        .add_document(
            "local/action.yml",
            COMPOSITE_MANIFEST,
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    resolve_local_action(&mut builder, "./local", manifest);
    builder.build()
}

fn only_invocation<'project>(
    facts: &SemanticFacts<'project>,
    site: &StepSite<'project>,
) -> StepSequenceInvocation<'project> {
    let mut invocations = facts.step_sequence_invocations(site.document, site.owner);
    similar_asserts::assert_eq!(actual: invocations.len(), expected: 1, "{invocations:?}");
    invocations.remove(0)
}

fn environment_names(environment: &InheritedEnvironment<'_>) -> Vec<String> {
    environment
        .blocks()
        .iter()
        .flat_map(|block| {
            block
                .literal()
                .unwrap()
                .entries
                .iter()
                .map(|entry| match entry {
                    actionlint_workflow_model::TemplatedMappingEntry::Named { name, .. } => {
                        name.value.clone()
                    }
                    actionlint_workflow_model::TemplatedMappingEntry::ComputedName { .. }
                    | actionlint_workflow_model::TemplatedMappingEntry::Inserted { .. } => {
                        String::new()
                    }
                })
        })
        .collect()
}

fn caller_environment_and_names(
    environment: &InheritedEnvironment<'_>,
) -> (&'static str, Vec<String>) {
    let caller = match environment {
        InheritedEnvironment::Known { .. } => "known",
        InheritedEnvironment::IncludesUnknownCallerEnvironment { .. } => {
            "includes an unknown caller environment"
        }
    };
    (caller, environment_names(environment))
}

#[test]
fn composite_steps_inherit_runner_and_environment_from_their_caller() {
    let project = composite_project(Some(indoc! {r#"
            on: push
            env:
              TOP: x
            jobs:
              test:
                runs-on: macos-15
                env:
                  JOB: y
                steps:
                  - uses: actions/checkout@v6
                  - run: echo
                  - uses: ./local
                    env:
                      CALLER: z
        "#}));
    let facts = SemanticFacts::new(&project);
    let composite = sites(&facts).pop().unwrap();
    let invocation = only_invocation(&facts, &composite);
    similar_asserts::assert_eq!(
        actual: invocation.runner,
        expected: RunnerKnowledge {
            platform: RunnerPlatform::MacOsOrLinux,
            hosting: RunnerHosting::GitHubHosted,
        }
    );
    similar_asserts::assert_eq!(actual: invocation.operating_system, expected: RunnerOperatingSystem::MacOs);
    let caller = facts.composite_callers(composite.document);
    similar_asserts::assert_eq!(actual: caller.len(), expected: 1);
    let StepExecution::UsesAction(caller_step) = &caller[0].step.execution else {
        panic!("{:?}", caller[0].step.execution)
    };
    similar_asserts::assert_eq!(
        actual: invocation.called_through,
        expected: [UsesLocation {
            document: caller[0].document.id(),
            span: caller_step.uses.as_ref().unwrap().text.span,
        }]
    );
    let environment = facts.inherited_environment(&composite, &invocation);
    assert!(matches!(environment, InheritedEnvironment::Known { .. }));
    similar_asserts::assert_eq!(
        actual: environment_names(&environment),
        expected: ["TOP", "JOB", "CALLER", "STEP"]
    );
    similar_asserts::assert_eq!(
        actual: facts.effective_shell(&composite),
        expected: EffectiveShell::Selected {
            selection: match &composite.step.execution {
                StepExecution::RunScript(run) => run.shell.as_ref().unwrap(),
                StepExecution::UsesAction(_)
                | StepExecution::WaitForBackgroundSteps(_)
                | StepExecution::WaitForAllBackgroundSteps(_)
                | StepExecution::CancelBackgroundStep(_)
                | StepExecution::Ambiguous(_)
                | StepExecution::Undetermined => panic!("{:?}", composite.step.execution),
            },
            origin: SettingOrigin::Step,
        }
    );
    similar_asserts::assert_eq!(
        actual: facts.workspace_before(&composite, &invocation),
        expected: WorkspaceCheckout::Undetermined
    );
}

#[test]
fn composite_steps_start_in_the_workspace_their_caller_leaves() {
    let project = composite_project(Some(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v6
                  - uses: ./local
        "#}));
    let facts = SemanticFacts::new(&project);
    let composite = sites(&facts).pop().unwrap();
    let invocation = only_invocation(&facts, &composite);
    similar_asserts::assert_eq!(
        actual: invocation.workspace_at_start,
        expected: WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository
    );
    similar_asserts::assert_eq!(
        actual: facts.workspace_before(&composite, &invocation),
        expected: WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository
    );
}

#[test]
fn a_skipped_or_background_caller_leaves_the_workspace_undetermined() {
    for caller in [
        concat!("      - uses: ./local\n", "        if: false\n",),
        concat!("      - uses: ./local\n", "        background: true\n",),
    ] {
        let project = composite_project(Some(&formatdoc!(
            r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v6
                {caller}"#
        )));
        let facts = SemanticFacts::new(&project);
        let composite = sites(&facts).pop().unwrap();
        similar_asserts::assert_eq!(
            actual: only_invocation(&facts, &composite).workspace_at_start,
            expected: WorkspaceCheckout::Undetermined,
            "{caller}"
        );
    }
}

#[test]
fn callers_with_different_runners_give_one_invocation_each_and_equal_callers_merge() {
    let project = composite_project(Some(indoc! {r#"
            on: push
            jobs:
              linux:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./local
              windows:
                runs-on: windows-latest
                steps:
                  - uses: ./local
              other-linux:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./local
        "#}));
    let facts = SemanticFacts::new(&project);
    let composite = sites(&facts).pop().unwrap();
    let invocations = facts.step_sequence_invocations(composite.document, composite.owner);
    let described: Vec<(RunnerOperatingSystem, usize)> = invocations
        .iter()
        .map(|invocation| (invocation.operating_system, invocation.called_through.len()))
        .collect();
    similar_asserts::assert_eq!(
        actual: described,
        expected: [
            (RunnerOperatingSystem::Linux, 2),
            (RunnerOperatingSystem::Windows, 1),
        ]
    );
    similar_asserts::assert_eq!(
        actual: facts.step_sequence_invocations(composite.document, composite.owner),
        expected: invocations
    );
}

#[test]
fn composite_steps_without_a_known_caller_inherit_nothing_known() {
    let project = composite_project(None);
    let facts = SemanticFacts::new(&project);
    let composite = sites(&facts).pop().unwrap();
    similar_asserts::assert_eq!(
        actual: facts.composite_callers(composite.document),
        expected: []
    );
    let invocation = only_invocation(&facts, &composite);
    similar_asserts::assert_eq!(
        actual: invocation.runner,
        expected: RunnerKnowledge::UNDETERMINED
    );
    similar_asserts::assert_eq!(
        actual: invocation.operating_system,
        expected: RunnerOperatingSystem::Undetermined
    );
    similar_asserts::assert_eq!(actual: invocation.called_through.clone(), expected: []);
    let environment = facts.inherited_environment(&composite, &invocation);
    similar_asserts::assert_eq!(
        actual: caller_environment_and_names(&environment),
        expected: ("includes an unknown caller environment", vec!["STEP".to_owned()])
    );
    assert!(environment.may_alter_shell_startup());
    assert!(environment.may_alter_git_checkout());
    similar_asserts::assert_eq!(
        actual: facts.workspace_before(&composite, &invocation),
        expected: WorkspaceCheckout::Undetermined
    );
}

#[test]
fn composite_actions_that_call_each_other_take_facts_only_from_outside_the_cycle() {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "workflow.yml",
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: windows-latest
                    steps:
                      - uses: ./first
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let first = builder
        .add_document(
            "first/action.yml",
            indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - uses: ./second
            "#},
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let second = builder
        .add_document(
            "second/action.yml",
            indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - uses: ./first
                    - uses: ./second
            "#},
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    resolve_local_action(&mut builder, "./first", first);
    resolve_local_action(&mut builder, "./second", second);
    let project = builder.build();
    let facts = SemanticFacts::new(&project);
    let operating_systems: Vec<_> = sites(&facts)
        .into_iter()
        .filter(|site| site.document.kind() == DocumentKind::ActionManifest)
        .map(|site| {
            (
                site.document.source().name(),
                site.document.source().slice(site.step.span),
                facts
                    .step_sequence_invocations(site.document, site.owner)
                    .iter()
                    .map(|invocation| invocation.operating_system)
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: operating_systems,
        expected: [
            (
                "first/action.yml",
                Some("uses: ./second"),
                vec![RunnerOperatingSystem::Windows],
            ),
            (
                "second/action.yml",
                Some("uses: ./first"),
                vec![RunnerOperatingSystem::Windows],
            ),
            (
                "second/action.yml",
                Some("uses: ./second"),
                vec![RunnerOperatingSystem::Windows],
            ),
        ]
    );
}

#[test]
fn a_composite_action_that_only_calls_itself_has_an_unknown_caller() {
    let mut builder = ProjectBuilder::new();
    let manifest = builder
        .add_document(
            "self/action.yml",
            indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - uses: ./self
                    - run: echo
                      shell: bash
            "#},
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    resolve_local_action(&mut builder, "./self", manifest);
    let project = builder.build();
    let facts = SemanticFacts::new(&project);
    let run_step = sites(&facts).pop().unwrap();
    let callers: Vec<_> = facts
        .composite_callers(run_step.document)
        .iter()
        .map(|caller| caller.document.source().slice(caller.step.span))
        .collect();
    similar_asserts::assert_eq!(actual: callers, expected: [Some("uses: ./self")]);
    let invocation = only_invocation(&facts, &run_step);
    similar_asserts::assert_eq!(
        actual: invocation.runner,
        expected: RunnerKnowledge::UNDETERMINED
    );
    similar_asserts::assert_eq!(actual: invocation.called_through.clone(), expected: []);
    similar_asserts::assert_eq!(
        actual: caller_environment_and_names(&facts.inherited_environment(&run_step, &invocation)),
        expected: ("includes an unknown caller environment", vec![])
    );
}

#[test]
fn runner_knowledge_of_jobs_without_runner_labels() {
    let project = workflow_project(indoc! {r#"
            on: push
            jobs:
              call:
                uses: ./.github/workflows/reusable.yml
              expression:
                runs-on: ${{ inputs.runner }}
              group-expression:
                runs-on:
                  group: g
                  labels: ${{ inputs.labels }}
              hosted-in-group:
                runs-on:
                  group: g
                  labels: [ubuntu-latest]
        "#});
    let workflow = project.documents()[0].workflow().unwrap();
    let knowledge: Vec<RunnerKnowledge> = workflow
        .jobs
        .as_ref()
        .unwrap()
        .jobs
        .iter()
        .map(runner_knowledge_of_job)
        .collect();
    similar_asserts::assert_eq!(
        actual: knowledge,
        expected: [
            RunnerKnowledge::UNDETERMINED,
            RunnerKnowledge::UNDETERMINED,
            RunnerKnowledge::UNDETERMINED,
            RunnerKnowledge {
                platform: RunnerPlatform::MacOsOrLinux,
                hosting: RunnerHosting::SelfHostedOrUndetermined,
            },
        ]
    );
}

#[test]
fn static_conditions_recognise_boolean_constants() {
    let project = workflow_project(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: a
                  - run: b
                    if: true
                  - run: c
                    if: ${{ (false) }}
                  - run: d
                    if: github.ref
                  - run: e
                    if: ${{ github.ref }} and more
                  - run: f
                    if: ''
        "#});
    let facts = SemanticFacts::new(&project);
    let conditions: Vec<StaticCondition> = sites(&facts)
        .iter()
        .map(|site| match &site.step.execution {
            StepExecution::RunScript(run) => static_condition(run.condition.as_ref()),
            StepExecution::UsesAction(_)
            | StepExecution::WaitForBackgroundSteps(_)
            | StepExecution::WaitForAllBackgroundSteps(_)
            | StepExecution::CancelBackgroundStep(_)
            | StepExecution::Ambiguous(_)
            | StepExecution::Undetermined => panic!("{:?}", site.step.execution),
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: conditions,
        expected: [
            StaticCondition::Absent,
            StaticCondition::ConstantTrue,
            StaticCondition::ConstantFalse,
            StaticCondition::DependsOnRuntime,
            StaticCondition::DependsOnRuntime,
            StaticCondition::Absent,
        ]
    );
}

fn indented_lines(text: &str, spaces: usize) -> String {
    text.lines()
        .map(|line| format!("{:spaces$}{line}\n", ""))
        .collect()
}

fn single_job_project(runs_on: &str, job_settings: &str, steps: &str) -> Project {
    workflow_project(&formatdoc!(
        r#"
            on: push
            jobs:
              test:
                runs-on: {runs_on}
            {}    steps:
            {}"#,
        indented_lines(job_settings, 4),
        indented_lines(steps, 6),
    ))
}

#[test]
fn a_checkout_leaves_the_project_repository_unmodified_only_when_it_surely_completes_with_default_inputs()
 {
    let unmodified = WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository;
    let undetermined = WorkspaceCheckout::Undetermined;
    let cases: [(&str, &str, &str, WorkspaceCheckout); 20] = [
        (
            "self-hosted runner",
            "[self-hosted, linux]",
            "- uses: actions/checkout@v6",
            undetermined,
        ),
        (
            "other repository",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                  with:
                    repository: other/repository"#},
            undetermined,
        ),
        (
            "other path",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                  with:
                    path: elsewhere"#},
            undetermined,
        ),
        (
            "empty path and clean in another case",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                  with:
                    path: ''
                    clean: 'True'
                    fetch-depth: 0"#},
            unmodified,
        ),
        (
            "clean false",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                  with:
                    clean: false"#},
            undetermined,
        ),
        (
            "inputs written as an expression",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                  with: ${{ fromJSON('{}') }}"#},
            undetermined,
        ),
        (
            "runtime condition",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                  if: github.ref == 'main'"#},
            undetermined,
        ),
        (
            "constant true condition",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                  if: true"#},
            unmodified,
        ),
        (
            "continue-on-error true",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                  continue-on-error: true"#},
            undetermined,
        ),
        (
            "continue-on-error false",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                  continue-on-error: false"#},
            unmodified,
        ),
        (
            "GIT_DIR on the checkout step",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                  env:
                    GIT_DIR: /tmp"#},
            undetermined,
        ),
        (
            "computed environment name on the checkout step",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                  env:
                    ${{ 'GIT_DIR' }}: /tmp"#},
            undetermined,
        ),
        (
            "checkout in the background",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                  background: true"#},
            undetermined,
        ),
        (
            "another action after the checkout",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                - uses: actions/setup-node@v4"#},
            undetermined,
        ),
        (
            "another action before the checkout",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/setup-node@v4
                - uses: actions/checkout@v6"#},
            undetermined,
        ),
        (
            "skipped action after the checkout",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                - uses: actions/setup-node@v4
                  if: false"#},
            unmodified,
        ),
        (
            "wait-all after the checkout",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                - wait-all: true"#},
            unmodified,
        ),
        (
            "run step after the checkout",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                - run: echo hi"#},
            undetermined,
        ),
        (
            "checkout action of another owner",
            "ubuntu-latest",
            "- uses: other/checkout@v6",
            undetermined,
        ),
        (
            "checkout action subpath",
            "ubuntu-latest",
            "- uses: actions/checkout/sub@v6",
            undetermined,
        ),
    ];
    let workspace_before_last_step = |runs_on: &str, steps: &str| {
        let project = single_job_project(runs_on, "", &format!("{steps}\n- run: ./bad.sh"));
        let facts = SemanticFacts::new(&project);
        let last = sites(&facts).pop().unwrap();
        facts.workspace_before(&last, &only_invocation(&facts, &last))
    };
    let actual: Vec<(&str, WorkspaceCheckout)> = cases
        .iter()
        .map(|(case, runs_on, steps, _)| (*case, workspace_before_last_step(runs_on, steps)))
        .collect();
    let expected: Vec<(&str, WorkspaceCheckout)> = cases
        .iter()
        .map(|(case, _, _, workspace)| (*case, *workspace))
        .collect();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

#[test]
fn a_job_starts_with_nothing_checked_out_only_on_a_hosted_runner_without_containers_or_callers() {
    let cases: [(&str, &str, &str, &str, WorkspaceCheckout); 5] = [
        (
            "hosted runner",
            "push",
            "ubuntu-latest",
            "",
            WorkspaceCheckout::NothingCheckedOut,
        ),
        (
            "job container",
            "push",
            "ubuntu-latest",
            "container: node:20",
            WorkspaceCheckout::Undetermined,
        ),
        (
            "service containers",
            "push",
            "ubuntu-latest",
            indoc! {r#"
                services:
                  redis:
                    image: redis"#},
            WorkspaceCheckout::Undetermined,
        ),
        (
            "workflow_call trigger",
            "workflow_call",
            "ubuntu-latest",
            "",
            WorkspaceCheckout::Undetermined,
        ),
        (
            "self-hosted runner",
            "push",
            "[self-hosted, linux]",
            "",
            WorkspaceCheckout::Undetermined,
        ),
    ];
    let workspace_at_start = |trigger: &str, runs_on: &str, job_settings: &str| {
        let project = workflow_project(&formatdoc!(
            r#"
                on: {trigger}
                jobs:
                  test:
                    runs-on: {runs_on}
                {}    steps:
                      - run: ./bad.sh
            "#,
            indented_lines(job_settings, 4),
        ));
        let facts = SemanticFacts::new(&project);
        let step = sites(&facts).pop().unwrap();
        only_invocation(&facts, &step).workspace_at_start
    };
    let actual: Vec<(&str, WorkspaceCheckout)> = cases
        .iter()
        .map(|(case, trigger, runs_on, job_settings, _)| {
            (*case, workspace_at_start(trigger, runs_on, job_settings))
        })
        .collect();
    let expected: Vec<(&str, WorkspaceCheckout)> = cases
        .iter()
        .map(|(case, _, _, _, workspace)| (*case, *workspace))
        .collect();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

#[test]
fn a_workflow_environment_that_redirects_git_leaves_the_checkout_undetermined() {
    let workspace_before_last_step = |workflow_settings: &str| {
        let project = workflow_project(&formatdoc!(
            r#"
                on: push
                {workflow_settings}jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v6
                      - run: ./bad.sh
            "#
        ));
        let facts = SemanticFacts::new(&project);
        let last = sites(&facts).pop().unwrap();
        facts.workspace_before(&last, &only_invocation(&facts, &last))
    };
    similar_asserts::assert_eq!(
        actual: [
            ("without workflow env", workspace_before_last_step("")),
            (
                "workflow env GIT_DIR",
                workspace_before_last_step(&indented_lines("env:\n  GIT_DIR: /tmp", 0)),
            ),
        ],
        expected: [
            (
                "without workflow env",
                WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository,
            ),
            ("workflow env GIT_DIR", WorkspaceCheckout::Undetermined),
        ]
    );
}

#[test]
fn shell_startup_may_change_through_startup_and_loader_variables_of_the_step_and_job() {
    let cases: [(&str, &str, &str, bool); 9] = [
        (
            "BASH_FUNC_x%% on the step",
            "",
            indoc! {r#"
                env:
                  BASH_FUNC_x%%: () { :; }"#},
            true,
        ),
        (
            "empty LD_LIBRARY_PATH on the step",
            "",
            indoc! {r#"
                env:
                  LD_LIBRARY_PATH: ''"#},
            true,
        ),
        (
            "empty BASH_ENV on the step",
            "",
            indoc! {r#"
                env:
                  BASH_ENV: ''"#},
            false,
        ),
        (
            "BASH_ENV from an expression on the step",
            "",
            indoc! {r#"
                env:
                  BASH_ENV: ${{ vars.ENV }}"#},
            true,
        ),
        (
            "step env written as an expression",
            "",
            "env: ${{ fromJSON('{}') }}",
            true,
        ),
        (
            "BASH_ENV on the step",
            "",
            indoc! {r#"
                env:
                  BASH_ENV: setup.sh"#},
            true,
        ),
        ("PATH on the step", "", "env: {PATH: /usr/bin}", false),
        (
            "PATH and BASH_ENV on the step",
            "",
            "env: {PATH: /usr/bin, BASH_ENV: setup.sh}",
            true,
        ),
        (
            "BASH_ENV on the job",
            indoc! {r#"
                env:
                  BASH_ENV: x"#},
            "",
            true,
        ),
    ];
    let may_alter_shell_startup = |job_settings: &str, step_settings: &str| {
        let project = single_job_project(
            "ubuntu-latest",
            job_settings,
            &format!("- run: ./bad.sh\n{}", indented_lines(step_settings, 2)),
        );
        let facts = SemanticFacts::new(&project);
        let step = sites(&facts).pop().unwrap();
        facts
            .inherited_environment(&step, &only_invocation(&facts, &step))
            .may_alter_shell_startup()
    };
    let actual: Vec<(&str, bool)> = cases
        .iter()
        .map(|(case, job_settings, step_settings, _)| {
            (*case, may_alter_shell_startup(job_settings, step_settings))
        })
        .collect();
    let expected: Vec<(&str, bool)> = cases
        .iter()
        .map(|(case, _, _, may_alter)| (*case, *may_alter))
        .collect();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

#[test]
fn runner_labels_decide_the_platform_and_conflicting_labels_leave_it_undetermined() {
    let cases: [(&str, RunnerPlatform); 11] = [
        ("xcode-27", RunnerPlatform::MacOsOrLinux),
        ("Xcode-27", RunnerPlatform::MacOsOrLinux),
        ("[self-hosted, linux]", RunnerPlatform::MacOsOrLinux),
        ("[self-hosted, macos, x64]", RunnerPlatform::MacOsOrLinux),
        ("windows-latest", RunnerPlatform::Windows),
        ("buildkite-windows", RunnerPlatform::Windows),
        ("[ubuntu-latest, windows]", RunnerPlatform::Undetermined),
        ("[linux, ubuntu-latest]", RunnerPlatform::MacOsOrLinux),
        ("${{ matrix.os }}", RunnerPlatform::Undetermined),
        (
            "{group: linux-runners, labels: [linux]}",
            RunnerPlatform::MacOsOrLinux,
        ),
        ("{group: runners}", RunnerPlatform::Undetermined),
    ];
    let platform = |runs_on: &str| {
        let project = single_job_project(runs_on, "", "- run: echo");
        let workflow = project.documents()[0].workflow().unwrap();
        runner_knowledge_of_job(&workflow.jobs.as_ref().unwrap().jobs[0]).platform
    };
    let actual: Vec<(&str, RunnerPlatform)> = cases
        .iter()
        .map(|(runs_on, _)| (*runs_on, platform(runs_on)))
        .collect();
    similar_asserts::assert_eq!(actual: actual, expected: cases.to_vec());
}
