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
use actionlint_workflow_model::{JobKind, StepExecution, Templated};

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
    assert_eq!(
        shells,
        [
            (Some("bash"), Some(SettingOrigin::Step)),
            (Some("pwsh"), Some(SettingOrigin::JobDefaults)),
            (Some("sh"), Some(SettingOrigin::WorkflowDefaults)),
            (None, None),
        ]
    );
    assert_eq!(
        facts.effective_shell(&sites[3]),
        EffectiveShell::Undetermined(UndeterminedShell::RunDefaultsWrittenAsExpression)
    );
    let directories: Vec<Option<&str>> = sites
        .iter()
        .map(|site| match facts.effective_working_directory(site) {
            EffectiveWorkingDirectory::Selected { directory, .. } => Some(literal_text(directory)),
            EffectiveWorkingDirectory::Workspace | EffectiveWorkingDirectory::Undetermined => None,
        })
        .collect();
    assert_eq!(
        directories,
        [Some("step"), Some("middle"), Some("top"), None]
    );
    assert_eq!(
        facts.effective_working_directory(&sites[3]),
        EffectiveWorkingDirectory::Undetermined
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
    assert_eq!(
        shells,
        [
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
    assert_eq!(
        manifest_facts.effective_shell(&step),
        EffectiveShell::Undetermined(UndeterminedShell::CompositeStepWithoutShell)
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
    for site in &sites {
        assert_eq!(
            facts.effective_shell(site),
            EffectiveShell::RunnerDefault {
                platform: RunnerPlatform::MacOsOrLinux
            }
        );
        assert_eq!(
            facts.effective_working_directory(site),
            EffectiveWorkingDirectory::Workspace
        );
    }
    assert_eq!(
        facts.workspace_before(&sites[0], &only_invocation(&facts, &sites[0])),
        WorkspaceCheckout::NothingCheckedOut
    );
    assert_eq!(
        facts.workspace_before(&sites[1], &only_invocation(&facts, &sites[1])),
        WorkspaceCheckout::Undetermined
    );
    assert!(facts.step_site(sites[0].reference()).is_some());
    assert!(
        facts
            .step_site(StepReference {
                document: sites[0].document.id(),
                step_span: sites[0].document.source().full_span(),
            })
            .is_none()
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
    let positions: Vec<bool> = sites
        .iter()
        .map(|site| matches!(site.position, StepPosition::InsideParallelGroup { .. }))
        .collect();
    assert_eq!(positions, [false, true, true, false, false]);
    let workspaces: Vec<WorkspaceCheckout> = sites
        .iter()
        .map(|site| facts.workspace_before(site, &only_invocation(&facts, site)))
        .collect();
    assert_eq!(
        workspaces,
        [
            WorkspaceCheckout::NothingCheckedOut,
            WorkspaceCheckout::Undetermined,
            WorkspaceCheckout::Undetermined,
            WorkspaceCheckout::Undetermined,
            WorkspaceCheckout::Undetermined,
        ]
    );
    assert!(matches!(
        sites[3].step.execution,
        StepExecution::Ambiguous(_)
    ));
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
    assert_eq!(invocations.len(), 1, "{invocations:?}");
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
    assert_eq!(
        invocation.runner,
        RunnerKnowledge {
            platform: RunnerPlatform::MacOsOrLinux,
            hosting: RunnerHosting::GitHubHosted,
        }
    );
    assert_eq!(invocation.operating_system, RunnerOperatingSystem::MacOs);
    let caller = facts.composite_callers(composite.document);
    assert_eq!(caller.len(), 1);
    let StepExecution::UsesAction(caller_step) = &caller[0].step.execution else {
        panic!("{:?}", caller[0].step.execution)
    };
    assert_eq!(
        invocation.called_through,
        [UsesLocation {
            document: caller[0].document.id(),
            span: caller_step.uses.as_ref().unwrap().text.span,
        }]
    );
    let environment = facts.inherited_environment(&composite, &invocation);
    assert!(matches!(environment, InheritedEnvironment::Known { .. }));
    assert_eq!(
        environment_names(&environment),
        ["TOP", "JOB", "CALLER", "STEP"]
    );
    assert_eq!(
        facts.effective_shell(&composite),
        EffectiveShell::Selected {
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
    assert_eq!(
        facts.workspace_before(&composite, &invocation),
        WorkspaceCheckout::Undetermined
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
    assert_eq!(
        invocation.workspace_at_start,
        WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository
    );
    assert_eq!(
        facts.workspace_before(&composite, &invocation),
        WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository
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
        assert_eq!(
            only_invocation(&facts, &composite).workspace_at_start,
            WorkspaceCheckout::Undetermined,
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
    assert_eq!(
        described,
        [
            (RunnerOperatingSystem::Linux, 2),
            (RunnerOperatingSystem::Windows, 1),
        ]
    );
    assert_eq!(
        facts.step_sequence_invocations(composite.document, composite.owner),
        invocations
    );
}

#[test]
fn composite_steps_without_a_known_caller_inherit_nothing_known() {
    let project = composite_project(None);
    let facts = SemanticFacts::new(&project);
    let composite = sites(&facts).pop().unwrap();
    assert!(facts.composite_callers(composite.document).is_empty());
    let invocation = only_invocation(&facts, &composite);
    assert_eq!(invocation.runner, RunnerKnowledge::UNDETERMINED);
    assert_eq!(
        invocation.operating_system,
        RunnerOperatingSystem::Undetermined
    );
    assert!(invocation.called_through.is_empty());
    let environment = facts.inherited_environment(&composite, &invocation);
    assert!(matches!(
        environment,
        InheritedEnvironment::IncludesUnknownCallerEnvironment { .. }
    ));
    assert_eq!(environment_names(&environment), ["STEP"]);
    assert!(environment.may_alter_shell_startup());
    assert!(environment.may_alter_git_checkout());
    assert_eq!(
        facts.workspace_before(&composite, &invocation),
        WorkspaceCheckout::Undetermined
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
    for site in sites(&facts)
        .into_iter()
        .filter(|site| site.document.id() != project.documents()[0].id())
    {
        let invocations = facts.step_sequence_invocations(site.document, site.owner);
        assert!(!invocations.is_empty());
        assert!(
            invocations
                .iter()
                .all(|invocation| invocation.operating_system == RunnerOperatingSystem::Windows),
            "{invocations:?}"
        );
    }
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
    assert_eq!(facts.composite_callers(run_step.document).len(), 1);
    let invocation = only_invocation(&facts, &run_step);
    assert_eq!(invocation.runner, RunnerKnowledge::UNDETERMINED);
    assert!(invocation.called_through.is_empty());
    assert!(matches!(
        facts.inherited_environment(&run_step, &invocation),
        InheritedEnvironment::IncludesUnknownCallerEnvironment { .. }
    ));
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
    assert!(matches!(
        workflow.jobs.as_ref().unwrap().jobs[0].kind,
        JobKind::ReusableWorkflowCall(_)
    ));
    assert_eq!(
        knowledge,
        [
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
    assert_eq!(
        conditions,
        [
            StaticCondition::Absent,
            StaticCondition::ConstantTrue,
            StaticCondition::ConstantFalse,
            StaticCondition::DependsOnRuntime,
            StaticCondition::DependsOnRuntime,
            StaticCondition::Absent,
        ]
    );
}
