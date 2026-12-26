use indoc::formatdoc;
use indoc::indoc;

use actionlint_project_model::Action;
use actionlint_project_model::ActionDeclaration;
use actionlint_project_model::ActionIdentity;
use actionlint_project_model::DefaultShell;
use actionlint_project_model::DocumentId;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::EffectiveShell;
use actionlint_project_model::EffectiveWorkingDirectory;
use actionlint_project_model::InheritedEnvironment;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ProjectCallGraph;
use actionlint_project_model::SettingOrigin;
use actionlint_project_model::StepPosition;
use actionlint_project_model::StepReference;
use actionlint_project_model::StepSequenceInvocation;
use actionlint_project_model::StepSite;
use actionlint_project_model::UndeterminedShell;
use actionlint_project_model::UsesLocation;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::UsesSiteId;
use actionlint_project_model::WorkspaceCheckout;
use actionlint_project_model::step_shells::PossibleStepShell;
use actionlint_project_model::step_shells::StepShellOrigin;
use actionlint_project_model::step_shells::UnknownStepShell;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;
use actionlint_workflow_documents::model_queries::RunnerHosting;
use actionlint_workflow_documents::model_queries::RunnerKnowledge;
use actionlint_workflow_documents::model_queries::RunnerOperatingSystem;
use actionlint_workflow_documents::model_queries::RunnerPlatform;
use actionlint_workflow_documents::model_queries::UndeterminedRunnerPlatform;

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

fn sites<'project>(call_graph: &ProjectCallGraph<'project>) -> Vec<StepSite<'project>> {
    call_graph.step_sites()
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
    let call_graph = ProjectCallGraph::new(&project);
    let sites = sites(&call_graph);
    let shells: Vec<(Option<&str>, Option<SettingOrigin>)> = sites
        .iter()
        .map(|site| match site.effective_shell() {
            EffectiveShell::Selected { selection, origin } => {
                (Some(literal_text(selection)), Some(origin))
            }
            EffectiveShell::Default(_) | EffectiveShell::Undetermined(_) => (None, None),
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
        actual: sites[3].effective_shell(),
        expected: EffectiveShell::Undetermined(UndeterminedShell::RunDefaultsWrittenAsExpression)
    );
    let directories: Vec<Option<&str>> = sites
        .iter()
        .map(|site| match site.effective_working_directory() {
            EffectiveWorkingDirectory::Selected { directory, .. } => Some(literal_text(directory)),
            EffectiveWorkingDirectory::Workspace | EffectiveWorkingDirectory::Undetermined => None,
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: directories,
        expected: [Some("step"), Some("middle"), Some("top"), None]
    );
    similar_asserts::assert_eq!(
        actual: sites[3].effective_working_directory(),
        expected: EffectiveWorkingDirectory::Undetermined
    );
}

/// GitHub ran each of these jobs.
///
/// - a job `defaults.run` without `shell` gave `bash -e {0}`: [run 51732678262][without-shell]
/// - a job `defaults.run` without `working-directory` gave the workspace, and `pwd` printed `/tmp`
///   in the job without `defaults`: [run 51735184956][without-directory]
/// - a job `defaults.run: {}` gave `bash -e {0}`: [run 51735185065][empty-run]
/// - a job `defaults: {}` gave `sh -e {0}`: [run 51735184849][empty-defaults]
///
/// [without-shell]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678262
/// [without-directory]: https://github.com/kjanat/action-ref-lab/actions/runs/51735184956
/// [empty-run]: https://github.com/kjanat/action-ref-lab/actions/runs/51735185065
/// [empty-defaults]: https://github.com/kjanat/action-ref-lab/actions/runs/51735184849
#[test]
fn run_defaults_of_a_job_replace_those_of_the_workflow_as_a_whole() {
    let project = workflow_project(indoc! {r#"
            on: push
            defaults:
              run:
                shell: sh
                working-directory: /tmp
            jobs:
              only-a-directory:
                runs-on: ubuntu-slim
                defaults:
                  run:
                    working-directory: .
                steps:
                  - run: a
              only-a-shell:
                runs-on: ubuntu-slim
                defaults:
                  run:
                    shell: bash
                steps:
                  - run: b
              empty-run:
                runs-on: ubuntu-slim
                defaults:
                  run: {}
                steps:
                  - run: c
              empty-defaults:
                runs-on: ubuntu-slim
                defaults: {}
                steps:
                  - run: d
        "#});
    let call_graph = ProjectCallGraph::new(&project);
    let shells_and_directories: Vec<(Option<&str>, Option<&str>)> = sites(&call_graph)
        .iter()
        .map(|site| {
            let shell = match site.effective_shell() {
                EffectiveShell::Selected { selection, .. } => Some(literal_text(selection)),
                EffectiveShell::Default(DefaultShell::OfTheRunner { .. }) => None,
                other @ (EffectiveShell::Default(_) | EffectiveShell::Undetermined(_)) => {
                    panic!("{other:?}")
                }
            };
            let directory = match site.effective_working_directory() {
                EffectiveWorkingDirectory::Selected { directory, .. } => {
                    Some(literal_text(directory))
                }
                EffectiveWorkingDirectory::Workspace => None,
                EffectiveWorkingDirectory::Undetermined => panic!("{site:?}"),
            };
            (shell, directory)
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: shells_and_directories,
        expected: [
            (None, Some(".")),
            (Some("bash"), None),
            (None, None),
            (Some("sh"), Some("/tmp")),
        ]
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
    let call_graph = ProjectCallGraph::new(&project);
    let host = EffectiveShell::Default(DefaultShell::OfTheRunner {
        runner: RunnerKnowledge {
            platform: RunnerPlatform::MacOsOrLinux,
            hosting: RunnerHosting::GitHubHosted,
        },
    });
    let shells: Vec<EffectiveShell<'_>> = sites(&call_graph)
        .iter()
        .map(|site| site.effective_shell())
        .collect();
    similar_asserts::assert_eq!(
        actual: shells,
        expected: [
            EffectiveShell::Default(DefaultShell::OfTheJobContainer),
            EffectiveShell::Default(DefaultShell::OfTheJobContainer),
            host,
            EffectiveShell::Default(DefaultShell::OfTheRunnerOrTheJobContainer),
            EffectiveShell::Default(DefaultShell::OfTheRunnerOrTheJobContainer),
            EffectiveShell::Default(DefaultShell::OfTheRunnerOrTheJobContainer),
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
    let manifest_call_graph = ProjectCallGraph::new(&manifest);
    let step = sites(&manifest_call_graph).pop().unwrap();
    similar_asserts::assert_eq!(
        actual: step.effective_shell(),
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
    let call_graph = ProjectCallGraph::new(&project);
    let sites = sites(&call_graph);
    let described: Vec<_> = sites
        .iter()
        .map(|site| {
            (
                site.document.source().slice(site.step.span),
                site.effective_shell(),
                site.effective_working_directory(),
                call_graph.workspace_before(site, &only_invocation(&call_graph, site)),
            )
        })
        .collect();
    let runner_default = EffectiveShell::Default(DefaultShell::OfTheRunner {
        runner: RunnerKnowledge {
            platform: RunnerPlatform::MacOsOrLinux,
            hosting: RunnerHosting::GitHubHosted,
        },
    });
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
        actual: call_graph.step_site(sites[0].reference()).map(|site| site.reference()),
        expected: Some(sites[0].reference())
    );
    let reference_to_the_whole_file = StepReference {
        document: sites[0].document.id(),
        step_span: sites[0].document.source().full_span(),
    };
    similar_asserts::assert_eq!(
        actual: call_graph
            .step_site(reference_to_the_whole_file)
            .map(|site| site.reference()),
        expected: None
    );
}

#[test]
fn a_workspace_action_before_any_checkout_leaves_the_workspace_empty() {
    let project = workflow_project(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - uses: ./missing-action
                  - uses: ./missing-action
                  - uses: $/missing-action
                  - run: a
        "#});
    let call_graph = ProjectCallGraph::new(&project);
    let described: Vec<_> = sites(&call_graph)
        .iter()
        .map(|site| {
            (
                site.document.source().slice(site.step.span),
                call_graph.workspace_before(site, &only_invocation(&call_graph, site)),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: described,
        expected: [
            (
                Some("uses: ./missing-action"),
                WorkspaceCheckout::NothingCheckedOut
            ),
            (
                Some("uses: ./missing-action"),
                WorkspaceCheckout::NothingCheckedOut
            ),
            (
                Some("uses: $/missing-action"),
                WorkspaceCheckout::NothingCheckedOut
            ),
            (Some("run: a"), WorkspaceCheckout::Undetermined),
        ]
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
    let call_graph = ProjectCallGraph::new(&project);
    let sites = sites(&call_graph);
    let described: Vec<_> = sites
        .iter()
        .map(|site| {
            (
                site.document.source().slice(site.step.span),
                matches!(site.position, StepPosition::InsideParallelGroup { .. }),
                call_graph.workspace_before(site, &only_invocation(&call_graph, site)),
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
    project_of_composite_action(COMPOSITE_MANIFEST, workflow)
}

fn project_of_composite_action(manifest: &str, workflow: Option<&str>) -> Project {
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
            manifest,
            DocumentKind::ActionManifest,
            DocumentRole::ActionManifestByFileName,
        )
        .unwrap();
    resolve_local_action(&mut builder, "./local", manifest);
    builder.build()
}

fn only_invocation<'project>(
    call_graph: &ProjectCallGraph<'project>,
    site: &StepSite<'project>,
) -> StepSequenceInvocation<'project> {
    let mut invocations = call_graph.step_sequence_invocations(site.document, site.owner);
    similar_asserts::assert_eq!(actual: invocations.len(), expected: 1, "{invocations:?}");
    invocations.remove(0)
}

fn environment_names(environment: &InheritedEnvironment<'_>) -> Vec<String> {
    environment
        .blocks()
        .iter()
        .flat_map(|block| {
            block
                .variables()
                .literal()
                .unwrap()
                .entries
                .iter()
                .map(|entry| match entry {
                    TemplatedMappingEntry::Named { name, .. } => name.value.clone(),
                    TemplatedMappingEntry::ComputedName { .. }
                    | TemplatedMappingEntry::Inserted { .. } => String::new(),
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
    let call_graph = ProjectCallGraph::new(&project);
    let composite = sites(&call_graph).pop().unwrap();
    let invocation = only_invocation(&call_graph, &composite);
    similar_asserts::assert_eq!(
        actual: invocation.runner,
        expected: RunnerKnowledge {
            platform: RunnerPlatform::MacOsOrLinux,
            hosting: RunnerHosting::GitHubHosted,
        }
    );
    similar_asserts::assert_eq!(actual: invocation.operating_system, expected: RunnerOperatingSystem::MacOs);
    let caller = call_graph.composite_callers(composite.document);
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
    let environment = composite.inherited_environment(&invocation);
    assert!(matches!(environment, InheritedEnvironment::Known { .. }));
    similar_asserts::assert_eq!(
        actual: environment_names(&environment),
        expected: ["TOP", "JOB", "CALLER", "STEP"]
    );
    similar_asserts::assert_eq!(
        actual: composite.effective_shell(),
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
        actual: call_graph.workspace_before(&composite, &invocation),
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
    let call_graph = ProjectCallGraph::new(&project);
    let composite = sites(&call_graph).pop().unwrap();
    let invocation = only_invocation(&call_graph, &composite);
    similar_asserts::assert_eq!(
        actual: invocation.workspace_at_start,
        expected: WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository
    );
    similar_asserts::assert_eq!(
        actual: call_graph.workspace_before(&composite, &invocation),
        expected: WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository
    );
}

#[test]
fn jobs_that_share_their_steps_through_an_alias_each_start_from_their_own_workspace() {
    let project = workflow_project(indoc! {r#"
            on: push
            jobs:
              hosted:
                runs-on: ubuntu-latest
                steps: &steps
                  - uses: actions/checkout@v6
                  - uses: actions/checkout@v6
                  - run: a
              self-hosted:
                runs-on: self-hosted
                steps: *steps
              redirected:
                runs-on: ubuntu-latest
                env:
                  GIT_DIR: /tmp
                steps: *steps
        "#});
    let from_the_first_step = ProjectCallGraph::new(&project);
    let forwards = workspace_before_each_step(&from_the_first_step, sites(&from_the_first_step));
    let nothing = WorkspaceCheckout::NothingCheckedOut;
    let checkout = WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository;
    let undetermined = WorkspaceCheckout::Undetermined;
    similar_asserts::assert_eq!(
        actual: forwards.clone(),
        expected: [
            ("hosted", nothing),
            ("self-hosted", undetermined),
            ("redirected", nothing),
            ("hosted", checkout),
            ("self-hosted", undetermined),
            ("redirected", undetermined),
            ("hosted", checkout),
            ("self-hosted", undetermined),
            ("redirected", undetermined),
        ]
    );
    let from_the_last_step = ProjectCallGraph::new(&project);
    let backwards = workspace_before_each_step(
        &from_the_last_step,
        sites(&from_the_last_step).into_iter().rev().collect(),
    );
    similar_asserts::assert_eq!(
        actual: backwards.into_iter().rev().collect::<Vec<_>>(),
        expected: forwards
    );
}

#[test]
fn jobs_with_their_own_steps_each_keep_their_own_workspace() {
    let project = workflow_project(indoc! {r#"
            on: push
            jobs:
              checks-out:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v6
                  - run: a
              runs-a-script:
                runs-on: ubuntu-latest
                steps:
                  - run: b
                  - run: c
        "#});
    let call_graph = ProjectCallGraph::new(&project);
    similar_asserts::assert_eq!(
        actual: workspace_before_each_step(&call_graph, sites(&call_graph)),
        expected: [
            ("checks-out", WorkspaceCheckout::NothingCheckedOut),
            ("checks-out", WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository),
            ("runs-a-script", WorkspaceCheckout::NothingCheckedOut),
            ("runs-a-script", WorkspaceCheckout::Undetermined),
        ]
    );
}

#[test]
fn jobs_at_the_same_place_of_two_workflows_each_keep_their_own_workspace() {
    let mut builder = ProjectBuilder::new();
    for (name, first_step) in [
        ("checks-out.yml", "uses: actions/checkout@v6"),
        ("runs-a-script.yml", "run: b"),
    ] {
        builder
            .add_document(
                name,
                formatdoc! {r#"
                    on: push
                    jobs:
                      test:
                        runs-on: ubuntu-latest
                        steps:
                          - {first_step}
                          - run: a
                "#},
                DocumentKind::Workflow,
                DocumentRole::WorkflowInWorkflowsDirectory,
            )
            .unwrap();
    }
    let project = builder.build();
    let call_graph = ProjectCallGraph::new(&project);
    similar_asserts::assert_eq!(
        actual: workspace_before_each_step(&call_graph, sites(&call_graph)),
        expected: [
            ("test", WorkspaceCheckout::NothingCheckedOut),
            ("test", WorkspaceCheckout::UnmodifiedCheckoutOfProjectRepository),
            ("test", WorkspaceCheckout::NothingCheckedOut),
            ("test", WorkspaceCheckout::Undetermined),
        ]
    );
}

fn workspace_before_each_step<'project>(
    call_graph: &ProjectCallGraph<'project>,
    sites: Vec<StepSite<'project>>,
) -> Vec<(&'project str, WorkspaceCheckout)> {
    sites
        .iter()
        .map(|site| {
            let owner = match site.owner {
                StepSequenceOwner::Job { job, .. } => job.id.value.as_str(),
                StepSequenceOwner::CompositeAction { .. } => "composite action",
            };
            let invocation = only_invocation(call_graph, site);
            (owner, call_graph.workspace_before(site, &invocation))
        })
        .collect()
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
        let call_graph = ProjectCallGraph::new(&project);
        let composite = sites(&call_graph).pop().unwrap();
        similar_asserts::assert_eq!(
            actual: only_invocation(&call_graph, &composite).workspace_at_start,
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
    let call_graph = ProjectCallGraph::new(&project);
    let composite = sites(&call_graph).pop().unwrap();
    let invocations = call_graph.step_sequence_invocations(composite.document, composite.owner);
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
        actual: call_graph.step_sequence_invocations(composite.document, composite.owner),
        expected: invocations
    );
}

type CommandWithOrigin = Result<(String, StepShellOrigin), UnknownStepShell>;

/// GitHub ran a composite step with an empty shell under `bash -e {0}` on Linux, pwsh on Windows
/// and `sh -e {0}` in a job container. The run defaults of each calling job named another shell.
///
/// - Linux: [run 51732678392][on-linux], and with `shell: ''`: [run 51735184906][literal]
/// - Windows: [run 51735185094][on-windows]
/// - a job container: [run 51735184915][in-a-container]
///
/// [on-linux]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678392
/// [literal]: https://github.com/kjanat/action-ref-lab/actions/runs/51735184906
/// [on-windows]: https://github.com/kjanat/action-ref-lab/actions/runs/51735185094
/// [in-a-container]: https://github.com/kjanat/action-ref-lab/actions/runs/51735184915
#[test]
fn an_empty_shell_of_a_composite_step_is_the_default_shell_where_the_calling_job_runs() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          linux:
            runs-on: ubuntu-slim
            defaults: {run: {shell: sh}}
            steps:
              - uses: ./local
          windows:
            runs-on: windows-latest
            defaults: {run: {shell: bash}}
            steps:
              - uses: ./local
          container:
            runs-on: ubuntu-slim
            container: buildpack-deps:24.04-scm
            defaults: {run: {shell: bash}}
            steps:
              - uses: ./local
          container-from-an-expression:
            runs-on: ubuntu-slim
            container: ${{ inputs.image }}
            steps:
              - uses: ./local
    "#};
    let shells_under = |shell: &str, workflow: Option<&str>| -> Vec<Vec<CommandWithOrigin>> {
        let manifest = formatdoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: echo
                  shell: {shell}
        "#};
        let project = project_of_composite_action(&manifest, workflow);
        let call_graph = ProjectCallGraph::new(&project);
        let step = sites(&call_graph).pop().unwrap();
        call_graph
            .step_sequence_invocations(step.document, step.owner)
            .iter()
            .map(|invocation| {
                call_graph
                    .possible_shells_in_invocation(&step, invocation)
                    .into_iter()
                    .map(|shell| match shell {
                        PossibleStepShell::Command(command) => Ok((command.text, command.origin)),
                        PossibleStepShell::Unknown(unknown) => Err(unknown),
                    })
                    .collect()
            })
            .collect()
    };
    let defaults: [CommandWithOrigin; 4] = [
        Ok(("bash".to_owned(), StepShellOrigin::RunnerDefault)),
        Ok(("pwsh".to_owned(), StepShellOrigin::RunnerDefault)),
        Ok(("sh".to_owned(), StepShellOrigin::JobContainerDefault)),
        Err(UnknownStepShell::DefaultInAnUndeterminedJobContainer),
    ];
    similar_asserts::assert_eq!(
        actual: shells_under("''", Some(workflow)),
        expected: defaults.clone().map(|default| vec![default])
    );
    let written_sh = Ok((
        "sh".to_owned(),
        StepShellOrigin::Selected(SettingOrigin::Step),
    ));
    similar_asserts::assert_eq!(
        actual: shells_under("${{ inputs.posix == 'true' && 'sh' || '' }}", Some(workflow)),
        expected: defaults.map(|default| vec![written_sh.clone(), default])
    );
    similar_asserts::assert_eq!(
        actual: shells_under("''", None),
        expected: [vec![Err(UnknownStepShell::RunnerDefaultOnUndeterminedPlatform(
            UndeterminedRunnerPlatform::CompositeActionWithoutAKnownCaller
        ))]]
    );
}

/// GitHub failed a job with an empty shell in its run defaults at "Set up job".
///
/// - [run 51732678213][empty-from-matrix]
///
/// [empty-from-matrix]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678213
#[test]
fn an_empty_shell_in_the_run_defaults_of_a_job_runs_no_script() {
    let command_lines_with = |shells: &str| -> Vec<String> {
        let project = workflow_project(&formatdoc! {r#"
            on: push
            jobs:
              probe:
                strategy: {{matrix: {{shell: {shells}}}}}
                runs-on: ubuntu-slim
                defaults: {{run: {{shell: "${{{{ matrix.shell }}}}"}}}}
                steps:
                  - run: echo probe
        "#});
        let call_graph = ProjectCallGraph::new(&project);
        let step = sites(&call_graph).pop().unwrap();
        call_graph
            .possible_shells_of_step(&step)
            .into_iter()
            .map(|shell| match shell {
                PossibleStepShell::Command(command) => command.text,
                PossibleStepShell::Unknown(unknown) => panic!("{unknown:?}"),
            })
            .collect()
    };
    similar_asserts::assert_eq!(
        actual: ["['']", "['', sh]"].map(command_lines_with),
        expected: [Vec::new(), vec!["sh".to_owned()]]
    );
}

#[test]
fn composite_steps_without_a_known_caller_inherit_nothing_known() {
    let project = composite_project(None);
    let call_graph = ProjectCallGraph::new(&project);
    let composite = sites(&call_graph).pop().unwrap();
    similar_asserts::assert_eq!(
        actual: call_graph.composite_callers(composite.document),
        expected: []
    );
    let invocation = only_invocation(&call_graph, &composite);
    similar_asserts::assert_eq!(
        actual: invocation.runner,
        expected: RunnerKnowledge::undetermined(
            UndeterminedRunnerPlatform::CompositeActionWithoutAKnownCaller
        )
    );
    similar_asserts::assert_eq!(
        actual: invocation.operating_system,
        expected: RunnerOperatingSystem::Undetermined
    );
    similar_asserts::assert_eq!(actual: invocation.called_through.clone(), expected: []);
    let environment = composite.inherited_environment(&invocation);
    similar_asserts::assert_eq!(
        actual: caller_environment_and_names(&environment),
        expected: ("includes an unknown caller environment", vec!["STEP".to_owned()])
    );
    assert!(environment.may_alter_shell_startup());
    assert!(environment.may_alter_git_checkout());
    similar_asserts::assert_eq!(
        actual: call_graph.workspace_before(&composite, &invocation),
        expected: WorkspaceCheckout::Undetermined
    );
}

#[test]
fn composite_actions_that_call_each_other_take_settings_only_from_outside_the_cycle() {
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
    let call_graph = ProjectCallGraph::new(&project);
    let operating_systems: Vec<_> = sites(&call_graph)
        .into_iter()
        .filter(|site| site.document.kind() == DocumentKind::ActionManifest)
        .map(|site| {
            (
                site.document.source().name(),
                site.document.source().slice(site.step.span),
                call_graph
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
    let call_graph = ProjectCallGraph::new(&project);
    let run_step = sites(&call_graph).pop().unwrap();
    let callers: Vec<_> = call_graph
        .composite_callers(run_step.document)
        .iter()
        .map(|caller| caller.document.source().slice(caller.step.span))
        .collect();
    similar_asserts::assert_eq!(actual: callers, expected: [Some("uses: ./self")]);
    let invocation = only_invocation(&call_graph, &run_step);
    similar_asserts::assert_eq!(
        actual: invocation.runner,
        expected: RunnerKnowledge::undetermined(
            UndeterminedRunnerPlatform::CompositeActionWithoutAKnownCaller
        )
    );
    similar_asserts::assert_eq!(actual: invocation.called_through.clone(), expected: []);
    similar_asserts::assert_eq!(
        actual: caller_environment_and_names(&run_step.inherited_environment(&invocation)),
        expected: ("includes an unknown caller environment", vec![])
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
    let cases: [(&str, &str, &str, WorkspaceCheckout); 23] = [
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
            "explicit success condition",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                  if: success()"#},
            unmodified,
        ),
        (
            "default inputs written as constant expressions",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                  with:
                    ref: ${{ null }}
                    path: ${{ format('') }}
                    clean: ${{ true }}"#},
            unmodified,
        ),
        (
            "branch written as a constant expression",
            "ubuntu-latest",
            indoc! {r#"
                - uses: actions/checkout@v6
                  with:
                    ref: ${{ format('{0}', 'main') }}"#},
            undetermined,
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
        let call_graph = ProjectCallGraph::new(&project);
        let last = sites(&call_graph).pop().unwrap();
        call_graph.workspace_before(&last, &only_invocation(&call_graph, &last))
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
fn a_job_starts_with_nothing_checked_out_only_on_a_hosted_runner_without_containers() {
    let cases: [(&str, &str, &str, &str, WorkspaceCheckout); 6] = [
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
            WorkspaceCheckout::NothingCheckedOut,
        ),
        (
            "push and workflow_call triggers",
            "[push, workflow_call]",
            "ubuntu-latest",
            "",
            WorkspaceCheckout::NothingCheckedOut,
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
        let call_graph = ProjectCallGraph::new(&project);
        let step = sites(&call_graph).pop().unwrap();
        only_invocation(&call_graph, &step).workspace_at_start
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
        let call_graph = ProjectCallGraph::new(&project);
        let last = sites(&call_graph).pop().unwrap();
        call_graph.workspace_before(&last, &only_invocation(&call_graph, &last))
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
        let call_graph = ProjectCallGraph::new(&project);
        let step = sites(&call_graph).pop().unwrap();
        step.inherited_environment(&only_invocation(&call_graph, &step))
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
fn invocations_of_eight_composites_each_calling_the_next_ten_times_take_under_half_a_second() {
    const CHAIN_LENGTH: usize = 8;
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "workflow.yml",
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - uses: ./link0
            "#},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let mut manifests = Vec::new();
    for link in 0..CHAIN_LENGTH {
        let step = if link + 1 == CHAIN_LENGTH {
            indoc! {r#"
                - run: echo last
                  shell: bash
            "#}
            .to_owned()
        } else {
            formatdoc! {r#"
                - uses: ./link{next}
                "#,
                next = link + 1,
            }
            .repeat(10)
        };
        let steps: String = step.lines().map(|line| format!("    {line}\n")).collect();
        manifests.push(
            builder
                .add_document(
                    format!("link{link}/action.yml"),
                    formatdoc! {r#"
                        name: n
                        description: d
                        runs:
                          using: composite
                          steps:
                        {steps}"#},
                    DocumentKind::ActionManifest,
                    DocumentRole::ActionManifestByFileName,
                )
                .unwrap(),
        );
    }
    for (link, manifest) in manifests.into_iter().enumerate() {
        resolve_local_action(&mut builder, &format!("./link{link}"), manifest);
    }
    let project = builder.build();
    let call_graph = ProjectCallGraph::new(&project);
    let started = std::time::Instant::now();
    let last = sites(&call_graph)
        .into_iter()
        .find(|site| matches!(&site.step.execution, StepExecution::RunScript(_)))
        .unwrap();
    let invocations = call_graph.step_sequence_invocations(last.document, last.owner);
    let elapsed = started.elapsed();
    assert!(!invocations.is_empty());
    assert!(
        elapsed < std::time::Duration::from_millis(500),
        "{elapsed:?}"
    );
}
