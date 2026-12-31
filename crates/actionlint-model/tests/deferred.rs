use actionlint_model::*;
use std::sync::Arc;

fn workflow(at: &Span, steps: Vec<Step>) -> Workflow {
    let mut w = Workflow::new(at.source().clone());
    let body = StepJob::new(at.bind(RunsOn::Labels(vec!["linux".into()])), steps);
    w.jobs.push(Job::new(
        at.bind("test".into()),
        JobKind::Steps(Box::new(body)),
    ));
    w
}

fn write(at: &Span, key: &str, value: &str) -> Change {
    Change::new(at.bind(Effect::Environment(Entry::set(key, value))))
}

fn wait(at: &Span) -> Step {
    let target = Expression::read(at.clone(), Read::Input("target".into()));
    Step::new(
        at.clone(),
        StepKind::Wait(WaitTargets::One(at.bind(Text::Expression(target)))),
    )
}

#[test]
fn drain_guarantees_the_dictionary_without_overwriting_intervening_values() {
    let at = Source::new("x.yml", "wait").whole();
    for intervening in [Match::No, Match::Yes, Match::Maybe] {
        let mut writer = Step::run(at.bind("write".into()));
        writer.id = Some(at.bind("worker".into()));
        writer.options_mut().unwrap().background = Some(at.bind(true));
        let mut facts = Facts::default();
        facts.set_effects(&writer, vec![write(&at, "VERSION", "final")]);
        let middle = Step::run(at.bind("middle".into()));
        let mut change = write(&at, "VERSION", "middle");
        change.when = Some(Predicate::Debug(true));
        facts.set_effects(&middle, vec![change]);
        let mut w = workflow(
            &at,
            vec![
                writer,
                wait(&at),
                middle,
                Step::new(at.clone(), StepKind::WaitAll(WaitAll::Bare)),
                Step::run(at.bind("read".into())),
            ],
        );
        w.env = Some(Setting::Literal(vec![
            at.bind(Entry::set("VERSION", "initial")),
        ]));
        let mut row = Scenario {
            debug: match intervening {
                Match::No => Some(false),
                Match::Yes => Some(true),
                Match::Maybe => None,
            },
            ..Default::default()
        };
        let writer = w
            .execution("test", &facts, &row)
            .unwrap()
            .step(0)
            .unwrap()
            .id();
        row.attempt_mut(w.jobs[0].key()).outcomes.insert(
            writer,
            Outcome {
                outcome: Status::Success,
                conclusion: Status::Success,
            },
        );
        let execution = w.execution("test", &facts, &row).unwrap();
        let before = execution
            .step(2)
            .unwrap()
            .environment(Phase::Expression)
            .get("VERSION");
        assert!(before.candidates[0].applies == Match::Maybe);
        assert!(before.candidates[1].value == EnvValue::Declared(&"initial".into()));
        let version = execution
            .step(4)
            .unwrap()
            .environment(Phase::Expression)
            .get("VERSION");
        assert!(version.candidates.len() == if intervening == Match::No { 1 } else { 2 });
        let (possible, fallback) = match intervening {
            Match::No => (None, "final"),
            Match::Yes => (Some("final"), "middle"),
            Match::Maybe => (Some("middle"), "final"),
        };
        let guaranteed = version.candidates.last().unwrap();
        assert!(guaranteed.applies == Match::Yes);
        assert!(guaranteed.value == EnvValue::Declared(&fallback.into()));
        assert!(version.always_set());
        assert!(
            version
                .shadowed
                .iter()
                .any(|e| e.value == EnvValue::Declared(&"initial".into()))
        );
        if let Some(value) = possible {
            assert!(version.candidates[0].applies == Match::Maybe);
            assert!(version.candidates[0].value == EnvValue::Declared(&value.into()));
        }
    }
}

#[test]
fn computed_wait_preserves_first_spelling_and_last_value() {
    let at = Source::new("x.yml", "wait").whole();
    let mut writer = Step::run(at.bind("write".into()));
    writer.id = Some(at.bind("worker".into()));
    writer.options_mut().unwrap().background = Some(at.bind(true));
    let mut facts = Facts::default();
    facts.set_effects(
        &writer,
        vec![write(&at, "A", "old"), write(&at, "a", "final")],
    );
    let w = workflow(
        &at,
        vec![
            writer,
            wait(&at),
            Step::new(at.clone(), StepKind::WaitAll(WaitAll::Bare)),
            Step::run(at.bind("read".into())),
        ],
    );
    let row = Scenario {
        runner: Runner {
            os: Some(Os::Linux),
            ..Default::default()
        },
        ..Default::default()
    };
    let run = w.execution("test", &facts, &row).unwrap();
    for i in [2, 3] {
        let env = run.step(i).unwrap().environment(Phase::Expression);
        let variable = env.get("A");
        assert!(variable.always_set() == (i == 3));
        assert!(env.get("a").candidates.is_empty());
        assert!(variable.candidates.len() == 1);
        assert!(variable.candidates[0].value == EnvValue::Declared(&"final".into()));
        let Origin::Deferred(binding) = &variable.candidates[0].origin else {
            panic!()
        };
        assert!(binding.spellings().len() == 1);
        assert!(binding.spellings()[0].name == "A");
    }
}

#[test]
fn completion_observations_order_parallel_writes_transitively() {
    let at = Source::new("x.yml", "parallel").whole();
    let a = Step::run(at.bind("write".into()));
    let b = Step::run(at.bind("inspect".into()));
    let c = Step::run(at.bind("remove".into()));
    let path = FilePath::Workspace("file".into());
    let mut facts = Facts::default();
    facts.set_effects(
        &a,
        vec![Change::new(at.bind(Effect::WriteFile {
            path: path.clone(),
            content: Value::Runtime,
        }))],
    );
    facts.set_effects(
        &c,
        vec![Change::new(at.bind(Effect::RemoveFile(path.clone())))],
    );
    let w = workflow(
        &at,
        vec![
            Step::new(
                at.clone(),
                StepKind::Parallel(ParallelGroup::new(vec![a, b, c]).unwrap()),
            ),
            Step::run(at.bind("read".into())),
        ],
    );
    let mut row = Scenario::default();
    let group = w.execution("test", &facts, &row).unwrap().step(0).unwrap();
    let [a, b, c] = [0, 1, 2].map(|i| group.parallel(i).unwrap().id());
    row.attempt_mut(w.jobs[0].key()).observations.extend([
        ((a.clone(), b.clone()), Progress::Finished),
        ((b, c.clone()), Progress::Finished),
    ]);
    let run = w.execution("test", &facts, &row).unwrap();
    let observer = run.step(0).unwrap().parallel(2).unwrap();
    assert!(observer.completed_before(&a, &c));
    assert!(!observer.concurrent().any(|op| op.id() == a));
    assert!(run.step(1).unwrap().filesystem().file(&path).current() == Some(Presence::Absent));
}

#[test]
fn queued_child_has_no_visible_file_writes() {
    let at = Source::new("x.yml", "composite").whole();
    let mut child = Step::run(at.bind("write".into()));
    let StepKind::Run { settings, .. } = &mut child.kind else {
        panic!()
    };
    settings.shell = Some(at.bind("bash".into()));
    let path = FilePath::Workspace("file".into());
    let mut facts = Facts::default();
    facts.set_effects(
        &child,
        vec![Change::new(at.bind(Effect::WriteFile {
            path: path.clone(),
            content: Value::Runtime,
        }))],
    );
    let action = Arc::new(Action::new(
        Source::local(DocumentKind::ActionManifest, "action.yml", "steps"),
        ActionKind::Composite {
            steps: CompositeSteps::new(vec![child]).unwrap(),
            outputs: vec![],
        },
    ));
    let mut bg = Step::uses(Call::resolved(
        at.bind(ActionRef::Workspace("./setup".into())),
        action,
    ));
    bg.options_mut().unwrap().background = Some(at.bind(true));
    let w = workflow(&at, vec![bg, Step::run(at.bind("read".into()))]);
    let mut row = Scenario::default();
    let run = w.execution("test", &facts, &row).unwrap();
    let child = run.step(0).unwrap().nested(0).unwrap().id();
    let reader = run.step(1).unwrap().id();
    row.attempt_mut(w.jobs[0].key())
        .observations
        .insert((child, reader), Progress::Queued);
    let read = w.execution("test", &facts, &row).unwrap().step(1).unwrap();
    assert!(read.filesystem().file(&path).changes.is_empty());
}
