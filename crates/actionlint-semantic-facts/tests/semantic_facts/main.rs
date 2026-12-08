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
    StaticCondition, StepPosition, StepSequenceInvocation, StepSite, WorkspaceCheckout,
    runner_knowledge_of_job, static_condition,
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
    let project = workflow_project(
        "on: push\ndefaults:\n  run:\n    shell: sh\n    working-directory: top\njobs:\n  first:\n    runs-on: windows-latest\n    defaults:\n      run:\n        shell: pwsh\n        working-directory: middle\n    steps:\n      - run: a\n        shell: bash\n        working-directory: step\n      - run: b\n  second:\n    runs-on: ubuntu-latest\n    steps:\n      - run: c\n  third:\n    runs-on: ubuntu-latest\n    defaults:\n      run: ${{ fromJSON('{}') }}\n    steps:\n      - run: d\n",
    );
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
            | EffectiveShell::Undetermined => (None, None),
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
        EffectiveShell::Undetermined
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
    let project = workflow_project(
        "on: push\njobs:\n  image:\n    runs-on: ubuntu-latest\n    container: node:22\n    steps:\n      - run: a\n  configured:\n    runs-on: ubuntu-latest\n    container:\n      image: node:22\n    steps:\n      - run: b\n  empty:\n    runs-on: ubuntu-latest\n    container: ''\n    steps:\n      - run: c\n  computed:\n    runs-on: ubuntu-latest\n    container: ${{ inputs.image }}\n    steps:\n      - run: d\n  computed-image:\n    runs-on: ubuntu-latest\n    container:\n      image: ${{ inputs.image }}\n    steps:\n      - run: e\n  without-image:\n    runs-on: ubuntu-latest\n    container:\n      options: --cpus 1\n    steps:\n      - run: f\n  empty-image:\n    runs-on: ubuntu-latest\n    container:\n      image: ''\n    steps:\n      - run: g\n",
    );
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
            EffectiveShell::Undetermined,
            EffectiveShell::Undetermined,
            EffectiveShell::Undetermined,
            host,
        ]
    );
    let manifest = {
        let mut builder = ProjectBuilder::new();
        builder
            .add_document(
                "action.yml",
                "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - run: echo\n",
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
        EffectiveShell::Undetermined
    );
}

#[test]
fn runner_defaults_and_workspace_directories_apply_without_settings() {
    let project = workflow_project(
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: a\n      - uses: actions/checkout@v6\n",
    );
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
    let project = workflow_project(
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v6\n      - parallel:\n          - run: a\n          - parallel:\n              - run: b\n      - run: c\n        uses: actions/checkout@v6\n      - run: d\n",
    );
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

const COMPOSITE_MANIFEST: &str = "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - run: echo\n      shell: bash\n      env:\n        STEP: w\n";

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
    let project = composite_project(Some(
        "on: push\nenv:\n  TOP: x\njobs:\n  test:\n    runs-on: macos-15\n    env:\n      JOB: y\n    steps:\n      - uses: actions/checkout@v6\n      - run: echo\n      - uses: ./local\n        env:\n          CALLER: z\n",
    ));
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
                _ => panic!("{:?}", composite.step.execution),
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
    let project = composite_project(Some(
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v6\n      - uses: ./local\n",
    ));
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
        "      - uses: ./local\n        if: false\n",
        "      - uses: ./local\n        background: true\n",
    ] {
        let project = composite_project(Some(&format!(
            "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v6\n{caller}"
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
    let project = composite_project(Some(
        "on: push\njobs:\n  linux:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./local\n  windows:\n    runs-on: windows-latest\n    steps:\n      - uses: ./local\n  other-linux:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: ./local\n",
    ));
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
            "on: push\njobs:\n  test:\n    runs-on: windows-latest\n    steps:\n      - uses: ./first\n",
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let first = builder
        .add_document(
            "first/action.yml",
            "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses: ./second\n",
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let second = builder
        .add_document(
            "second/action.yml",
            "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses: ./first\n    - uses: ./second\n",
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
            "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses: ./self\n    - run: echo\n      shell: bash\n",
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
    let project = workflow_project(
        "on: push\njobs:\n  call:\n    uses: ./.github/workflows/reusable.yml\n  expression:\n    runs-on: ${{ inputs.runner }}\n  group-expression:\n    runs-on:\n      group: g\n      labels: ${{ inputs.labels }}\n  hosted-in-group:\n    runs-on:\n      group: g\n      labels: [ubuntu-latest]\n",
    );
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
    let project = workflow_project(
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: a\n      - run: b\n        if: true\n      - run: c\n        if: ${{ (false) }}\n      - run: d\n        if: github.ref\n      - run: e\n        if: ${{ github.ref }} and more\n      - run: f\n        if: ''\n",
    );
    let facts = SemanticFacts::new(&project);
    let conditions: Vec<StaticCondition> = sites(&facts)
        .iter()
        .map(|site| match &site.step.execution {
            StepExecution::RunScript(run) => static_condition(run.condition.as_ref()),
            _ => panic!("{:?}", site.step.execution),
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
