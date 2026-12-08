mod context_typing;
mod expression_occurrences;
mod matrix_domains;
mod outputs_of_unavailable_callees;
mod taint;

use actionlint_project_model::{
    DocumentId, DocumentKind, DocumentRole, Project, ProjectBuilder, StepReference, UsesCaller,
};
use actionlint_semantic_facts::{
    EffectiveShell, EffectiveWorkingDirectory, InheritedEnvironment, RunnerHosting,
    RunnerKnowledge, RunnerPlatform, SemanticFacts, SettingOrigin, StaticCondition, StepPosition,
    StepSite, WorkspaceCheckout, runner_knowledge_of_job, static_condition,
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
        facts.workspace_before(&sites[0]),
        WorkspaceCheckout::NothingCheckedOut
    );
    assert_eq!(
        facts.workspace_before(&sites[1]),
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
        .map(|site| facts.workspace_before(site))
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

fn composite_project(role: impl FnOnce(DocumentId, &ProjectBuilder) -> DocumentRole) -> Project {
    let mut builder = ProjectBuilder::new();
    let workflow = builder
        .add_document(
            "workflow.yml",
            "on: push\nenv:\n  TOP: x\njobs:\n  test:\n    runs-on: macos-15\n    env:\n      JOB: y\n    steps:\n      - uses: actions/checkout@v6\n      - run: echo\n      - uses: ./local\n        env:\n          CALLER: z\n",
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let role = role(workflow, &builder);
    builder
        .add_document(
            "local/action.yml",
            "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - run: echo\n      shell: bash\n      env:\n        STEP: w\n",
            DocumentKind::ActionManifest,
            role,
        )
        .unwrap();
    builder.build()
}

fn caller_step(builder: &ProjectBuilder, document: DocumentId, uses: &str) -> StepReference {
    builder
        .uses_sites()
        .into_iter()
        .find_map(|site| match site.caller {
            UsesCaller::Step(step)
                if site.location.document == document && site.specification.text.value == uses =>
            {
                Some(step)
            }
            UsesCaller::Step(_) | UsesCaller::Job { .. } => None,
        })
        .unwrap()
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
    let project = composite_project(|workflow, builder| DocumentRole::ActionReferencedByUses {
        caller: caller_step(builder, workflow, "./local"),
    });
    let facts = SemanticFacts::new(&project);
    let composite = sites(&facts).pop().unwrap();
    assert_eq!(
        facts.runner_of_steps(composite.document, composite.owner),
        RunnerKnowledge {
            platform: RunnerPlatform::MacOsOrLinux,
            hosting: RunnerHosting::GitHubHosted,
        }
    );
    let environment = facts.inherited_environment(&composite);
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
        facts.workspace_before(&composite),
        WorkspaceCheckout::Undetermined
    );
}

#[test]
fn composite_steps_without_a_known_caller_inherit_nothing_known() {
    for role in [
        DocumentRole::ActionManifestByFileName,
        DocumentRole::DeclaredByCaller(DocumentKind::ActionManifest),
    ] {
        let project = composite_project(|_, _| role);
        let facts = SemanticFacts::new(&project);
        let composite = sites(&facts).pop().unwrap();
        assert!(facts.composite_caller(composite.document).is_none());
        assert_eq!(
            facts.runner_of_steps(composite.document, composite.owner),
            RunnerKnowledge::UNDETERMINED
        );
        let environment = facts.inherited_environment(&composite);
        assert!(matches!(
            environment,
            InheritedEnvironment::IncludesUnknownCallerEnvironment { .. }
        ));
        assert_eq!(environment_names(&environment), ["STEP"]);
        assert!(environment.may_alter_shell_startup());
        assert!(environment.may_alter_git_checkout());
        assert_eq!(
            facts.workspace_before(&composite),
            WorkspaceCheckout::Undetermined
        );
    }
}

#[test]
fn a_caller_that_is_not_a_uses_step_leaves_the_workspace_undetermined() {
    let probe = composite_project(|_, _| DocumentRole::ActionManifestByFileName);
    let probe_facts = SemanticFacts::new(&probe);
    let run_step = sites(&probe_facts)[1].reference();
    assert!(matches!(
        probe_facts.step_site(run_step).unwrap().step.execution,
        StepExecution::RunScript(_)
    ));
    let project =
        composite_project(|_, _| DocumentRole::ActionReferencedByUses { caller: run_step });
    let facts = SemanticFacts::new(&project);
    let composite = sites(&facts).pop().unwrap();
    assert_eq!(
        facts
            .composite_caller(composite.document)
            .unwrap()
            .reference(),
        run_step
    );
    assert_eq!(
        facts.workspace_before(&composite),
        WorkspaceCheckout::Undetermined
    );
}

#[test]
fn composite_callers_that_call_themselves_stop_at_the_depth_limit() {
    let mut builder = ProjectBuilder::new();
    let manifest_text = "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - uses: ./self\n    - run: echo\n      shell: bash\n";
    let probe = builder
        .add_document(
            "probe.yml",
            manifest_text,
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    let probe_step = caller_step(&builder, probe, "./self");
    let mut cyclic = ProjectBuilder::new();
    let manifest = cyclic
        .add_document(
            "probe.yml",
            manifest_text,
            DocumentKind::ActionManifest,
            DocumentRole::ActionReferencedByUses { caller: probe_step },
        )
        .unwrap();
    assert_eq!(manifest, probe);
    let project = cyclic.build();
    let facts = SemanticFacts::new(&project);
    let run_step = sites(&facts).pop().unwrap();
    assert_eq!(
        facts
            .composite_caller(run_step.document)
            .unwrap()
            .reference(),
        probe_step
    );
    assert_eq!(
        facts.runner_of_steps(run_step.document, run_step.owner),
        RunnerKnowledge::UNDETERMINED
    );
    assert!(matches!(
        facts.inherited_environment(&run_step),
        InheritedEnvironment::IncludesUnknownCallerEnvironment { .. }
    ));
    assert_eq!(
        facts.workspace_before(&run_step),
        WorkspaceCheckout::Undetermined
    );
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
