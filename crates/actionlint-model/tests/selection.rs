#[path = "../examples/matrix.rs"]
#[allow(dead_code)]
mod matrix;
use actionlint_model::*;

#[test]
fn matrix_rows_share_one_event_run() {
    let (_, _, rows) = matrix::fixture();
    let profiles = matrix::profiles();
    let event = Event::new(EventKind::Push);
    let runs = matrix::scenarios(&event, &rows, &profiles);
    assert!(runs[0].root_run == runs[1].root_run);
    assert_ne!(runs[0].id(), runs[1].id());
    let pr = Event::new(EventKind::PullRequest);
    assert_ne!(
        runs[0].root_run,
        matrix::scenarios(&pr, &rows, &profiles)[0].root_run
    );
}

#[test]
fn matrix_predicates_follow_axis_case() {
    let row = MatrixRow::from([("OS".into(), "linux".into())]);
    let scenario = Scenario {
        matrix: Some(&row),
        ..Default::default()
    };
    assert!(
        scenario.matches(&Predicate::Matrix {
            key: "os".into(),
            value: "linux".into()
        }) == Match::Yes
    );
    assert!(row.get("os") == row.get("OS"));
    assert!(row.cells.contains_key("OS"));
}

fn workflow(file: &Source, step: Step, container: Option<Setting<Container>>) -> Workflow {
    let at = file.whole();
    let mut body = StepJob::new(
        at.bind(RunsOn::Labels(vec!["ubuntu-latest".into()])),
        vec![step],
    );
    body.container = container;
    let mut w = Workflow::new(file.clone());
    w.jobs.push(Job::new(
        at.bind("test".into()),
        JobKind::Steps(Box::new(body)),
    ));
    w
}

fn linux(profile: &RunnerProfile) -> Scenario<'_> {
    Scenario {
        runner: Runner {
            os: Some(Os::Linux),
            profile: Some(profile),
            workspace: Some("/work"),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn step<'a>(w: &'a Workflow, facts: &'a Facts, s: &'a Scenario<'a>) -> AtStep<'a> {
    w.execution("test", facts, s).unwrap().step(0).unwrap()
}

#[test]
fn observed_docker_host_survives_an_unresolved_action() {
    let file = Source::new("x.yml", "uses: ./action");
    let mut call = Call::new(file.whole().bind(ActionRef::Workspace("./action".into())));
    call.inputs = Setting::Literal(vec![file.whole().bind(Entry::set("mode", "dry-run"))]);
    let action = Step::uses(call);
    let w = workflow(&file, action, None);
    let facts = Facts::default();
    let mut profile = RunnerProfile::default();
    profile
        .namespace
        .environment
        .push(RuntimeVariable::new("HOST_ONLY", Runtime::OperatingSystem));
    let mut s = linux(&profile);
    let id = step(&w, &facts, &s).id();
    s.attempt_mut(w.jobs[0].key()).credentials.actions_runtime = CredentialStatus::Available;
    s.attempt_mut(w.jobs[0].key()).containers.actions.insert(
        id,
        ContainerRuntime {
            workspace: Some(ContainerPath("/mounted".into())),
            ..Default::default()
        },
    );
    let observed = step(&w, &facts, &s);
    let env = observed.environment(Phase::Process);
    assert!(env.get("ACTIONS_RUNTIME_URL").always_set());
    assert!(env.get("ACTIONS_RUNTIME_TOKEN").always_set());
    assert!(env.get("INPUT_MODE").candidates[0].origin.operation() == Some(observed.id()));
    assert!(observed.process().workspace() == Some("/mounted"));
    assert!(matches!(
        observed.process().host,
        ProcessHost::DockerAction(_)
    ));
    assert!(
        observed
            .environment(Phase::Process)
            .get("HOST_ONLY")
            .candidates
            .is_empty()
    );
    s.retry(w.jobs[0].key()).unwrap();
    let unknown = step(&w, &facts, &s);
    assert!(unknown.process().workspace().is_none());
    assert!(
        unknown
            .environment(Phase::Process)
            .get("HOST_ONLY")
            .candidates[0]
            .applies
            == Match::Maybe
    );
}

#[test]
fn empty_container_scalar_uses_the_runner() {
    let file = Source::new("x.yml", "container: ''");
    let at = file.whole();
    let w = workflow(
        &file,
        Step::run(at.bind("echo ran".into())),
        Some(Setting::Literal(Container::new(at.bind("".into())))),
    );
    let mut profile = RunnerProfile::default();
    profile
        .namespace
        .shells
        .insert(Interpreter::Bash, AvailabilityOnPath::Available);
    let s = linux(&profile);
    let facts = Facts::default();
    let run = step(&w, &facts, &s);
    assert!(run.process().workspace() == Some("/work"));
    assert!(run.filesystem().container.is_none());
    assert!(matches!(run.process().host, ProcessHost::Runner));
    assert!(
        matches!(run.effective_shell().unwrap().resolution,ShellResolution::Selected(i) if i.interpreter==Interpreter::Bash)
    );
}

#[test]
fn custom_shell_respects_negative_lookup() {
    let file = Source::new("x.yml", "shell: Tool -F {0}");
    let at = file.whole();
    let mut run = Step::run(at.bind("echo ran".into()));
    let StepKind::Run { settings, .. } = &mut run.kind else {
        panic!()
    };
    settings.shell = Some(at.bind("Tool -F {0}".into()));
    let w = workflow(&file, run, None);
    let mut profile = RunnerProfile::default();
    profile.namespace.shells.insert(
        Interpreter::Custom("Tool".into()),
        AvailabilityOnPath::Missing,
    );
    let s = linux(&profile);
    let facts = Facts::default();
    let res = step(&w, &facts, &s).effective_shell().unwrap().resolution;
    assert!(matches!(res,ShellResolution::Missing(Interpreter::Custom(name)) if name=="Tool"));
}

#[test]
fn command_outcomes_keep_iteration_order_and_aggregate_uncertainty() {
    let file = Source::new("loop.yml", "for arg in a b; do check $arg && save; done");
    let at = file.whole();
    let run = Step::run(at.bind(file.whole().text().into()));
    let check = Command::new(at.clone(), Program::Function("check".into()));
    let mut save = Command::new(at.clone(), Program::Function("save".into()));
    save.when = Some(Predicate::CommandSucceeds(check.key()));
    let mut facts = Facts::default();
    facts.set_script(
        &run,
        Stage::Main,
        ScriptFacts {
            flow: vec![
                ControlFlow {
                    from: check.key(),
                    to: save.key(),
                    transfer: Transfer::OnSuccess,
                },
                ControlFlow {
                    from: save.key(),
                    to: check.key(),
                    transfer: Transfer::LoopBack,
                },
            ],
            commands: vec![check, save],
            ..Default::default()
        },
    );
    let w = workflow(&file, run, None);
    let mut s = Scenario::default();
    let job = w.jobs[0].key();
    let commands = step(&w, &facts, &s)
        .commands()
        .map(|run| run.id)
        .collect::<Vec<_>>();
    let applies = |s: &Scenario<'_>| step(&w, &facts, s).commands().nth(1).unwrap().applies;
    assert!(applies(&s) == Match::Maybe);
    let first = s
        .attempt_mut(job)
        .record_command(commands[0].clone(), Termination::Exit(0));
    s.attempt_mut(job)
        .record_command(commands[1].clone(), Termination::Exit(0));
    assert!(applies(&s) == Match::Yes);
    let last = s
        .attempt_mut(job)
        .record_command(commands[0].clone(), Termination::Exit(1));
    assert_ne!(first, last);
    let observations = step(&w, &facts, &s).command_observations();
    assert!(observations.len() == 3);
    assert!(observations[0].id == first);
    assert!(observations[1].command == commands[1].command);
    assert!(observations[2].id == last);
    assert!(observations[2].termination == Termination::Exit(1));
    assert!(applies(&s) == Match::Maybe);
    s.retry(job).unwrap();
    let retry = step(&w, &facts, &s);
    assert!(retry.command_observations().is_empty());
    let command = retry.commands().next().unwrap().id;
    let new = s
        .attempt_mut(job)
        .record_command(command.clone(), Termination::Signal(9));
    assert_ne!(new, first);
    assert!(applies(&s) == Match::No);
    s.attempt_mut(job)
        .record_command(command, Termination::Unknown);
    assert!(applies(&s) == Match::Maybe);
}

#[test]
fn configured_missing_or_blank_image_never_selects_the_runner() {
    let file = Source::new("x.yml", "container: {image: ''}");
    let at = file.whole();
    let facts = Facts::default();
    let s = Scenario::default();
    for image in [None, Some(at.bind("".into()))] {
        let w = workflow(
            &file,
            Step::run(at.bind("pwd".into())),
            Some(Setting::Literal(Container::configured(image))),
        );
        let run = step(&w, &facts, &s);
        assert!(matches!(run.process().host, ProcessHost::Undetermined));
        assert!(matches!(
            run.effective_shell().unwrap().resolution,
            ShellResolution::Computed
        ));
    }
}

#[test]
fn computed_container_uses_evaluations_and_observed_runtime() {
    let file = Source::new("x.yml", "container: ${{ matrix.image }}");
    let at = file.whole();
    let expr = Expression::read(at.clone(), Read::Matrix("image".into()));
    let facts = Facts::default();
    let profile = RunnerProfile::default();
    for declaration in [
        Setting::Expression(expr.clone()),
        Setting::Literal(Container::new(at.bind(Text::Expression(expr.clone())))),
    ] {
        let w = workflow(&file, Step::run(at.bind("pwd".into())), Some(declaration));
        let job = w.jobs[0].key();
        let mut s = linux(&profile);
        let unknown = step(&w, &facts, &s);
        assert!(matches!(unknown.process().host, ProcessHost::Undetermined));
        assert!(matches!(
            unknown.effective_shell().unwrap().resolution,
            ShellResolution::Computed
        ));
        s.attempt_mut(job).evaluations.record_job(Evaluation {
            expression: expr.clone(),
            site: EvaluationSite::Container,
            evaluator: Evaluator::Runner,
            alternatives: vec![Alternative {
                when: None,
                result: ExpressionResult::Known(KnownValue::Literal(
                    Literal::String(String::new()),
                )),
                sources: vec![],
            }],
        });
        assert!(matches!(
            step(&w, &facts, &s).process().host,
            ProcessHost::Runner
        ));
        s.retry(job).unwrap();
        s.attempt_mut(job).containers.job = Some(ContainerRuntime {
            workspace: Some(ContainerPath("/mounted".into())),
            ..Default::default()
        });
        let observed = step(&w, &facts, &s);
        assert!(observed.process().workspace() == Some("/mounted"));
        assert!(
            matches!(observed.effective_shell().unwrap().resolution,ShellResolution::Selected(i) if i.interpreter==Interpreter::Sh)
        );
    }
}

#[test]
fn action_environment_origins_follow_each_attempt() {
    let source = Source::new("action.yml", "inputs: {mode: {default: safe}}");
    let at = source.whole();
    let mut target = Action::new(
        source,
        ActionKind::Docker {
            image: at.bind(DockerImage::Dockerfile("Dockerfile".into())),
            entrypoint: None,
            args: vec![],
            env: vec![at.bind(Entry::set("IMAGE", "alpine"))],
            pre: None,
            post: None,
            outputs: vec![],
        },
    );
    target.inputs.push(Input {
        id: at.bind("mode".into()),
        kind: ActionInput {
            default: Some(at.bind("safe".into())),
            ..Default::default()
        },
        required: None,
        description: None,
    });
    let file = Source::new("ci.yml", "uses: ./action\nwith: {name: test}");
    let mut call = Call::resolved(
        file.whole().bind(ActionRef::Workspace("./action".into())),
        std::sync::Arc::new(target),
    );
    call.inputs = Setting::Literal(vec![file.whole().bind(Entry::set("name", "test"))]);
    let w = workflow(&file, Step::uses(call), None);
    let facts = Facts::default();
    let mut row = Scenario::default();
    let check = |row: &Scenario<'_>| {
        let op = step(&w, &facts, row);
        let env = op.environment(Phase::Process);
        for name in ["IMAGE", "INPUT_MODE", "INPUT_NAME"] {
            let origin = &env.get(name).candidates[0].origin;
            assert!(origin.operation() == Some(op.id()), "{name}");
            assert!(origin.span().is_some());
        }
        op.id()
    };
    let first = check(&row);
    row.retry(w.jobs[0].key()).unwrap();
    assert_ne!(first, check(&row));
}

#[test]
fn builtin_shells_with_custom_arguments_use_the_same_executable_lookup() {
    for (interpreter, dialect, template) in [
        (Interpreter::Bash, Dialect::Bash, "-eu {0}"),
        (Interpreter::Sh, Dialect::Posix, "-x {0}"),
        (Interpreter::Cmd, Dialect::Batch, r#"/C "{0}""#),
        (Interpreter::Pwsh, Dialect::PowerShell, "-File '{0}'"),
        (Interpreter::PowerShell, Dialect::PowerShell, "-File '{0}'"),
        (Interpreter::Python, Dialect::Python, "-u {0}"),
    ] {
        let shell = format!("{} {template}", interpreter.executable());
        let file = Source::new("x.yml", &shell);
        let at = file.whole();
        let mut run = Step::run(at.bind("echo ran".into()));
        let StepKind::Run { settings, .. } = &mut run.kind else {
            panic!()
        };
        settings.shell = Some(at.bind(shell.as_str().into()));
        let w = workflow(&file, run, None);
        let facts = Facts::default();
        let mut profile = RunnerProfile::default();
        profile
            .namespace
            .shells
            .insert(interpreter.clone(), AvailabilityOnPath::Missing);
        let mut s = linux(&profile);
        let missing = step(&w, &facts, &s);
        let resolution = missing.effective_shell().unwrap().resolution;
        assert!(
            matches!(&resolution, ShellResolution::Missing(i) if i == &interpreter),
            "{shell}: {resolution:?}"
        );
        let mut observed = ShellInvocation::custom("/bin/actual", "--run {0}");
        observed.arguments = Some(vec!["--run".into(), "task".into()]);
        s.shell_invocations
            .insert(missing.id(), ShellResolution::Selected(observed.clone()));
        assert!(
            matches!(step(&w,&facts,&s).effective_shell().unwrap().resolution,ShellResolution::Selected(i) if i == observed)
        );
        profile
            .namespace
            .shells
            .insert(interpreter.clone(), AvailabilityOnPath::Available);
        let s = linux(&profile);
        let ShellResolution::Selected(invocation) =
            step(&w, &facts, &s).effective_shell().unwrap().resolution
        else {
            panic!()
        };
        assert!(invocation.interpreter == interpreter);
        assert!(invocation.dialect == Some(dialect));
        assert!(invocation.template == template && invocation.arguments.is_none());
        assert!(!invocation.enabled.contains(&ShellOption::Pipefail));
    }
}
