use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::ProjectCallGraph;
use actionlint_project_model::SettingOrigin;
use actionlint_project_model::StepSequenceInvocation;
use actionlint_project_model::StepSite;
use actionlint_project_model::step_shells::CustomShell;
use actionlint_project_model::step_shells::CustomShells;
use actionlint_project_model::step_shells::RUNTIME_ENVIRONMENT_NAMES;
use actionlint_project_model::step_shells::ScriptLanguage;
use actionlint_project_model::step_shells::ShFamilyShell;
use actionlint_project_model::step_shells::ShFamilyShellInput;
use actionlint_project_model::step_shells::ShellDialect;
use actionlint_project_model::step_shells::ShellInputOtherThanTheScriptFile;
use actionlint_project_model::step_shells::ShellOptionGroup;
use actionlint_project_model::step_shells::ShellOptionSetting;
use actionlint_project_model::step_shells::ShellOptionState;
use actionlint_project_model::step_shells::ShellOutcome;
use actionlint_project_model::step_shells::StepShellCommand;
use actionlint_project_model::step_shells::StepShellOrigin;
use actionlint_project_model::step_shells::UnknownScriptLanguageReason;
use actionlint_project_model::step_shells::UnsupportedShellInvocation;
use actionlint_project_model::step_shells::run_script_environment_names;
use actionlint_project_model::step_shells::shell_outcomes;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model_queries::UndeterminedRunnerPlatform;
use indoc::indoc;

fn project_of_one_document(text: &str, kind: DocumentKind) -> Project {
    let (name, role) = match kind {
        DocumentKind::Workflow => (
            ".github/workflows/ci.yml",
            DocumentRole::WorkflowInWorkflowsDirectory,
        ),
        DocumentKind::ActionManifest => ("action.yml", DocumentRole::ActionManifestByFileName),
    };
    let mut builder = ProjectBuilder::new();
    builder.add_document(name, text, kind, role).unwrap();
    builder.build()
}

fn of_each_run_script<'project, Value>(
    project: &'project Project,
    value_of: impl Fn(
        &ProjectCallGraph<'project>,
        &StepSite<'project>,
        &StepSequenceInvocation<'project>,
    ) -> Value,
) -> Vec<Value> {
    let call_graph = ProjectCallGraph::new(project);
    let mut values = Vec::new();
    for site in call_graph.step_sites() {
        if let StepExecution::RunScript(_) = site.step.execution {
            for invocation in call_graph.step_sequence_invocations(site.document, site.owner) {
                values.push(value_of(&call_graph, &site, &invocation));
            }
        }
    }
    values
}

fn shell_outcomes_of_project(
    project: &Project,
    custom_shells: &CustomShells,
) -> Vec<Vec<ShellOutcome>> {
    of_each_run_script(project, |call_graph, site, invocation| {
        shell_outcomes(
            site.effective_shell(),
            &call_graph.possible_shells_in_invocation(site, invocation),
            site.document.source(),
            custom_shells,
        )
    })
}

fn shell_outcomes_of_workflow(
    workflow: &str,
    custom_shells: &CustomShells,
) -> Vec<Vec<ShellOutcome>> {
    shell_outcomes_of_project(
        &project_of_one_document(workflow, DocumentKind::Workflow),
        custom_shells,
    )
}

fn sh_family(dialect: ShellDialect, set_options: &[(&'static str, bool)]) -> ShFamilyShell {
    ShFamilyShell {
        dialect,
        input: ShFamilyShellInput::ScriptFile(
            set_options
                .iter()
                .map(|(name, enabled)| ShellOptionSetting {
                    group: ShellOptionGroup::Set,
                    name,
                    state: if *enabled {
                        ShellOptionState::Enabled
                    } else {
                        ShellOptionState::Disabled
                    },
                })
                .collect(),
        ),
    }
}

fn command(
    language: &str,
    command_line: &str,
    origin: StepShellOrigin,
    interpreter: &str,
    sh_family: Option<ShFamilyShell>,
) -> ShellOutcome {
    ShellOutcome::Command {
        language: ScriptLanguage::new(language).unwrap(),
        shell: StepShellCommand {
            command_line: command_line.to_owned(),
            origin,
            interpreter: interpreter.to_owned(),
            sh_family,
        },
    }
}

fn unknown_shell(command: &str) -> ShellOutcome {
    ShellOutcome::ScriptLanguageUnknown(UnknownScriptLanguageReason::UnknownShell {
        command: command.to_owned(),
    })
}

fn shell_set_at_run_time(shell: &str) -> ShellOutcome {
    ShellOutcome::ScriptLanguageUnknown(UnknownScriptLanguageReason::ShellSetAtRunTime {
        shell: shell.to_owned(),
    })
}

#[test]
fn the_language_and_shell_of_a_script_follow_its_command_origin_and_shell_options() {
    let workflow = include_str!("fixtures/shells-by-origin-workflow.yml");
    let other = include_str!("fixtures/shells-by-runner-workflow.yml");
    let shells = CustomShells::default();
    similar_asserts::assert_eq!(
        actual: shell_outcomes_of_workflow(workflow, &shells),
        expected: [
            vec![command(
                "sh",
                "sh",
                StepShellOrigin::Selected(SettingOrigin::WorkflowDefaults),
                "sh",
                Some(sh_family(ShellDialect::Sh, &[("errexit", true)]))
            )],
            vec![command(
                "python",
                "python",
                StepShellOrigin::Selected(SettingOrigin::Step),
                "python",
                None
            )],
            vec![command(
                "bash",
                "bash -eo pipefail -c {0}",
                StepShellOrigin::Selected(SettingOrigin::Step),
                "bash",
                Some(ShFamilyShell {
                    dialect: ShellDialect::Bash,
                    input: ShFamilyShellInput::Unsupported(
                        UnsupportedShellInvocation::RunBlockIsNotReadAsScriptFile(
                            ShellInputOtherThanTheScriptFile::ScriptPathAsTheCommandString,
                        ),
                    ),
                })
            )],
            vec![command(
                "bash",
                "bash --noprofile -x {0}",
                StepShellOrigin::Selected(SettingOrigin::JobDefaults),
                "bash",
                Some(sh_family(ShellDialect::Bash, &[("xtrace", true)]))
            )],
            vec![shell_set_at_run_time("${{ matrix.shell }}")],
        ]
    );
    similar_asserts::assert_eq!(
        actual: shell_outcomes_of_workflow(other, &shells),
        expected: [
            vec![command(
                "bash",
                "bash",
                StepShellOrigin::RunnerDefault,
                "bash",
                Some(sh_family(ShellDialect::Bash, &[("errexit", true)]))
            )],
            vec![command(
                "sh",
                "sh",
                StepShellOrigin::JobContainerDefault,
                "sh",
                Some(sh_family(ShellDialect::Sh, &[("errexit", true)]))
            )],
            vec![command("pwsh", "pwsh", StepShellOrigin::RunnerDefault, "pwsh", None)],
            vec![ShellOutcome::ScriptLanguageUnknown(
                UnknownScriptLanguageReason::RunnerPlatformUnknown {
                    reason: UndeterminedRunnerPlatform::RunsOnLabelsWithoutAKnownPlatform,
                }
            )],
        ]
    );
}

/// GitHub ran a step without a shell under pwsh on a hosted Windows image, and under Windows
/// PowerShell after an earlier step renamed `pwsh.exe`.
///
/// - [run 51732678218][with-pwsh]
/// - [run 51732678484][without-pwsh]
///
/// [with-pwsh]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678218
/// [without-pwsh]: https://github.com/kjanat/action-ref-lab/actions/runs/51732678484
#[test]
fn a_self_hosted_windows_runner_has_pwsh_or_windows_powershell_as_its_default_shell() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          hosted:
            runs-on: windows-latest
            steps:
              - run: echo
          self-hosted:
            runs-on: [self-hosted, windows]
            steps:
              - run: echo
    "#};
    let default = |name: &str| command(name, name, StepShellOrigin::RunnerDefault, name, None);
    similar_asserts::assert_eq!(
        actual: shell_outcomes_of_workflow(workflow, &CustomShells::default()),
        expected: [
            vec![default("pwsh")],
            vec![default("pwsh"), default("powershell")],
        ]
    );
}

#[test]
fn the_shells_table_gives_a_custom_shell_its_language_and_shell_options() {
    let workflow = include_str!("fixtures/custom-shells-workflow.yml");
    let language = |name: &str| ScriptLanguage::new(name).unwrap();
    let shells = CustomShells::new(vec![
        CustomShell::new("nix develop -c bash {0}", language("bash")).with_shell_command_options(
            vec![ShellOptionSetting {
                group: ShellOptionGroup::Set,
                name: "errexit",
                state: ShellOptionState::Enabled,
            }],
        ),
        CustomShell::new("actions-shell rust-script {0}", language("rust")),
    ]);
    similar_asserts::assert_eq!(
        actual: shell_outcomes_of_workflow(workflow, &shells),
        expected: [
            vec![command(
                "bash",
                "nix  develop -c bash {0}",
                StepShellOrigin::Selected(SettingOrigin::Step),
                "nix",
                Some(sh_family(ShellDialect::Bash, &[("errexit", true)]))
            )],
            vec![command(
                "rust",
                "actions-shell rust-script {0}",
                StepShellOrigin::Selected(SettingOrigin::Step),
                "actions-shell",
                None
            )],
            vec![unknown_shell("/opt/py/bin/python3 {0}")],
        ]
    );
}

#[test]
fn a_shell_expression_with_literal_outcomes_gives_one_script_per_outcome() {
    let workflow = include_str!("fixtures/shell-expressions-workflow.yml");
    let bash_with = |command_line: &str, option: &'static str| {
        command(
            "bash",
            command_line,
            StepShellOrigin::Selected(SettingOrigin::JobDefaults),
            "bash",
            Some(sh_family(ShellDialect::Bash, &[(option, true)])),
        )
    };
    similar_asserts::assert_eq!(
        actual: shell_outcomes_of_workflow(workflow, &CustomShells::default()),
        expected: [
            vec![
                command(
                    "bash",
                    "bash",
                    StepShellOrigin::Selected(SettingOrigin::JobDefaults),
                    "bash",
                    Some(sh_family(ShellDialect::Bash, &[("errexit", true), ("pipefail", true)]))
                ),
                command(
                    "pwsh",
                    "pwsh",
                    StepShellOrigin::Selected(SettingOrigin::JobDefaults),
                    "pwsh",
                    None
                ),
            ],
            vec![bash_with("bash -e {0}", "errexit"), bash_with("bash -x {0}", "xtrace")],
            vec![
                command(
                    "sh",
                    "sh",
                    StepShellOrigin::Selected(SettingOrigin::JobDefaults),
                    "sh",
                    Some(sh_family(ShellDialect::Sh, &[("errexit", true)]))
                ),
                unknown_shell("nix-shell {0}"),
            ],
            vec![shell_set_at_run_time("${{ inputs.shell }}")],
            vec![ShellOutcome::ScriptLanguageUnknown(
                UnknownScriptLanguageReason::RunDefaultsSetAtRunTime
            )],
            vec![ShellOutcome::ScriptLanguageUnknown(
                UnknownScriptLanguageReason::JobContainerUnknown
            )],
        ]
    );
}

/// GitHub failed a step with `shell: BASH` on ubuntu-slim with "BASH: command not found".
///
/// - [run 51735185031][uppercase-bash]
///
/// [uppercase-bash]: https://github.com/kjanat/action-ref-lab/actions/runs/51735185031
#[test]
fn a_built_in_shell_name_in_another_case_is_an_unknown_shell_on_a_linux_runner() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          linux:
            runs-on: ubuntu-slim
            steps:
              - run: echo
                shell: BASH
          windows:
            runs-on: windows-latest
            steps:
              - run: echo
                shell: BASH
    "#};
    similar_asserts::assert_eq!(
        actual: shell_outcomes_of_workflow(workflow, &CustomShells::default()),
        expected: [
            vec![unknown_shell("BASH")],
            vec![command(
                "bash",
                "BASH",
                StepShellOrigin::Selected(SettingOrigin::Step),
                "BASH",
                Some(sh_family(ShellDialect::Bash, &[("errexit", true), ("pipefail", true)]))
            )],
        ]
    );
}

#[test]
fn a_matrix_key_repeated_in_a_shell_takes_one_value_in_each_outcome() {
    let workflow = include_str!("fixtures/repeated-matrix-key-in-shell-workflow.yml");
    similar_asserts::assert_eq!(
        actual: shell_outcomes_of_workflow(workflow, &CustomShells::default()),
        expected: [vec![
            unknown_shell("./tools/bash/bash {0}"),
            unknown_shell("./tools/python/python {0}"),
        ]]
    );
}

#[test]
fn a_shell_with_too_many_or_non_text_outcomes_is_set_at_run_time() {
    let workflow = include_str!("fixtures/shells-set-at-run-time-workflow.yml");
    similar_asserts::assert_eq!(
        actual: shell_outcomes_of_workflow(workflow, &CustomShells::default()),
        expected: [
            vec![shell_set_at_run_time("${{ matrix.first }} ${{ matrix.second }}")],
            vec![shell_set_at_run_time("${{ matrix.number }}")],
            vec![shell_set_at_run_time("${{ matrix.extra }}")],
            vec![shell_set_at_run_time("${{ matrix.missing }}")],
            vec![shell_set_at_run_time("${{ fromJSON(inputs.shells).first }}")],
        ]
    );
}

#[test]
fn a_composite_step_has_no_outcome_without_a_shell_and_no_matrix_for_its_shell_expression() {
    let project = project_of_one_document(
        include_str!("fixtures/composite-shell-expressions-action.yml"),
        DocumentKind::ActionManifest,
    );
    let selected_at_the_step =
        |command_line: &str, dialect, set_options: &[(&'static str, bool)]| {
            command(
                command_line,
                command_line,
                StepShellOrigin::Selected(SettingOrigin::Step),
                command_line,
                Some(sh_family(dialect, set_options)),
            )
        };
    similar_asserts::assert_eq!(
        actual: shell_outcomes_of_project(&project, &CustomShells::default()),
        expected: [
            vec![],
            vec![
                selected_at_the_step("sh", ShellDialect::Sh, &[("errexit", true)]),
                selected_at_the_step(
                    "bash",
                    ShellDialect::Bash,
                    &[("errexit", true), ("pipefail", true)]
                ),
            ],
            vec![shell_set_at_run_time("${{ matrix.shell }}")],
        ]
    );
}

#[test]
fn the_environment_names_list_the_declared_names_then_the_runtime_names() {
    let environment_names_in = |project: &Project| -> Vec<(Vec<String>, bool)> {
        of_each_run_script(project, |_, site, invocation| {
            let environment = run_script_environment_names(
                &site.inherited_environment(invocation),
                matches!(site.owner, StepSequenceOwner::CompositeAction { .. }),
            );
            (environment.names, environment.complete)
        })
    };
    let with_runtime = |declared: &[&str]| -> Vec<String> {
        declared
            .iter()
            .chain(RUNTIME_ENVIRONMENT_NAMES)
            .map(|name| (*name).to_owned())
            .collect()
    };
    similar_asserts::assert_eq!(
        actual: environment_names_in(&project_of_one_document(
            include_str!("fixtures/environment-names-workflow.yml"),
            DocumentKind::Workflow,
        )),
        expected: [
            (with_runtime(&["FIRST", "SECOND"]), true),
            (with_runtime(&["FIRST", "SECOND"]), false),
        ]
    );
    let names_in_a_composite_action: Vec<Vec<String>> =
        environment_names_in(&project_of_one_document(
            include_str!("fixtures/composite-with-bash-action.yml"),
            DocumentKind::ActionManifest,
        ))
        .into_iter()
        .map(|(names, _)| {
            names
                .into_iter()
                .filter(|name| name == "GITHUB_ACTION_PATH")
                .collect()
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: names_in_a_composite_action,
        expected: [vec!["GITHUB_ACTION_PATH".to_owned()]]
    );
}
