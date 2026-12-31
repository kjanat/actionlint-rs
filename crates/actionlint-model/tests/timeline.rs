use actionlint_model::*;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Duration;

fn job(source: &Source, steps: Vec<Step>) -> Workflow {
    let at = source.whole();
    let mut workflow = Workflow::new(source.clone());
    let body = StepJob::new(at.bind(RunsOn::Labels(vec!["ubuntu-slim".into()])), steps);
    workflow.jobs.push(Job::new(
        at.bind("probe".into()),
        JobKind::Steps(Box::new(body)),
    ));
    workflow
}
fn script(at: &Span, name: &str, background: bool) -> Step {
    let mut s = Step::run(at.bind(Text::from("build")));
    s.id = Some(at.bind(name.into()));
    s.options_mut().unwrap().background = background.then(|| at.bind(true));
    s
}
fn wait(at: &Span, names: &[&str]) -> Step {
    Step::new(
        at.clone(),
        StepKind::Wait(WaitTargets::Many(
            names.iter().map(|name| at.bind((*name).into())).collect(),
        )),
    )
}
fn write(at: &Span, value: &str) -> Change {
    Change::new(at.bind(Effect::Environment(Entry::set("VERSION", value))))
}
fn value<'a>(step: &AtStep<'a>) -> Option<EnvValue<'a>> {
    step.environment(Phase::Expression)
        .get("VERSION")
        .candidates
        .first()
        .map(|v| v.value)
}
fn run<'a>(workflow: &'a Workflow, facts: &'a Facts, scenario: &'a Scenario<'a>) -> Execution<'a> {
    workflow.execution("probe", facts, scenario).unwrap()
}

#[test]
fn observed_wait_target_case() {
    // Recorded runs 49961001182 and 49961001161.
    for (yaml, name, waited) in [
        (
            include_str!(
                "../../../tests/actionlint-conformance/probes/github/2026-12-17-wait-id-case/probe-wait-for-a-background-step-in-other-case.yml"
            ),
            "CHECKOUT",
            false,
        ),
        (
            include_str!(
                "../../../tests/actionlint-conformance/probes/github/2026-12-17-wait-id-case/probe-wait-for-a-background-step-control.yml"
            ),
            "checkout",
            true,
        ),
    ] {
        let source = Source::local(DocumentKind::Workflow, "probe.yml", yaml);
        let at = source.whole();
        let start = yaml.find("sleep 5").unwrap();
        let mut checkout = Step::run(
            source
                .span(start..start + 7)
                .unwrap()
                .bind("sleep 5".into()),
        );
        checkout.id = Some(at.bind("checkout".into()));
        checkout.options_mut().unwrap().background = Some(at.bind(true));
        let offset = yaml.rfind(name).unwrap();
        let target = source.span(offset..offset + name.len()).unwrap();
        let w = job(
            &source,
            vec![
                checkout,
                wait(&target, &[name]),
                Step::run(at.bind("echo done".into())),
            ],
        );
        let facts = Facts::default();
        let row = Scenario::default();
        let execution = run(&w, &facts, &row);
        let observer = execution.step(2).unwrap();
        assert!(observer.pending().count() == usize::from(!waited));
        assert!(
            matches!(
                execution.step(1).unwrap().synchronization(),
                [Target::WrongCase(_)]
            ) != waited
        );
        assert!(observer.concurrent().count() == usize::from(!waited));
        assert!(
            (execution.step(0).unwrap().publications().next().unwrap().0
                == Publication::ImplicitWait)
                != waited
        );
    }
}

#[test]
fn finished_background_effects_publish_in_target_order_then_cancel_and_drain() {
    let source = Source::new("build.yml", "build");
    let at = source.whole();
    let mut a = script(&at, "a", true);
    a.continue_on_error = Some(at.bind(Setting::Literal(true)));
    let b = script(&at, "b", true);
    let cancel = script(&at, "server", true);
    let final_step = script(&at, "last", true);
    let mut facts = Facts::default();
    facts.set_effects(
        &a,
        vec![
            write(&at, "first"),
            Change::new(at.bind(Effect::WriteFile {
                path: "a.txt".into(),
                content: "ok".into(),
            })),
        ],
    );
    facts.set_effects(&b, vec![write(&at, "second")]);
    facts.set_effects(&cancel, vec![write(&at, "cancelled")]);
    facts.set_effects(&final_step, vec![write(&at, "cleanup")]);
    let observer = script(&at, "observer", false);
    facts.set_effects(&observer, vec![]);
    let w = job(
        &source,
        vec![
            a,
            b,
            cancel,
            final_step,
            observer,
            wait(&at, &["b", "a"]),
            script(&at, "read", false),
            wait(&at, &["b"]),
            Step::new(at.clone(), StepKind::Cancel(at.bind("server".into()))),
            script(&at, "check", false),
        ],
    );
    let mut row = Scenario::default();
    let op = |i| run(&w, &facts, &row).step(i).unwrap().id();
    let (a, b, server, observer) = (op(0), op(1), op(2), op(4));
    let failure = Outcome {
        outcome: Status::Failure,
        conclusion: Status::Failure,
    };
    row.attempt_mut(w.jobs[0].key())
        .outcomes
        .insert(a.clone(), Outcome::continued_failure());
    row.attempt_mut(w.jobs[0].key())
        .outcomes
        .insert(b.clone(), failure);
    row.attempt_mut(w.jobs[0].key()).outcomes.insert(
        server,
        Outcome {
            outcome: Status::Cancelled,
            conclusion: Status::Cancelled,
        },
    );
    row.attempt_mut(w.jobs[0].key())
        .observations
        .insert((a.clone(), observer.clone()), Progress::Finished);
    row.attempt_mut(w.jobs[0].key())
        .observations
        .insert((b.clone(), observer), Progress::Running);
    row.attempt_mut(w.jobs[0].key())
        .timeouts
        .insert(a.clone(), Duration::from_secs(60));
    let execution = run(&w, &facts, &row);
    let before = execution.step(4).unwrap();
    assert!(before.pending().count() == 4);
    assert!(before.pending_effects().count() == 4);
    assert!(before.filesystem().changes.len() == 1);
    assert!(value(&before).is_none());
    assert!(!before.concurrent().any(|op| op.id() == a));
    assert!(before.concurrent().any(|op| op.id() == b));
    let after = execution.step(6).unwrap();
    assert!(after.pending().count() == 2);
    assert!(value(&after) == Some(EnvValue::Declared(&"first".into())));
    assert!(after.dependencies().any(|d| d.id() == a));
    assert!(execution.step(0).unwrap().timeout() == Some(Duration::from_secs(60)));
    assert!(execution.step(0).unwrap().outcome() == Some(Outcome::continued_failure()));
    assert!(execution.step(1).unwrap().outcome() == Some(failure));
    assert!(matches!(
        execution.step(7).unwrap().synchronization(),
        [Target::AlreadySynchronized(_)]
    ));
    assert!(execution.step(1).unwrap().publications().count() == 2);
    assert!(matches!(
        execution.step(2).unwrap().publications().next(),
        Some((Publication::Cancel(_), Match::Yes))
    ));
    let merged = execution
        .timeline()
        .joins()
        .map(|j| j.propagated())
        .collect::<Vec<_>>();
    assert!(
        merged
            == [
                Some(Status::Failure),
                Some(Status::Success),
                Some(Status::Failure),
                Some(Status::Success),
                None
            ]
    );
    let end = execution.step(9).unwrap();
    assert!(end.pending().count() == 1);
    assert!(value(&end) == Some(EnvValue::Declared(&"cancelled".into())));
    assert!(execution.timeline().publications().last().unwrap().1 == Publication::ImplicitWait);
}

#[test]
fn skipped_dynamic_later_missing_and_parallel_targets_are_distinct() {
    let source = Source::new("group.yml", "parallel");
    let at = source.whole();
    let skipped = script(&at, "skipped", true);
    let mut facts = Facts::default();
    facts.set_effects(
        &skipped,
        vec![Change::new(at.bind(Effect::Output(Entry::set("x", "y"))))],
    );
    let read = StepOutputRef {
        step: skipped.key(),
        name: "x".into(),
    };
    let worker = script(&at, "worker", true);
    facts.set_effects(&worker, vec![write(&at, "possible")]);
    let group = ParallelGroup::new(vec![
        script(&at, "member", false),
        script(&at, "sibling", false),
    ])
    .unwrap();
    let expr = Expression::read(at.clone(), Read::Input("target".into()));
    let w = job(
        &source,
        vec![
            skipped,
            worker,
            Step::new(at.clone(), StepKind::Parallel(group)),
            script(&at, "fg", false),
            wait(&at, &["skipped", "later", "absent", "member", "fg"]),
            Step::new(
                at.clone(),
                StepKind::Wait(WaitTargets::One(at.bind(Text::Expression(expr)))),
            ),
            script(&at, "later", false),
            Step::new(at.clone(), StepKind::WaitAll(WaitAll::True)),
            script(&at, "done", false),
        ],
    );
    let mut scenario = Scenario::default();
    let skipped_id = run(&w, &facts, &scenario).step(0).unwrap().id();
    scenario
        .attempt_mut(w.jobs[0].key())
        .outcomes
        .insert(skipped_id, Outcome::skipped());
    let execution = run(&w, &facts, &scenario);
    let group = execution.step(2).unwrap();
    let child = group.parallel(0).unwrap();
    assert!(
        child
            .concurrent()
            .any(|s| s.id() == group.parallel(1).unwrap().id())
    );
    assert!(matches!(
        child.publications().next(),
        Some((Publication::GroupEnd(_), Match::Yes))
    ));
    assert!(matches!(
        execution.step(4).unwrap().synchronization(),
        [
            Target::Skipped(_),
            Target::Later(_),
            Target::Missing,
            Target::ParallelMember(_),
            Target::Foreground(_)
        ]
    ));
    assert!(matches!(
        execution.step(5).unwrap().synchronization(),
        [Target::Computed(_)]
    ));
    let next = execution.step(6).unwrap();
    assert!(next.pending().next().unwrap().applies == Match::Maybe);
    assert!(next.previous_effects().any(|e| e.applies == Match::Maybe));
    assert!(next.output(&read).is_none());
    assert!(execution.step(8).unwrap().pending().count() == 0);
}

#[test]
fn each_background_composite_reads_its_launch_state_and_local_writes() {
    let source = Source::new("build.yml", "action");
    let at = source.whole();
    let mut facts = Facts::default();
    let mut composite = vec![script(&at, "inner", false), script(&at, "inspect", false)];
    for s in &mut composite {
        let StepKind::Run { settings, .. } = &mut s.kind else {
            unreachable!()
        };
        settings.shell = Some(at.bind("bash".into()));
    }
    facts.set_effects(&composite[0], vec![write(&at, "internal")]);
    facts.set_effects(&composite[1], vec![]);
    let action = Arc::new(Action::new(
        Source::local(DocumentKind::ActionManifest, "action.yml", "steps"),
        ActionKind::Composite {
            steps: CompositeSteps::new(composite).unwrap(),
            outputs: vec![],
        },
    ));
    let invoke = || {
        Step::uses(Call::resolved(
            at.bind(ActionRef::Workspace("./setup".into())),
            action.clone(),
        ))
    };
    let first = script(&at, "first", false);
    let later = script(&at, "later", false);
    facts.set_effects(&first, vec![write(&at, "initial")]);
    facts.set_effects(&later, vec![write(&at, "later")]);
    let mut bg = invoke();
    bg.options_mut().unwrap().background = Some(at.bind(true));
    let mid = script(&at, "mid", false);
    facts.set_effects(&mid, vec![write(&at, "group-start")]);
    let w = job(
        &source,
        vec![
            first,
            bg,
            later,
            Step::new(at.clone(), StepKind::WaitAll(WaitAll::Bare)),
            mid,
            Step::new(
                at.clone(),
                StepKind::Parallel(ParallelGroup::new(vec![invoke(), invoke()]).unwrap()),
            ),
        ],
    );
    let row = Scenario::default();
    let execution = run(&w, &facts, &row);
    assert!(value(&execution.step(2).unwrap()) == Some(EnvValue::Declared(&"initial".into())));
    let inner = execution.step(1).unwrap().nested(0).unwrap();
    assert!(value(&inner) == Some(EnvValue::Declared(&"initial".into())));
    assert!(
        value(&execution.step(1).unwrap().nested(1).unwrap())
            == Some(EnvValue::Declared(&"internal".into()))
    );
    assert!(execution.timeline().instances(inner.step().key()).count() == 3);
    let later = execution.step(2).unwrap();
    assert!(later.concurrent().any(|op| op.id() == inner.id()));
    assert!(inner.concurrent().any(|op| op.id() == later.id()));
    assert!(
        !inner
            .concurrent()
            .any(|op| op.id() == execution.step(1).unwrap().id())
    );
    assert!(inner.id() == execution.step(1).unwrap().nested(0).unwrap().id());
    assert_ne!(
        inner.id(),
        execution
            .step(5)
            .unwrap()
            .parallel(0)
            .unwrap()
            .nested(0)
            .unwrap()
            .id()
    );
    let group = execution.step(5).unwrap();
    assert!(
        value(&group.parallel(0).unwrap().nested(0).unwrap())
            == Some(EnvValue::Declared(&"group-start".into()))
    );
    assert!(
        value(&group.parallel(0).unwrap().nested(0).unwrap())
            == value(&group.parallel(1).unwrap().nested(0).unwrap())
    );
}

#[test]
fn action_state_and_hooks_are_scoped_to_one_invocation() {
    let source = Source::new("hooks.yml", "action");
    let at = source.whole();
    let condition = Expression::new(
        at.clone(),
        Expr::Call {
            function: Function::Always,
            arguments: vec![],
        },
    );
    let action = Arc::new(Action::new(
        Source::local(DocumentKind::ActionManifest, "action.yml", "steps"),
        ActionKind::JavaScript {
            runtime: at.bind(NodeRuntime::Node24),
            main: at.bind("main.js".into()),
            outputs: vec![],
            pre: Some(Hook {
                entrypoint: at.bind("pre.js".into()),
                condition: None,
            }),
            post: Some(Hook {
                entrypoint: at.bind("post.js".into()),
                condition: Some(condition.clone()),
            }),
        },
    ));
    let invoke = || {
        Step::uses(Call::resolved(
            at.bind(ActionRef::Repository(RepositoryRef::new(
                "example",
                "action",
                "",
                RevisionRequest::Named("main".into()),
            ))),
            action.clone(),
        ))
    };
    let first = invoke();
    let second = invoke();
    let first_id = first.key();
    let second_id = second.key();
    let mut facts = Facts::default();
    facts.set_stage_effects(
        &first,
        Stage::Pre,
        vec![Change::new(
            at.bind(Effect::SaveState(Entry::set("TEMP", "id"))),
        )],
    );
    facts.set_effects(&first, vec![]);
    facts.set_stage_effects(&first, Stage::Post, vec![write(&at, "cleanup")]);
    let bg = script(&at, "bg", true);
    facts.set_effects(&bg, vec![write(&at, "after-drain")]);
    let w = job(&source, vec![first, second, bg]);
    let row = Scenario {
        conditions: vec![(&condition, true)],
        ..Default::default()
    };
    let timeline = run(&w, &facts, &row).timeline();
    let hooks = timeline
        .operations()
        .filter(|o| o.site().hook().is_some())
        .map(|o| (o.step().key(), o.site().stage))
        .collect::<Vec<_>>();
    assert!(
        hooks
            == [
                (first_id, Stage::Pre),
                (second_id, Stage::Pre),
                (second_id, Stage::Post),
                (first_id, Stage::Post)
            ]
    );
    let operations = timeline.instances(first_id).collect::<Vec<_>>();
    assert_ne!(operations[0].id(), operations[1].id());
    assert!(operations[1].previous_effects().count() == 1);
    assert!(operations[2].effects().count() == 1);
    let sibling = timeline.instances(second_id).last().unwrap();
    assert!(
        sibling
            .previous_effects()
            .all(|effect| effect.change.operation.value.visibility() != Visibility::ActionState)
    );
    assert!(sibling.pending().count() == 0);
    assert!(value(&sibling) == Some(EnvValue::Declared(&"after-drain".into())));
}

#[test]
fn expansions_and_retries_preserve_only_their_own_observations() {
    let source = Source::new("matrix.yml", "run");
    let w = job(&source, vec![script(&source.whole(), "test", false)]);
    let row = MatrixRow::from([
        ("os".into(), "linux".into()),
        ("tool".into(), Value::Runtime),
    ]);
    let mut rows = [
        Scenario {
            matrix: Some(&row),
            ..Default::default()
        },
        Scenario::default(),
    ];
    rows[0].attempt_mut(w.jobs[0].key()).state = JobState::Queued(QueueReason::MatrixLimit);
    rows[1].attempt_mut(w.jobs[0].key()).state = JobState::Skipped;
    let facts = Facts::default();
    let instances = w.instances(w.jobs[0].key(), &rows).collect::<Vec<_>>();
    assert!(instances.len() == 2);
    assert_ne!(instances[0].id(), instances[1].id());
    assert!(instances[0].state() == JobState::Queued(QueueReason::MatrixLimit));
    assert!(instances[1].execution(&facts).is_none());
    assert!(
        rows[0].matches(&Predicate::Matrix {
            key: "tool".into(),
            value: "node".into()
        }) == Match::Maybe
    );
    assert!(
        rows[0].matches(&Predicate::Matrix {
            key: "os".into(),
            value: "linux".into()
        }) == Match::Yes
    );
    let old = instances[0]
        .execution(&facts)
        .unwrap()
        .step(0)
        .unwrap()
        .id();
    rows[0]
        .attempt_mut(w.jobs[0].key())
        .outcomes
        .insert(old.clone(), Outcome::continued_failure());
    rows[0].retry(w.jobs[0].key()).unwrap();
    let next = run(&w, &facts, &rows[0]).step(0).unwrap();
    assert!(next.id().job.instance == old.job.instance);
    assert_ne!(next.id(), old);
    assert!(next.outcome().is_none());
}

fn outcome(status: Status) -> Outcome {
    Outcome {
        outcome: status,
        conclusion: status,
    }
}

#[test]
fn observed_cancel_target_case_and_prior_failures() {
    // Recorded runs 49961765982 and 49961766113.
    for (yaml, name, status) in [
        (
            include_str!(
                "../../../tests/actionlint-conformance/probes/github/2026-12-17-cancel-id-case/probe-cancel-a-background-step-control.yml"
            ),
            "checkout",
            Status::Cancelled,
        ),
        (
            include_str!(
                "../../../tests/actionlint-conformance/probes/github/2026-12-17-cancel-id-case/probe-cancel-a-background-step-in-other-case.yml"
            ),
            "CHECKOUT",
            Status::Success,
        ),
    ] {
        assert!(yaml.contains(&format!("cancel: {name}")));
        let file = Source::new("probe.yml", yaml);
        let at = file.whole();
        let mut sleep = script(&at, "checkout", true);
        if let StepKind::Run { script, .. } = &mut sleep.kind {
            *script = at.bind("sleep 20".into());
        }
        let w = job(
            &file,
            vec![
                sleep,
                Step::new(at.clone(), StepKind::Cancel(at.bind(name.into()))),
                Step::run(at.bind("echo done".into())),
            ],
        );
        let facts = Facts::default();
        let mut row = Scenario::default();
        let id = run(&w, &facts, &row).step(0).unwrap().id();
        let job = w.jobs[0].key();
        row.attempt_mut(job)
            .outcomes
            .insert(id.clone(), outcome(status));
        let execution = run(&w, &facts, &row);
        let control = execution.step(1).unwrap();
        assert!(
            matches!(control.synchronization(), [Target::WrongCase(_)]) == (name == "CHECKOUT")
        );
        assert!(control.outcome() == Some(outcome(Status::Success)));
        assert!(execution.step(2).unwrap().pending().count() == usize::from(name == "CHECKOUT"));
        assert!(execution.timeline().background_result() == Some(Status::Success));
        row.attempt_mut(job)
            .outcomes
            .insert(id, outcome(Status::Failure));
        let execution = run(&w, &facts, &row);
        assert!(execution.step(1).unwrap().outcome() == Some(outcome(Status::Success)));
        assert!(execution.step(2).unwrap().applies() == Match::Yes);
        assert!(execution.timeline().background_result() == Some(Status::Failure));
    }
}

#[test]
fn failed_join_blocks_success_guards_but_preserves_runner_file_writes() {
    let file = Source::new("flow.yml", "flow");
    let at = file.whole();
    let mut facts = Facts::default();
    let bg = script(&at, "bg", true);
    facts.set_effects(&bg, vec![write(&at, "before-exit")]);
    let guarded = Expression::read(at.clone(), Read::Input("enabled".into()));
    let mut normal = script(&at, "normal", false);
    normal.options_mut().unwrap().condition = Some(guarded.clone());
    facts.set_effects(&normal, vec![write(&at, "unreachable")]);
    let mut cleanup = script(&at, "cleanup", false);
    cleanup.options_mut().unwrap().condition = Some(Expression::new(
        at.clone(),
        Expr::Call {
            function: Function::Always,
            arguments: vec![],
        },
    ));
    let w = job(
        &file,
        vec![
            bg,
            wait(&at, &["bg"]),
            normal,
            script(&at, "ordinary", false),
            cleanup,
        ],
    );
    let mut row = Scenario::default();
    let job = w.jobs[0].key();
    let id = run(&w, &facts, &row).step(0).unwrap().id();
    let guard = run(&w, &facts, &row).step(2).unwrap().id();
    row.attempt_mut(job)
        .conditions
        .insert((guard, guarded.key()), true);
    assert!(run(&w, &facts, &row).step(2).unwrap().applies() == Match::Maybe);
    row.attempt_mut(job)
        .outcomes
        .insert(id.clone(), outcome(Status::Failure));
    let execution = run(&w, &facts, &row);
    assert!(execution.step(1).unwrap().outcome() == Some(outcome(Status::Failure)));
    assert!(execution.step(2).unwrap().effects().count() == 0);
    assert!(execution.step(3).unwrap().outcome() == Some(Outcome::skipped()));
    let cleanup = execution.step(4).unwrap();
    assert!(cleanup.applies() == Match::Yes);
    assert!(value(&cleanup) == Some(EnvValue::Declared(&"before-exit".into())));
    row.attempt_mut(job)
        .outcomes
        .insert(id, Outcome::continued_failure());
    assert!(run(&w, &facts, &row).step(2).unwrap().applies() == Match::Yes);
}

#[test]
fn unresolved_wait_and_drain_have_complementary_paths() {
    let file = Source::new("flow.yml", "flow");
    let at = file.whole();
    let mut facts = Facts::default();
    let bg = script(&at, "bg", true);
    let fg = script(&at, "fg", false);
    facts.set_effects(&bg, vec![write(&at, "old")]);
    facts.set_effects(&fg, vec![write(&at, "new")]);
    let dynamic = Step::new(
        at.clone(),
        StepKind::Wait(WaitTargets::One(at.bind(Text::Expression(
            Expression::read(at.clone(), Read::Input("target".into())),
        )))),
    );
    let w = job(
        &file,
        vec![
            bg,
            dynamic,
            fg,
            Step::new(at.clone(), StepKind::WaitAll(WaitAll::Bare)),
            script(&at, "read", false),
            Step::new(at.clone(), StepKind::WaitAll(WaitAll::True)),
        ],
    );
    let mut row = Scenario::default();
    let job = w.jobs[0].key();
    let id = run(&w, &facts, &row).step(0).unwrap().id();
    row.attempt_mut(job)
        .outcomes
        .insert(id.clone(), outcome(Status::Success));
    let execution = run(&w, &facts, &row);
    let control = execution.step(1).unwrap().id();
    let paths = execution
        .step(0)
        .unwrap()
        .publication_paths()
        .collect::<Vec<_>>();
    assert!(paths.len() == 2);
    assert!(paths.iter().all(|p| p.applies == Match::Maybe));
    assert!(
        paths[0].condition
            == PublicationCondition::Selected {
                control: control.step,
                target: id.step
            }
    );
    assert!(
        paths[1].condition
            == PublicationCondition::Unselected {
                controls: vec![control.step],
                target: id.step
            }
    );
    let read = execution.step(4).unwrap();
    assert!(read.pending().count() == 0);
    let vars = read.environment(Phase::Process);
    let candidates = vars.get("VERSION").candidates;
    assert!(candidates.len() == 2);
    assert!(
        candidates[0].value == EnvValue::Declared(&"old".into())
            && candidates[0].applies == Match::Maybe
    );
    assert!(candidates[1].value == EnvValue::Declared(&"new".into()));
    for (target, expected) in [("bg", "new"), ("other", "old")] {
        row.attempt_mut(job)
            .targets
            .insert(control.clone(), vec![target.into()]);
        let execution = run(&w, &facts, &row);
        assert!(execution.step(0).unwrap().publications().count() == 1);
        assert!(value(&execution.step(4).unwrap()) == Some(EnvValue::Declared(&expected.into())));
    }
}

#[test]
fn attempt_data_is_local_to_job_and_retry() {
    let file = Source::new("jobs.yml", "jobs");
    let at = file.whole();
    let mut w = job(
        &file,
        vec![
            script(&at, "a", true),
            script(&at, "b", true),
            script(&at, "x", false),
            script(&at, "y", false),
        ],
    );
    w.jobs.push(Job::new(
        at.bind("other".into()),
        JobKind::Steps(Box::new(StepJob::new(
            at.bind(RunsOn::Labels(vec!["ubuntu".into()])),
            vec![script(&at, "a", false)],
        ))),
    ));
    let facts = Facts::default();
    let mut row = Scenario::default();
    let job = w.jobs[0].key();
    let other = w.jobs[1].key();
    let op = |i| run(&w, &facts, &row).step(i).unwrap().id();
    let (a, b, x) = (op(0), op(1), op(2));
    let attempt = row.attempt_mut(job);
    attempt
        .observations
        .insert((a.clone(), x), Progress::Finished);
    attempt.limits.background_slots = Some(NonZeroU32::MIN);
    attempt.targets.insert(b, vec!["a".into()]);
    attempt.dependencies.insert(other, Status::Failure);
    let execution = run(&w, &facts, &row);
    assert!(
        !execution
            .step(0)
            .unwrap()
            .concurrent()
            .any(|op| op.step.key() == execution.step(1).unwrap().step().key())
    );
    let later = execution.step(3).unwrap();
    assert!(!later.concurrent().any(|op| op.id() == a));
    assert!(later.pending().next().unwrap().progress == Progress::Finished);
    assert!(row.attempt(other).dependencies.is_empty());
    assert!(row.attempt(other).limits.background_slots.is_none());
    row.attempt_mut(job).state = JobState::CancelledInQueue(Cancellation::Superseded);
    assert!(w.execution("probe", &facts, &row).is_none());
    assert!(w.execution("other", &facts, &row).is_some());
    row.retry(job).unwrap();
    let retry = row.attempt(job);
    assert!(
        retry.observations.is_empty() && retry.dependencies.is_empty() && retry.targets.is_empty()
    );
    assert!(retry.limits.background_slots.is_none() && retry.state == JobState::Expanded);
    assert!(run(&w, &facts, &row).step(3).unwrap().concurrent().count() == 2);
}

#[test]
fn shared_composite_commands_and_guards_follow_individual_invocations() {
    let source = Source::new("x.yml", "script");
    let at = source.whole();
    let mut inner = script(&at, "worker", false);
    let enabled = Expression::read(at.clone(), Read::Input("enabled".into()));
    inner.options_mut().unwrap().condition = Some(enabled.clone());
    if let StepKind::Run { settings, .. } = &mut inner.kind {
        settings.shell = Some(at.bind("sh".into()));
    }
    let mut facts = Facts::default();
    let command = Command::new(at.clone(), Program::Builtin("echo".into()));
    let id = command.key();
    let mut change = write(&at, "value");
    change.command = Some(id);
    change.when = Some(Predicate::CommandSucceeds(id));
    facts.set_effects(
        &inner,
        vec![
            change,
            Change::new(at.bind(Effect::WriteFile {
                path: FilePath::Workspace("out".into()),
                content: Value::Runtime,
            })),
        ],
    );
    facts.set_script(
        &inner,
        Stage::Main,
        ScriptFacts {
            commands: vec![command],
            ..Default::default()
        },
    );
    let action = Arc::new(Action::new(
        Source::local(DocumentKind::ActionManifest, "action.yml", "steps"),
        ActionKind::Composite {
            steps: CompositeSteps::new(vec![inner]).unwrap(),
            outputs: vec![],
        },
    ));
    let invoke = || {
        Step::uses(Call::resolved(
            at.bind(ActionRef::Workspace("./setup".into())),
            action.clone(),
        ))
    };
    let mut first = invoke();
    first.options_mut().unwrap().background = Some(at.bind(true));
    let w = job(
        &source,
        vec![
            first,
            script(&at, "reader", false),
            invoke(),
            Step::new(at.clone(), StepKind::WaitAll(WaitAll::Bare)),
        ],
    );
    let job = w.jobs[0].key();
    let mut row = Scenario::default();
    let at_inner = |i| {
        run(&w, &facts, &row)
            .step(i)
            .unwrap()
            .nested(0)
            .unwrap()
            .id()
    };
    let (a, b) = (at_inner(0), at_inner(2));
    for (operation, success) in [(a.clone(), true), (b.clone(), false)] {
        row.attempt_mut(job)
            .conditions
            .insert((operation.clone(), enabled.key()), true);
        row.attempt_mut(job).record_command(
            CommandRunId {
                operation,
                command: id,
            },
            Termination::Exit(i32::from(!success)),
        );
    }
    let execution = run(&w, &facts, &row);
    let observer = execution.step(1).unwrap();
    let deferred = observer.pending_effects().next().unwrap();
    assert!(deferred.producer.id() == a && deferred.applies == Match::Yes);
    assert!(
        observer
            .filesystem()
            .file(&FilePath::Workspace("out".into()))
            .changes[0]
            .1
            .applies
            == Match::Maybe
    );
    assert!(
        execution
            .step(2)
            .unwrap()
            .nested(0)
            .unwrap()
            .command_effects(id)
            .count()
            == 0
    );
    row.attempt_mut(job)
        .conditions
        .insert((b, enabled.key()), false);
    let execution = run(&w, &facts, &row);
    assert!(execution.step(2).unwrap().nested(0).unwrap().applies() == Match::No);
    assert!(execution.step(0).unwrap().nested(0).unwrap().applies() == Match::Yes);
}

#[test]
fn parallel_barrier_uses_conclusions_and_observed_control_result() {
    let source = Source::new("group.yml", "parallel");
    let at = source.whole();
    let group = Step::new(
        at.clone(),
        StepKind::Parallel(
            ParallelGroup::new(vec![
                script(&at, "left", false),
                script(&at, "right", false),
            ])
            .unwrap(),
        ),
    );
    let w = job(&source, vec![group, script(&at, "later", false)]);
    let facts = Facts::default();
    let mut row = Scenario::default();
    let job = w.jobs[0].key();
    let group = run(&w, &facts, &row).step(0).unwrap();
    let id = group.id();
    let left = group.parallel(0).unwrap().id();
    let right = group.parallel(1).unwrap().id();
    row.attempt_mut(job)
        .outcomes
        .insert(left, outcome(Status::Failure));
    row.attempt_mut(job)
        .outcomes
        .insert(right, outcome(Status::Success));
    assert!(run(&w, &facts, &row).step(1).unwrap().applies() == Match::No);
    row.attempt_mut(job)
        .outcomes
        .insert(id, Outcome::continued_failure());
    assert!(run(&w, &facts, &row).step(1).unwrap().applies() == Match::Yes);
}

#[test]
fn foreground_removal_survives_repeated_wait_and_observed_background_completion() {
    let source = Source::new("x.yml", "run");
    let at = source.whole();
    for (wait_first, observed) in [(true, false), (false, true), (false, false)] {
        let mut facts = Facts::default();
        let writer = script(&at, "writer", true);
        let remover = script(&at, "remove", false);
        let path = FilePath::Workspace("file".into());
        facts.set_effects(
            &writer,
            vec![
                Change::new(at.bind(Effect::WriteFile {
                    path: path.clone(),
                    content: Value::Runtime,
                })),
                Change::new(at.bind(Effect::CreateArtifact(Artifact {
                    name: "build".into(),
                    content: ArtifactContent::Files(vec![path.clone()]),
                }))),
                write(&at, "old"),
            ],
        );
        facts.set_effects(
            &remover,
            vec![
                Change::new(at.bind(Effect::RemoveFile(path.clone()))),
                write(&at, "new"),
            ],
        );
        let mut steps = vec![writer];
        if wait_first {
            steps.push(wait(&at, &["writer"]));
        }
        let removal = steps.len();
        steps.extend([
            remover,
            wait(&at, &["writer"]),
            script(&at, "reader", false),
        ]);
        let w = job(&source, steps);
        let profile = RunnerProfile {
            artifact_files: Some(ArtifactFiles::Server),
            ..Default::default()
        };
        let mut row = Scenario {
            runner: Runner {
                profile: Some(&profile),
                ..Default::default()
            },
            ..Default::default()
        };
        let execution = run(&w, &facts, &row);
        let a = execution.step(0).unwrap().id();
        let b = execution.step(removal).unwrap().id();
        row.attempt_mut(w.jobs[0].key())
            .outcomes
            .insert(a.clone(), outcome(Status::Success));
        if observed {
            row.attempt_mut(w.jobs[0].key())
                .observations
                .insert((a, b), Progress::Finished);
        }
        let execution = run(&w, &facts, &row);
        let reader = execution.step(removal + 2).unwrap();
        let history = reader.filesystem().file(&path);
        assert!(history.changes.len() == 2);
        assert!(history.current() == (wait_first || observed).then_some(Presence::Absent));
        assert!(reader.artifact_list().count() == 1);
        assert!(value(&reader) == Some(EnvValue::Declared(&"old".into())));
        let snapshot = execution.step(removal).unwrap();
        let expected = if wait_first || observed {
            Match::Yes
        } else {
            Match::Maybe
        };
        assert!(snapshot.artifact_list().next().unwrap().1.applies == expected);
    }
}

#[test]
fn parallel_files_are_shared_before_runner_maps_publish() {
    let source = Source::new("x.yml", "parallel");
    let at = source.whole();
    for reverse in [true, false] {
        let writer = script(&at, "writer", false);
        let reader = script(&at, "reader", false);
        let path = FilePath::Workspace("file".into());
        let mut facts = Facts::default();
        facts.set_effects(
            &writer,
            vec![
                Change::new(at.bind(Effect::WriteFile {
                    path: path.clone(),
                    content: Value::Runtime,
                })),
                write(&at, "hidden"),
            ],
        );
        let receipt = FilePath::Workspace("receipt".into());
        facts.set_effects(
            &reader,
            vec![Change::new(at.bind(Effect::WriteFile {
                path: receipt.clone(),
                content: Value::Runtime,
            }))],
        );
        let mut members = vec![writer, reader];
        if reverse {
            members.reverse()
        }
        let group = Step::new(
            at.clone(),
            StepKind::Parallel(ParallelGroup::new(members).unwrap()),
        );
        let w = job(&source, vec![group, script(&at, "later", false)]);
        let mut row = Scenario::default();
        let execution = run(&w, &facts, &row);
        let reader = execution
            .step(0)
            .unwrap()
            .parallel(usize::from(!reverse))
            .unwrap();
        let history = reader.filesystem().file(&path);
        assert!(history.changes.len() == 1 && history.changes[0].1.applies == Match::Maybe);
        assert!(history.current().is_none() && value(&reader).is_none());
        let later = execution.step(1).unwrap();
        assert!(
            later.filesystem().file(&path).current() == Some(Presence::Present(FileKind::Regular))
        );
        assert!(value(&later) == Some(EnvValue::Declared(&"hidden".into())));
        let writer = execution
            .step(0)
            .unwrap()
            .parallel(usize::from(reverse))
            .unwrap()
            .id();
        let reader_id = reader.id();
        row.attempt_mut(w.jobs[0].key())
            .observations
            .insert((writer.clone(), reader_id), Progress::Finished);
        let reader = run(&w, &facts, &row)
            .step(0)
            .unwrap()
            .parallel(usize::from(!reverse))
            .unwrap();
        let producer = reader.execution().timeline().operation(&writer).unwrap();
        assert!(producer.filesystem().file(&receipt).changes.is_empty());
        assert!(reader.completed_before(&writer, &reader.id()));
        assert!(!reader.concurrent().any(|op| op.id() == writer));
        assert!(
            reader.filesystem().file(&path).current() == Some(Presence::Present(FileKind::Regular))
        );
    }
}

#[test]
fn interpolated_wait_retains_each_target_and_repeated_map_publication() {
    let source = Source::new("x.yml", "worker-${{ matrix.os }}");
    let at = source.whole();
    let mut facts = Facts::default();
    let worker = script(&at, "worker-linux", true);
    let sibling = script(&at, "sibling", true);
    let middle = script(&at, "middle", false);
    facts.set_effects(&worker, vec![write(&at, "old")]);
    facts.set_effects(&sibling, vec![]);
    facts.set_effects(&middle, vec![write(&at, "new")]);
    let expression = Expression::read(at.clone(), Read::Matrix("os".into()));
    let template = || {
        at.bind(Text::Template(vec![
            Part::Text("worker-".into()),
            Part::Expression(expression.clone()),
        ]))
    };
    let scalar = Step::new(at.clone(), StepKind::Wait(WaitTargets::One(template())));
    let list = Step::new(
        at.clone(),
        StepKind::Wait(WaitTargets::Many(vec![
            at.bind("sibling".into()),
            template(),
        ])),
    );
    let w = job(
        &source,
        vec![
            worker,
            sibling,
            wait(&at, &["worker-linux"]),
            middle,
            scalar,
            list,
            script(&at, "reader", false),
        ],
    );
    let index = Declarations::from_workflow(&w);
    assert!(index.expression_owners(expression.key()).len() == 2);
    let mut row = Scenario::default();
    let ids = run(&w, &facts, &row);
    let a = ids.step(0).unwrap().id();
    let b = ids.step(1).unwrap().id();
    let job = w.jobs[0].key();
    for id in [a, b] {
        row.attempt_mut(job)
            .outcomes
            .insert(id, outcome(Status::Success));
    }
    let run1 = run(&w, &facts, &row);
    assert!(matches!(
        run1.step(4).unwrap().synchronization(),
        [Target::Template(_)]
    ));
    assert!(matches!(
        run1.step(5).unwrap().synchronization(),
        [Target::Background(_), Target::Template(_)]
    ));
    assert!(run1.step(0).unwrap().publications().map(|(_, m)| m).eq([
        Match::Yes,
        Match::Maybe,
        Match::Maybe
    ]));
    let vars = run1.step(6).unwrap().environment(Phase::Expression);
    assert!(vars.get("VERSION").candidates[0].applies == Match::Maybe);
    let scalar = run1.step(4).unwrap().id();
    let list = run1.step(5).unwrap().id();
    row.attempt_mut(job)
        .targets
        .insert(scalar, vec!["worker-linux".into()]);
    row.attempt_mut(job)
        .targets
        .insert(list, vec!["sibling".into(), "worker-linux".into()]);
    let run2 = run(&w, &facts, &row);
    assert!(matches!(
        run2.step(5).unwrap().synchronization(),
        [Target::Background(_), Target::AlreadySynchronized(_)]
    ));
    assert!(run2.step(0).unwrap().publications().count() == 3);
}

#[test]
fn repeated_wait_cannot_undo_a_requested_cancellation() {
    let file = Source::new("x.yml", "cancel");
    let at = file.whole();
    let w = job(
        &file,
        vec![
            script(&at, "worker", true),
            Step::new(at.clone(), StepKind::Cancel(at.bind("worker".into()))),
            wait(&at, &["worker"]),
        ],
    );
    let facts = Facts::default();
    let mut row = Scenario::default();
    let id = run(&w, &facts, &row).step(0).unwrap().id();
    row.attempt_mut(w.jobs[0].key())
        .outcomes
        .insert(id, outcome(Status::Cancelled));
    let timeline = run(&w, &facts, &row).timeline();
    assert!(timeline.joins().count() == 2);
    assert!(timeline.background_result() == Some(Status::Success));
}

#[test]
fn wait_conclusion_uses_its_own_error_policy() {
    let source = Source::new("x.yml", "wait");
    let at = source.whole();
    for computed in [false, true] {
        let condition = Expression::read(at.clone(), Read::Input("keep".into()));
        let mut barrier = wait(&at, &["bg"]);
        barrier.continue_on_error = Some(at.bind(if computed {
            Setting::Expression(condition.clone())
        } else {
            Setting::Literal(true)
        }));
        let w = job(
            &source,
            vec![
                script(&at, "bg", true),
                barrier,
                script(&at, "later", false),
            ],
        );
        let mut row = Scenario::default();
        let facts = Facts::default();
        let execution = run(&w, &facts, &row);
        let bg = execution.step(0).unwrap().id();
        let wait_id = execution.step(1).unwrap().id();
        let job = w.jobs[0].key();
        row.attempt_mut(job)
            .outcomes
            .insert(bg, outcome(Status::Failure));
        if computed {
            assert!(run(&w, &facts, &row).step(2).unwrap().applies() == Match::Maybe);
            row.attempt_mut(job)
                .conditions
                .insert((wait_id, condition.key()), true);
        }
        let execution = run(&w, &facts, &row);
        assert!(execution.step(1).unwrap().outcome() == Some(Outcome::continued_failure()));
        assert!(execution.step(2).unwrap().applies() == Match::Yes);
    }
}

#[test]
fn skipped_barriers_do_not_join_or_launch_work() {
    let source = Source::new("x.yml", "skipped");
    let at = source.whole();
    let mut facts = Facts::default();
    let bg = script(&at, "bg", true);
    facts.set_effects(&bg, vec![write(&at, "hidden")]);
    let group = ParallelGroup::new(vec![
        script(&at, "left", false),
        script(&at, "right", false),
    ])
    .unwrap();
    let w = job(
        &source,
        vec![
            bg,
            wait(&at, &["bg"]),
            Step::new(at.clone(), StepKind::Cancel(at.bind("bg".into()))),
            Step::new(at.clone(), StepKind::WaitAll(WaitAll::Bare)),
            Step::new(at.clone(), StepKind::Parallel(group)),
            script(&at, "read", false),
        ],
    );
    let mut row = Scenario::default();
    for i in 1..=4 {
        let id = run(&w, &facts, &row).step(i).unwrap().id();
        row.attempt_mut(w.jobs[0].key())
            .outcomes
            .insert(id, Outcome::skipped());
    }
    let execution = run(&w, &facts, &row);
    let read = execution.step(5).unwrap();
    assert!(read.pending().count() == 1);
    assert!(value(&read).is_none());
    assert!(execution.step(4).unwrap().parallel(0).unwrap().applies() == Match::No);
    assert!(
        execution
            .timeline()
            .joins()
            .map(|j| j.publication)
            .collect::<Vec<_>>()
            == [Publication::ImplicitWait]
    );
}

#[test]
fn complementary_releases_preserve_definite_outputs_and_failures() {
    let source = Source::new("x.yml", "wait");
    let at = source.whole();
    let mut facts = Facts::default();
    let bg = script(&at, "bg", true);
    let output = StepOutputRef {
        step: bg.key(),
        name: "x".into(),
    };
    facts.set_effects(
        &bg,
        vec![Change::new(at.bind(Effect::Output(Entry::set("x", "y"))))],
    );
    let target = Expression::read(at.clone(), Read::Input("target".into()));
    let dynamic = Step::new(
        at.clone(),
        StepKind::Wait(WaitTargets::One(at.bind(Text::Expression(target)))),
    );
    let w = job(
        &source,
        vec![
            bg,
            dynamic,
            Step::new(at.clone(), StepKind::WaitAll(WaitAll::Bare)),
            script(&at, "read", false),
        ],
    );
    let mut row = Scenario::default();
    let id = run(&w, &facts, &row).step(0).unwrap().id();
    for (status, expected) in [(Status::Failure, Match::No), (Status::Success, Match::Yes)] {
        row.attempt_mut(w.jobs[0].key())
            .outcomes
            .insert(id.clone(), outcome(status));
        let execution = run(&w, &facts, &row);
        assert!(
            execution.step(2).unwrap().output(&output).unwrap().writes[0].applies == Match::Maybe
        );
        let read = execution.step(3).unwrap();
        assert!(read.applies() == expected);
        assert!(read.output(&output).unwrap().writes[0].applies == Match::Yes);
    }
}

#[test]
fn workspace_javascript_skips_pre_hook() {
    let source = Source::new("x.yml", "local");
    let at = source.whole();
    let action = Arc::new(Action::new(
        Source::local(DocumentKind::ActionManifest, "action.yml", "steps"),
        ActionKind::JavaScript {
            runtime: at.bind(NodeRuntime::Node24),
            main: at.bind("main.js".into()),
            outputs: vec![],
            pre: Some(Hook {
                entrypoint: at.bind("pre.js".into()),
                condition: None,
            }),
            post: None,
        },
    ));
    let invoke = Step::uses(Call::resolved(
        at.bind(ActionRef::Workspace("./setup".into())),
        action,
    ));
    let mut facts = Facts::default();
    facts.set_stage_effects(&invoke, Stage::Pre, vec![write(&at, "invalid")]);
    let w = job(&source, vec![invoke]);
    let row = Scenario::default();
    let execution = run(&w, &facts, &row);
    assert!(execution.timeline().operations().count() == 1);
    assert!(value(&execution.step(0).unwrap()).is_none());
}

#[test]
fn conditional_join_can_handle_failure_before_drain() {
    let source = Source::new("x.yml", "wait");
    let at = source.whole();
    for cancel in [true, false] {
        let target = at.bind(Text::Expression(Expression::read(
            at.clone(),
            Read::Input("target".into()),
        )));
        let barrier = if cancel {
            Step::new(at.clone(), StepKind::Cancel(target))
        } else {
            let mut step = Step::new(at.clone(), StepKind::Wait(WaitTargets::One(target)));
            step.continue_on_error = Some(at.bind(Setting::Literal(true)));
            step
        };
        let w = job(
            &source,
            vec![
                script(&at, "worker", true),
                barrier,
                Step::new(at.clone(), StepKind::WaitAll(WaitAll::Bare)),
                script(&at, "later", false),
            ],
        );
        let mut row = Scenario::default();
        let facts = Facts::default();
        let id = run(&w, &facts, &row).step(0).unwrap().id();
        row.attempt_mut(w.jobs[0].key())
            .outcomes
            .insert(id, outcome(Status::Failure));
        let execution = run(&w, &facts, &row);
        assert!(execution.step(2).unwrap().site().success_on_entry() == Match::Yes);
        assert!(execution.step(3).unwrap().applies() == Match::Maybe);
    }
}
