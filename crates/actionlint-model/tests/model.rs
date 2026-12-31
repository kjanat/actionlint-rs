#[path = "../examples/ci.rs"]
#[allow(dead_code)]
mod ci;

use actionlint_model::*;
use std::sync::Arc;

#[test]
fn cache_inputs_reach_conditional_writes() {
    let workflow = ci::ci();
    let facts = ci::facts(&workflow);
    let scenario = Scenario::default();
    let job = workflow.execution("check", &facts, &scenario).unwrap();
    let producer = job.step(3).unwrap();
    assert!(workflow.jobs.len() == 1);
    assert!(job.body().steps.len() == 8);
    for (index, field, name) in [(4, "path", "pnpm-store"), (5, "key", "playwright")] {
        let output = ci::inspect(&job.step(index).unwrap(), field);
        assert!(output.producer.step.key() == producer.step().key());
        let [write] = output.writes.as_slice() else {
            panic!()
        };
        let graph = DataFlow::new(&facts, [job.instance()]).unwrap();
        let cache = job.step(index).unwrap();
        let StepKind::Uses { action, .. } = &cache.step().kind else {
            unreachable!()
        };
        let destination = ValueAt::ActionBinding(
            cache.id(),
            binding(action.inputs.literal().unwrap(), field)
                .unwrap()
                .key(),
        );
        assert!(
            graph
                .downstream(&write.value_id())
                .iter()
                .any(|e| e.destination == destination)
        );
        let chain = graph.trace(&destination);
        assert!(chain.iter().any(|e|e.source==write.value_id() && e.delivery==AvailabilityAtRead::Possible));
        assert!(
            chain
                .iter()
                .any(|e| e.source == ValueAt::Command(write.command_id().unwrap()))
        );
        assert!(write.applies == Match::Maybe);
        let site = &write.change.operation.span;
        assert!(site.text().contains(name));
        assert!(site.text().contains("$GITHUB_OUTPUT"));
        let Some(Predicate::CommandSucceeds(command)) = write.change.when else {
            panic!()
        };
        for success in [true, false] {
            let mut selected = Scenario::default();
            let operation = workflow
                .execution("check", &facts, &selected)
                .unwrap()
                .step(3)
                .unwrap()
                .id();
            if index == 5 {
                let echo = producer.commands().nth(1).unwrap().id.command;
                selected
                    .attempt_mut(operation.job.instance.job)
                    .record_command(
                        CommandRunId {
                            operation: operation.clone(),
                            command: echo,
                        },
                        Termination::Exit(0),
                    );
            }
            selected
                .attempt_mut(operation.job.instance.job)
                .record_command(
                    CommandRunId { operation, command },
                    Termination::Exit(i32::from(!success)),
                );
            let cache = workflow
                .execution("check", &facts, &selected)
                .unwrap()
                .step(index)
                .unwrap();
            let writes = ci::inspect(&cache, field).writes;
            if success {
                assert!(writes[0].applies == Match::Yes);
            } else {
                assert!(writes.is_empty());
                if index == 4 {
                    let script = cache.execution().step(3).unwrap();
                    assert!(script.commands().nth(2).unwrap().applies == Match::No);
                    assert!(script.file_reads().count() == 0);
                    assert!(
                        ci::inspect(&cache.execution().step(5).unwrap(), "key")
                            .writes
                            .is_empty()
                    );
                }
            }
        }
    }
}

#[test]
fn inserts_and_actions_preserve_prior_values() {
    let workflow = ci::ci();
    let facts = ci::facts(&workflow);
    for (event, os, hosting, debug) in [
        (EventKind::Push, Os::Linux, Hosting::GitHub, false),
        (EventKind::PullRequest, Os::Linux, Hosting::GitHub, true),
    ] {
        let scenario = Scenario {
            event: Some(&Event::new(event)),
            runner: Runner {
                os: Some(os),
                hosting: Some(hosting),
                ..Default::default()
            },
            debug: Some(debug),
            ..Default::default()
        };
        let step = workflow
            .execution("check", &facts, &scenario)
            .unwrap()
            .step(3)
            .unwrap();
        let process = step.environment(Phase::Process);
        let expr = step.environment(Phase::Expression);
        assert!(
            process
                .additional_sources()
                .map(|s| s.origin.span().unwrap().line())
                .collect::<Vec<_>>()
                == [9, 16, 18, 19, 21]
        );
        let debug_value = expr.get("CARGO_PROFILE_DEV_DEBUG");
        assert!(debug_value.candidates.len() == 5);
        assert!(debug_value.always_set());
        assert!(debug_value.candidates[4].value == EnvValue::Declared(&"line-tables-only".into()));
        let Some(Setting::Literal(entries)) = &step.execution().body().env else {
            panic!()
        };
        assert!(
            matches!(debug_value.candidates[3].origin,Origin::Job(_,entry) if entry.key()==entries[1].key())
        );
        assert!(expr.get("cargo_profile_dev_debug").always_set() == (os == Os::Windows));
        assert!(
            process.get("RUNNER_OS").candidates[0].value == EnvValue::Runtime(os.runner_name())
        );
        assert!(process.get("RUNNER_DEBUG").always_set() == debug);
        assert!(!expr.get("RUNNER_OS").always_set());
    }
}

fn job(span: &Span, id: &str, steps: Vec<Step>) -> Job {
    let body = StepJob::new(span.bind(RunsOn::Labels(vec!["linux".into()])), steps);
    Job::new(span.bind(id.into()), JobKind::Steps(Box::new(body)))
}

#[test]
fn composite_shares_declarations_and_scopes_invocation_writes() {
    let file = Source::new("action.yml", "run: write");
    let at = file.whole();
    let mut script = Step::run(at.bind("write".into()));
    let StepKind::Run { settings, .. } = &mut script.kind else {
        panic!()
    };
    settings.shell = Some(at.bind("bash".into()));
    let mut action = Action::new(
        file,
        ActionKind::Composite {
            steps: CompositeSteps::new(vec![script]).unwrap(),
            outputs: vec![],
        },
    );
    action.name = Some(at.bind("demo".into()));
    action.inputs.push(Input {
        id: at.bind("value".into()),
        kind: ActionInput::default(),
        description: None,
        required: Some(at.bind(true)),
    });
    let action = Arc::new(action);
    let mut workflow = Workflow::new(Source::new("ci.yml", "a b c"));
    let mut steps = vec![];
    for index in [0, 2] {
        let site = workflow.source.span(index..index + 1).unwrap();
        let mut call = Call::resolved(
            site.bind(ActionRef::Workspace("demo".into())),
            action.clone(),
        );
        call.inputs = Setting::Literal(vec![site.bind(Entry::set("value", "yes"))]);
        assert!(call.input("value").unwrap().supplied_value() == Some(&"yes".into()));
        steps.push(Step::uses(call));
    }
    let root = workflow.source.whole();
    steps.push(Step::run(root.bind("echo".into())));
    workflow.jobs.push(job(&root, "check", steps));
    let JobKind::Steps(body) = &workflow.jobs[0].kind else {
        unreachable!()
    };
    let (_, children) = body.steps[0].composite().unwrap();
    let mut facts = Facts::default();
    facts.set_effects(
        &children[0],
        vec![Change {
            command: None,
            operation: at.bind(Effect::Environment(Entry::set("A", "1"))),
            when: Some(Predicate::ActionPath(vec![body.steps[1].key()])),
            trust: Trust::Trusted,
        }],
    );
    let scenario = Scenario::default();
    let execution = workflow.execution("check", &facts, &scenario).unwrap();
    let first = execution.step(0).unwrap().nested(0).unwrap();
    let second = execution.step(1).unwrap().nested(0).unwrap();
    assert!(first.step().key() == second.step().key());
    assert!(first.effects().count() == 0);
    assert!(second.effects().count() == 1);
    assert!(
        second
            .environment(Phase::Process)
            .get("A")
            .candidates
            .is_empty()
    );
    let last = execution.step(2).unwrap();
    let a = last.environment(Phase::Process).get("A");
    assert!(a.candidates[0].origin.span().unwrap().source().file().path == "action.yml");
}

#[test]
fn caller_contract_needs_permissions_and_settings() {
    let mut target = Workflow::new(Source::new("reusable.yml", "build test"));
    let span = target.source.whole();
    target.triggers.push(span.bind(Trigger::Call(Contract {
        inputs: vec![Input {
            id: span.bind("flag".into()),
            kind: InputType::Boolean(None),
            description: None,
            required: Some(span.bind(true)),
        }],
        secrets: vec![Secret {
            id: span.bind("token".into()),
            description: None,
            required: Some(span.bind(true)),
        }],
        outputs: vec![OutputBinding::new("result", span.bind("ok".into()))],
    })));
    target.jobs.push(job(&span, "build", vec![]));
    let JobKind::Steps(build) = &mut target.jobs[0].kind else {
        unreachable!()
    };
    build.outputs.push(span.bind(Entry::set("tag", "v1")));
    let mut test = job(&span, "test", vec![Step::run(span.bind("pwd".into()))]);
    let build_id = target.jobs[0].key();
    test.needs.push(span.bind(Need::Job(build_id)));
    test.permissions = Some(span.bind(Permissions::WriteAll));
    let JobKind::Steps(body) = &mut test.kind else {
        unreachable!()
    };
    body.container = Some(Setting::Literal(Container::new(span.bind("alpine".into()))));
    body.defaults = Some(span.bind(Setting::Literal(Defaults {
        working_directory: Some(span.bind("src".into())),
        ..Default::default()
    })));
    target.jobs.push(test);
    let target = Arc::new(target);
    let mut caller = Workflow::new(Source::new("caller.yml", "call"));
    let at = caller.source.whole();
    let mut call = Call::resolved(
        at.bind(WorkflowRef::SelfRepository("reusable.yml".into())),
        target.clone(),
    );
    call.inputs
        .push(at.bind(Entry::set("flag", Value::Boolean(true))));
    assert!(call.input("flag").unwrap().supplied_value() == Some(&Value::Boolean(true)));
    assert!(call.output("result").unwrap().span == span);
    caller.permissions = Some(at.bind(Permissions::ReadAll));
    caller.jobs.push(Job::new(
        at.bind("invoke".into()),
        JobKind::Call {
            workflow: call,
            secrets: Secrets::Pass(vec![at.bind(Entry::set("token", Value::Runtime))]),
        },
    ));
    assert!(matches!(
        caller.jobs[0].secret("token"),
        Some(SecretBinding {
            declaration: Some(_),
            source: SecretSource::Passed(_)
        })
    ));
    let mut scenario = Scenario {
        caller: caller.caller("invoke"),
        runner: Runner {
            workspace: Some("/work"),
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(scenario.matches(&Predicate::Caller(caller.jobs[0].key())) == Match::Yes);
    let facts = Facts::default();
    scenario
        .attempt_mut(target.job("test").unwrap().key())
        .dependencies
        .insert(build_id, Status::Success);
    let execution = target.execution("test", &facts, &scenario).unwrap();
    let (dep, output) = execution
        .job_output(&JobOutputRef {
            job: build_id,
            name: "tag".into(),
        })
        .unwrap();
    assert!(dep.status == Some(Status::Success));
    assert!(output.value.value() == Some(&"v1".into()));
    assert!(execution.permissions().ceiling(Scope::Contents) == Some(Access::Read));
    assert!(
        execution
            .permissions()
            .declared
            .unwrap()
            .value
            .access(Scope::Contents)
            == Access::Write
    );
    assert!(Grants::default().set(Scope::Models, Access::Write).is_err());
    assert!(Grants::default().set(Scope::IdToken, Access::Read).is_err());
    let step = execution.step(0).unwrap();
    assert!(matches!(step.shell(), Some(Shell::ContainerSh(_))));
    assert!(step.process().runner.workspace == Some("/work"));
    assert!(step.filesystem().workspace.is_none());
    assert!(step.filesystem().working_directory.unwrap().0 == Level::Job);
}

#[test]
fn deferred_effect_is_visible_only_after_wait_on_matching_row() {
    let mut workflow = Workflow::new(Source::new("ci.yml", "start wait"));
    let span = workflow.source.whole();
    let mut start = Step::run(span.bind("write".into()));
    start.id = Some(span.bind("start".into()));
    let StepKind::Run { options, .. } = &mut start.kind else {
        unreachable!()
    };
    options.background = Some(span.bind(true));
    workflow.jobs.push(job(
        &span,
        "test",
        vec![
            start,
            Step::run(span.bind("before".into())),
            Step::new(span.clone(), StepKind::WaitAll(WaitAll::Bare)),
            Step::run(span.bind("after".into())),
        ],
    ));
    let JobKind::Steps(body) = &workflow.jobs[0].kind else {
        unreachable!()
    };
    let mut facts = Facts::default();
    facts.set_effects(
        &body.steps[0],
        vec![Change {
            command: None,
            operation: span.bind(Effect::Environment(Entry::set("A", "B"))),
            when: Some(Predicate::Matrix {
                key: "os".into(),
                value: "ubuntu".into(),
            }),
            trust: Trust::Untrusted,
        }],
    );
    facts.set_effects(&body.steps[1], vec![]);
    for os in ["ubuntu", "windows"] {
        let row = MatrixRow::from([("os".into(), os.into())]);
        let scenario = Scenario {
            matrix: Some(&row),
            ..Default::default()
        };
        let execution = workflow.execution("test", &facts, &scenario).unwrap();
        assert!(execution.step(1).unwrap().previous_effects().count() == 0);
        assert!(
            execution
                .step(3)
                .unwrap()
                .environment(Phase::Expression)
                .get("A")
                .always_set()
                == (os == "ubuntu")
        );
    }
}

#[test]
fn ci_commands_and_checkout_are_traversable() {
    let w = ci::ci();
    let facts = ci::facts(&w);
    let row = Scenario::default();
    let job = w.execution("check", &facts, &row).unwrap();
    let step = job.step(3).unwrap();
    facts.validate_script(step.step(), Stage::Main).unwrap();
    let commands = step.commands().collect::<Vec<_>>();
    assert!(
        matches!(&commands[0].declaration.program,Program::Executable{name,..} if name=="pnpm")
    );
    let write = ci::inspect(&job.step(5).unwrap(), "key");
    let (reader, path, history) = step.file_reads().next().unwrap();
    assert!(path == &FilePath::Workspace("pnpm-lock.yaml".into()));
    assert!(Some(reader) == write.writes[0].command_id());
    assert!(
        matches!(&write.writes[0].command.unwrap().program,Program::Executable{name,..} if name=="node")
    );
    assert!(matches!(
        history.changes[0].1.change.operation.value,
        Effect::Checkout(_)
    ));
    assert!(
        matches!(step.step().kind,StepKind::Run{ref script,..} if script.value==Text::Literal(step.renderings().next().unwrap().1.text.clone()))
    );
    let Some(Setting::Literal(entries)) = &w.env else {
        panic!()
    };
    assert!(
        matches!(&entries[0].value,Entry::Insert(e) if matches!(e.node(),Expr::Call{function:Function::FromJson,..}))
    );
}
