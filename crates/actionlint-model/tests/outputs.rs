use actionlint_model::*;

fn workflow(at: &Span, steps: Vec<Step>) -> Workflow {
    let mut workflow = Workflow::new(at.source().clone());
    let body = StepJob::new(at.bind(RunsOn::Labels(vec!["linux".into()])), steps);
    workflow.jobs.push(Job::new(
        at.bind("test".into()),
        JobKind::Steps(Box::new(body)),
    ));
    workflow
}

#[test]
fn opaque_deferred_writes_can_choose_the_first_spelling() {
    let at = Source::new("ci.yml", "write").whole();
    for unknown in [
        Effect::UnknownEnvironment,
        Effect::Environment(Entry::Computed {
            key: Expression::read(at.clone(), Read::Variable("KEY".into())),
            value: "first".into(),
        }),
    ] {
        let mut writer = Step::run(at.bind("write".into()));
        writer.options_mut().unwrap().background = Some(at.bind(true));
        let mut facts = Facts::default();
        facts.set_effects(
            &writer,
            vec![
                Change::new(at.bind(unknown)),
                Change::new(at.bind(Effect::Environment(Entry::set("A", "final")))),
            ],
        );
        let w = workflow(
            &at,
            vec![
                writer,
                Step::new(at.clone(), StepKind::WaitAll(WaitAll::Bare)),
                Step::run(at.bind("read".into())),
            ],
        );
        for os in [Os::Linux, Os::Windows] {
            let scenario = Scenario {
                runner: Runner {
                    os: Some(os),
                    ..Default::default()
                },
                ..Default::default()
            };
            let env = w
                .execution("test", &facts, &scenario)
                .unwrap()
                .step(2)
                .unwrap()
                .environment(Phase::Expression);
            for name in ["a", "A"] {
                let variable = env.get(name);
                assert!(variable.always_set() == (os == Os::Windows));
                assert!(variable.candidates.len() == 1);
                assert!(variable.candidates[0].value == EnvValue::Declared(&"final".into()));
                assert!(variable.shadowed.len() == 1);
                let Origin::Deferred(binding) = &variable.candidates[0].origin else {
                    panic!()
                };
                assert!(binding.opaque_spellings().len() == 1);
                assert!(
                    binding.opaque_spellings()[0].operation()
                        == variable.shadowed[0].origin.operation()
                );
            }
            assert!(env.get("other").candidates.len() == 1);
        }
    }
}

#[test]
fn output_lookup_and_flow_agree_on_the_last_possible_writes() {
    let at = Source::new("ci.yml", "write").whole();
    for (guarded, opaque, conditional) in [
        (true, false, false),
        (false, true, false),
        (false, false, true),
        (false, false, false),
    ] {
        let mut writer = Step::run(at.bind("write".into()));
        writer.id = Some(at.bind("producer".into()));
        if guarded {
            writer.options_mut().unwrap().condition =
                Some(Expression::read(at.clone(), Read::Variable("FLAG".into())));
        }
        let mut facts = Facts::default();
        let first = Change::new(at.bind(Effect::Output(Entry::set("value", "first"))));
        let mut last = Change::new(at.bind(if opaque {
            Effect::UnknownOutputs
        } else {
            Effect::Legacy(LegacyCommand::SetOutput(Entry::set("VALUE", "last")))
        }));
        if conditional {
            last.when = Some(Predicate::Debug(true));
        }
        let first_id = first.operation.key();
        let last_id = last.operation.key();
        facts.set_effects(&writer, vec![first, last]);
        let read = StepOutputRef {
            step: writer.key(),
            name: "value".into(),
        };
        let expr = Expression::read(at.clone(), Read::StepOutput(read.clone()));
        let w = workflow(
            &at,
            vec![writer, Step::run(at.bind(Text::Expression(expr.clone())))],
        );
        if conditional {
            let disabled = Scenario {
                debug: Some(false),
                ..Default::default()
            };
            let run = w.execution("test", &facts, &disabled).unwrap();
            let reader = run.step(1).unwrap();
            let out = reader.output(&read).unwrap();
            assert!(out.writes.len() == 1 && out.writes[0].change.operation.key() == first_id);
            assert!(out.writes[0].applies == Match::Yes);
            let graph = DataFlow::new(&facts, [run.instance()]).unwrap();
            let target = ValueAt::Expression(reader.id(), expr.key());
            let disabled_write = ValueAt::Effect(run.step(0).unwrap().id(), last_id);
            assert!(graph.sources(&target).any(|e| e.delivery==AvailabilityAtRead::Absent && e.source == disabled_write));
            assert!(
                graph
                    .sources(&target)
                    .any(|e| e.delivery == AvailabilityAtRead::Available
                        && e.source == out.writes[0].value_id())
            );
        }
        let row = Scenario::default();
        let run = w.execution("test", &facts, &row).unwrap();
        let reader = run.step(1).unwrap();
        let out = reader.output(&read).unwrap();
        let graph = DataFlow::new(&facts, [run.instance()]).unwrap();
        let target = ValueAt::Expression(reader.id(), expr.key());
        let sources = graph.sources(&target).collect::<Vec<_>>();
        assert!(out.writes.len() == if opaque || conditional { 2 } else { 1 });
        assert!(sources.len() == out.writes.len());
        assert!(out.writes.last().unwrap().change.operation.key() == last_id);
        for (edge, write) in sources.iter().zip(out.writes) {
            assert!(edge.source == write.value_id());
            if guarded || opaque || conditional {
                assert!(edge.delivery == AvailabilityAtRead::Possible);
                assert!(write.applies == Match::Maybe);
            } else {
                assert!(edge.delivery == AvailabilityAtRead::Available);
                assert!(write.applies == Match::Yes);
            }
        }
    }
}

#[test]
fn opaque_deferred_override_preserves_an_established_spelling() {
    let at = Source::new("ci.yml", "write").whole();
    let mut writer = Step::run(at.bind("write".into()));
    writer.options_mut().unwrap().background = Some(at.bind(true));
    let mut facts = Facts::default();
    facts.set_effects(
        &writer,
        vec![
            Change::new(at.bind(Effect::Environment(Entry::set("mode", "first")))),
            Change::new(at.bind(Effect::UnknownEnvironment)),
        ],
    );
    let w = workflow(
        &at,
        vec![
            writer,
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
    let env = w
        .execution("test", &facts, &row)
        .unwrap()
        .step(2)
        .unwrap()
        .environment(Phase::Expression);
    assert!(env.get("MODE").candidates.is_empty());
    let lower = env.get("mode");
    assert!(lower.always_set() && lower.candidates.len() == 2);
    assert!(lower.candidates[0].value == EnvValue::Unknown);
}

#[test]
fn composite_exports_take_precedence_over_unobserved_or_opaque_writes() {
    let source = Source::new("action.yml", "outputs: {x: {value: exported}}");
    let at = source.whole();
    let export = OutputBinding::new("x", at.bind("exported".into()));
    let key = export.binding.key();
    let mut child = Step::run(at.bind("pwd".into()));
    if let StepKind::Run { settings, .. } = &mut child.kind {
        settings.shell = Some(at.bind("bash".into()));
    }
    let action = std::sync::Arc::new(Action::new(
        source,
        ActionKind::Composite {
            steps: CompositeSteps::new(vec![child]).unwrap(),
            outputs: vec![export],
        },
    ));
    let at = Source::new("ci.yml", "steps.producer.outputs.x").whole();
    let mut producer = Step::uses(Call::resolved(
        at.bind(ActionRef::Workspace("./action".into())),
        action,
    ));
    producer.id = Some(at.bind("producer".into()));
    let read = StepOutputRef {
        step: producer.key(),
        name: "x".into(),
    };
    let expr = Expression::read(at.clone(), Read::StepOutput(read.clone()));
    let w = workflow(
        &at,
        vec![producer, Step::run(at.bind(Text::Expression(expr.clone())))],
    );
    let row = Scenario::default();
    let JobKind::Steps(body) = &w.jobs[0].kind else {
        unreachable!()
    };
    for opaque in [false, true] {
        let mut facts = Facts::default();
        if opaque {
            facts.set_effects(
                &body.steps[0],
                vec![Change::new(at.bind(Effect::UnknownOutputs))],
            );
        }
        let execution = w.execution("test", &facts, &row).unwrap();
        let reader = execution.step(1).unwrap();
        let output = reader.output(&read).unwrap();
        assert!(
            matches!(output.declaration,Some(OutputDeclaration::Composite(entry)) if entry.key()==key)
        );
        assert!(output.writes.is_empty() && !output.unobserved);
        let graph = DataFlow::new(&facts, [execution.instance()]).unwrap();
        let node = ValueAt::Expression(reader.id(), expr.key());
        let edges = graph.sources(&node).collect::<Vec<_>>();
        assert!(edges.len() == 1);
        assert!(edges[0].source == ValueAt::ActionBinding(output.producer.id(), key));
    }
}
