use actionlint_model::*;
use std::sync::Arc;

fn job(at: &Span, name: &str, steps: Vec<Step>) -> Job {
    Job::new(
        at.bind(name.into()),
        JobKind::Steps(Box::new(StepJob::new(
            at.bind(RunsOn::Labels(vec!["ubuntu-latest".into()])),
            steps,
        ))),
    )
}
fn input<T>(at: &Span, kind: T) -> Input<T> {
    Input {
        id: at.bind("version".into()),
        description: None,
        kind,
        required: Some(at.bind(true)),
    }
}
fn script(at: &Span, text: Text) -> Step {
    let mut step = Step::run(at.bind(text));
    let StepKind::Run { settings, .. } = &mut step.kind else {
        unreachable!()
    };
    settings.shell = Some(at.bind("bash".into()));
    step
}
fn action(file: Source, facts: &mut Facts) -> Arc<Action> {
    let at = file.whole();
    let version = Expression::read(at.clone(), Read::Input("version".into()));
    let mut echo = script(
        &at,
        Text::Template(vec![
            Part::Text("echo version=".into()),
            Part::Expression(version.clone()),
            Part::Text(" >> $GITHUB_OUTPUT".into()),
        ]),
    );
    echo.id = Some(at.bind("produce".into()));
    let mut command = Command::new(at.clone(), Program::Builtin("echo".into()));
    command.reads.push(Accessed::Expression(version));
    command.redirections.push(Redirection {
        descriptor: 1,
        redirect: Redirect::Append(Stream::RunnerFile(RunnerFile::Output)),
    });
    let id = command.key();
    facts.set_script(
        &echo,
        Stage::Main,
        ScriptFacts {
            commands: vec![command],
            ..Default::default()
        },
    );
    facts.set_effects(
        &echo,
        vec![Change {
            command: Some(id),
            operation: at.bind(Effect::Output(Entry::set("version", Value::Runtime))),
            trust: Trust::Untrusted,
            when: Some(Predicate::CommandSucceeds(id)),
        }],
    );
    let read = Expression::read(
        at.clone(),
        Read::StepOutput(StepOutputRef {
            step: echo.key(),
            name: "version".into(),
        }),
    );
    let mut a = Action::new(
        file,
        ActionKind::Composite {
            steps: CompositeSteps::new(vec![echo]).unwrap(),
            outputs: vec![
                OutputBinding::new("tag", at.bind(Value::Expression(read))),
                OutputBinding::new(
                    "original",
                    at.bind(Value::Expression(Expression::read(
                        at.clone(),
                        Read::Input("version".into()),
                    ))),
                ),
            ],
        },
    );
    a.inputs.push(input(&at, ActionInput::default()));
    Arc::new(a)
}

#[test]
fn reusable_exports_follow_only_the_invocation_that_produced_them() {
    let mut facts = Facts::default();
    let a = action(
        Source::local(
            DocumentKind::ActionManifest,
            "action.yml",
            "echo version=${{ inputs.version }} >> $GITHUB_OUTPUT",
        ),
        &mut facts,
    );
    let mut callee = Workflow::new(Source::local(
        DocumentKind::Workflow,
        "reusable.yml",
        "on: workflow_call",
    ));
    let at = callee.source.whole();
    let mut call = Call::resolved(
        at.bind(ActionRef::SelfRepository("actions/version".into())),
        a,
    );
    call.inputs = Setting::Literal(vec![at.bind(Entry::set(
        "version",
        Value::Expression(Expression::read(at.clone(), Read::Input("version".into()))),
    ))]);
    let mut uses = Step::uses(call);
    uses.id = Some(at.bind("resolve".into()));
    let read = Expression::read(
        at.clone(),
        Read::StepOutput(StepOutputRef {
            step: uses.key(),
            name: "tag".into(),
        }),
    );
    let formatted = Expression::new(
        at.clone(),
        Expr::Call {
            function: Function::Format,
            arguments: vec![
                Expression::new(at.clone(), Expr::Literal(Literal::String("v{0}".into()))),
                read,
            ],
        },
    );
    let original = uses.key();
    let mut build = job(&at, "build", vec![uses]);
    let JobKind::Steps(body) = &mut build.kind else {
        unreachable!()
    };
    body.outputs
        .push(at.bind(Entry::set("label", Value::Expression(formatted.clone()))));
    let output = body.outputs[0].key();
    body.outputs.push(at.bind(Entry::set(
        "original",
        Value::Expression(Expression::read(
            at.clone(),
            Read::StepOutput(StepOutputRef {
                step: original,
                name: "original".into(),
            }),
        )),
    )));
    let build_id = build.key();
    let export = Expression::read(
        at.clone(),
        Read::WorkflowJobOutput(JobOutputRef {
            job: build_id,
            name: "label".into(),
        }),
    );
    assert!(export.read_context() == Some(ContextName::Jobs));
    callee.jobs.push(build);
    callee.triggers.push(at.bind(Trigger::Call(Contract {
        inputs: vec![
            input(&at, InputType::String(None)),
            Input {
                id: at.bind("enabled".into()),
                kind: InputType::Boolean(Some(at.bind(Setting::Literal(true)))),
                required: None,
                description: None,
            },
        ],
        secrets: vec![Secret {
            id: at.bind("key".into()),
            description: None,
            required: Some(at.bind(true)),
        }],
        outputs: vec![
            OutputBinding::new("release", at.bind(Value::Expression(export))),
            OutputBinding::new(
                "original",
                at.bind(Value::Expression(Expression::read(
                    at.clone(),
                    Read::Input("version".into()),
                ))),
            ),
        ],
    })));
    let callee = Arc::new(callee);
    let mut caller = Workflow::new(Source::local(DocumentKind::Workflow, "caller.yml", "jobs:"));
    let root = caller.source.whole();
    let mut consumers = vec![];
    for (name, version, permissions) in [
        ("alpha", "12", Permissions::ReadAll),
        ("beta", "34", Permissions::WriteAll),
    ] {
        let mut call = Call::resolved(
            root.bind(WorkflowRef::SelfRepository("reusable.yml".into())),
            callee.clone(),
        );
        call.inputs.push(root.bind(Entry::set("version", version)));
        let secret = Expression::read(root.clone(), Read::Secret(name.into()));
        let mut invoke = Job::new(
            root.bind(name.into()),
            JobKind::Call {
                workflow: call,
                secrets: Secrets::Pass(vec![
                    root.bind(Entry::set("key", Value::Expression(secret))),
                ]),
            },
        );
        invoke.permissions = Some(root.bind(permissions));
        let read = Expression::read(
            root.clone(),
            Read::JobOutput(JobOutputRef {
                job: invoke.key(),
                name: "release".into(),
            }),
        );
        assert!(read.read_context() == Some(ContextName::Needs));
        consumers.push(read);
        caller.jobs.push(invoke);
    }
    let mut publish = job(
        &root,
        "publish",
        consumers
            .iter()
            .map(|e| script(&root, Text::Expression(e.clone())))
            .collect(),
    );
    for j in &caller.jobs {
        publish.needs.push(root.bind(Need::Job(j.key())))
    }
    caller.jobs.push(publish);
    let mut parent = Scenario {
        event: Some(&Event::new(EventKind::Push)),
        ..Default::default()
    };
    for j in &caller.jobs[..2] {
        let binding = j.output("release").unwrap();
        parent
            .attempt_mut(j.key())
            .exports
            .insert(binding.key(), Export::Published);
    }
    let runs = caller
        .jobs
        .iter()
        .map(|j| caller.instance(j.key(), &parent).unwrap())
        .collect::<Vec<_>>();
    let mut children = [
        runs[0].invocation().unwrap().scenario().unwrap(),
        runs[1].invocation().unwrap().scenario().unwrap(),
    ];
    for child in &mut children {
        child
            .attempt_mut(build_id)
            .exports
            .insert(output, Export::Published);
    }
    let builds = callee.instances(build_id, &children).collect::<Vec<_>>();
    assert!(builds.len() == 2);
    assert_ne!(builds[0].run_id(), builds[1].run_id());
    assert!(builds[0].job().key() == builds[1].job().key());
    let publish = runs[2].execution(&facts).unwrap();
    let graph = DataFlow::new(&facts, runs.iter().chain(&builds).copied()).unwrap();
    for (n, (name, version, access)) in
        [("alpha", "12", Access::Read), ("beta", "34", Access::Write)]
            .into_iter()
            .enumerate()
    {
        let invoke = children[n].caller.unwrap();
        assert!(
            children[n].matches(&Predicate::Input {
                name: "version".into(),
                value: version.into()
            }) == Match::Yes
        );
        assert!(
            children[n].matches(&Predicate::Input {
                name: "enabled".into(),
                value: Value::Boolean(true)
            }) == Match::Yes
        );
        let source = ValueAt::Input(
            runs[n].run_id(),
            invoke.input("version").unwrap().declaration.key(),
        );
        let direct = ValueAt::Binding(
            runs[n].run_id(),
            runs[n].job().output("original").unwrap().key(),
        );
        assert!(graph.trace(&direct).iter().any(|e| e.source == source));
        let via_composite = ValueAt::Binding(
            builds[n].run_id(),
            builds[n].job().output("original").unwrap().key(),
        );
        assert!(
            graph.trace(&via_composite).iter().any(
                |e| matches!(&e.source,ValueAt::ActionInput(id,_) if id.job==builds[n].run_id())
            )
        );
        assert!(invoke.instance().unwrap().run_id() == runs[n].run_id());
        assert!(invoke.input("version").unwrap().supplied_value() == Some(&version.into()));
        assert!(builds[n].permissions(&facts).ceiling(Scope::Contents) == Some(access));
        let SecretSource::Passed(secret) = invoke.secret("key").unwrap().source else {
            panic!()
        };
        assert!(
            matches!(&secret[0].value.value().unwrap().reads().next().unwrap().value,Read::Secret(key) if key==name)
        );
        let consumer = ValueAt::Expression(publish.step(n).unwrap().id(), consumers[n].key());
        let trace = graph.trace(&consumer);
        assert!(
            trace
                .iter()
                .any(|e| e.source == ValueAt::JobExpression(builds[n].run_id(), formatted.key()))
        );
        let effects = trace
            .iter()
            .filter_map(|e| graph.effect(&e.source).map(|c| (e, c)))
            .collect::<Vec<_>>();
        assert!(effects.len() == 1);
        let (edge, effect) = effects[0];
        assert!(edge.delivery == AvailabilityAtRead::Possible);
        assert!(effect.trust == Trust::Untrusted);
        let ValueAt::Effect(ref operation, _) = edge.source else {
            unreachable!()
        };
        assert!(operation.job == builds[n].run_id());
        assert!(
            graph
                .operation(operation)
                .unwrap()
                .step()
                .id
                .as_ref()
                .unwrap()
                .value
                == "produce"
        );
        assert!(
            trace
                .iter()
                .any(|e| matches!(e.source,ValueAt::Input(id,_) if id==runs[n].run_id()))
        );
        let downstream = graph.downstream(&edge.source);
        assert!(downstream.iter().any(|e| e.destination == consumer));
        assert!(!downstream.iter().any(|e|matches!(&e.destination,ValueAt::Expression(op,_) if op==&publish.step(1-n).unwrap().id())));
    }
    assert!(matches!(
        DataFlow::new(&facts, builds),
        Err(FlowError::MissingCaller(_))
    ));
}

#[test]
fn publications_stay_with_their_matrix_rows_and_initiating_runs() {
    let mut workflow = Workflow::new(Source::new("matrix.yml", "outputs:"));
    let at = workflow.source.whole();
    let mut build = job(&at, "build", vec![]);
    let JobKind::Steps(body) = &mut build.kind else {
        unreachable!()
    };
    let binding = at.bind(Entry::set("package", Value::Runtime));
    let output = binding.key();
    body.outputs.push(binding);
    let read = Expression::read(
        at.clone(),
        Read::JobOutput(JobOutputRef {
            job: build.key(),
            name: "package".into(),
        }),
    );
    let reference = read.reads().next().unwrap().key();
    let mut fetch = job(
        &at,
        "fetch",
        vec![script(&at, Text::Expression(read.clone()))],
    );
    fetch.needs.push(at.bind(Need::Job(build.key())));
    let (a, b) = (build.key(), fetch.key());
    workflow.jobs.extend([build, fetch]);
    let facts = Facts::default();
    let mut root = Scenario {
        event: Some(&Event::new(EventKind::Push)),
        ..Default::default()
    };
    let mut rows = vec![];
    let matrix = ["linux", "windows", "macos", "arm", "x86"]
        .map(|v| MatrixRow::from([("platform".into(), v.into())]));
    for (row, status) in matrix.iter().zip([
        Export::Published,
        Export::Published,
        Export::Withheld(Suppression::Masked),
        Export::Withheld(Suppression::Empty),
        Export::Published,
    ]) {
        let mut scenario = Scenario {
            event: root.event,
            root_run: root.root_run,
            matrix: Some(row),
            ..Default::default()
        };
        scenario.attempt_mut(a).exports.insert(output, status);
        rows.push(scenario);
    }
    rows[4].attempt_mut(a).state = JobState::Skipped;
    let pr = Event::new(EventKind::PullRequest);
    for event in [EventKind::Push, EventKind::PullRequest] {
        let mut scenario = Scenario {
            event: Some(if event == EventKind::Push {
                root.event.unwrap()
            } else {
                &pr
            }),
            ..Default::default()
        };
        scenario
            .attempt_mut(a)
            .exports
            .insert(output, Export::Published);
        rows.push(scenario);
    }
    let runs = workflow.instances(a, &rows).collect::<Vec<_>>();
    let consumer = workflow.instance(b, &root).unwrap();
    let destination = ValueAt::Expression(
        consumer.execution(&facts).unwrap().step(0).unwrap().id(),
        read.key(),
    );
    let graph = DataFlow::new(&facts, runs.iter().copied().chain([consumer])).unwrap();
    let statuses = graph
        .sources(&destination)
        .map(|edge| edge.delivery)
        .collect::<Vec<_>>();
    assert!(
        statuses
            == [
                AvailabilityAtRead::Possible,
                AvailabilityAtRead::Possible,
                AvailabilityAtRead::Withheld(Suppression::Masked),
                AvailabilityAtRead::Withheld(Suppression::Empty),
                AvailabilityAtRead::Skipped
            ]
    );
    root.attempt_mut(b)
        .suppliers
        .insert(reference, runs[1].run_id());
    let direct = DataFlow::new(
        &facts,
        runs.iter().copied().chain(workflow.instance(b, &root)),
    )
    .unwrap();
    let mut declarations = Declarations::from_workflow(&workflow);
    let target = ReadTarget::JobOutput(JobOutputRef {
        job: a,
        name: "package".into(),
    });
    declarations.link(read.key(), target.clone(), None).unwrap();
    declarations.link(read.key(), target, None).unwrap();
    let graph = DataFlow::with_declarations(
        &facts,
        runs.iter().copied().chain(workflow.instance(b, &root)),
        declarations,
    )
    .unwrap();
    for candidate in [&direct, &graph] {
        let selected = candidate.sources(&destination).collect::<Vec<_>>();
        assert!(selected.len() == 1);
        assert!(selected[0].source == ValueAt::Binding(runs[1].run_id(), output));
        assert!(selected[0].delivery == AvailabilityAtRead::Available);
    }
    for idx in [2, 3, 4, 5, 6] {
        root.attempt_mut(b)
            .suppliers
            .insert(reference, runs[idx].run_id());
        assert!(matches!(
            DataFlow::new(
                &facts,
                runs.iter().copied().chain(workflow.instance(b, &root))
            ),
            Err(FlowError::InvalidSupplier(..))
        ));
    }
}

#[test]
fn workspace_resolution_changes_execution_including_hooks_and_detects_cycles() {
    let mut workflow = Workflow::new(Source::new("ci.yml", "uses: ./setup"));
    let at = workflow.source.whole();
    let local = || Step::uses(Call::new(at.bind(ActionRef::Workspace("./setup".into()))));
    let mut facts = Facts::default();
    let source = |commit: &str| {
        Source::from_file(
            File {
                kind: DocumentKind::ActionManifest,
                path: "setup/action.yml".into(),
                origin: FileOrigin::Checkout(Arc::new(Revision {
                    repository: RepositoryRef::new(
                        "owner",
                        "repo",
                        "",
                        RevisionRequest::DefaultBranch,
                    )
                    .repository,
                    commit: Commit(commit.into()),
                })),
            },
            "runs:",
        )
    };
    let first = action(source("aa"), &mut facts);
    let file = source("bb");
    let span = file.whole();
    let docker = Arc::new(Action::new(
        file,
        ActionKind::Docker {
            image: span.bind(DockerImage::Dockerfile("Dockerfile".into())),
            entrypoint: None,
            args: vec![],
            env: vec![span.bind(Entry::set("IMAGE", "bb"))],
            pre: None,
            post: Some(Hook {
                entrypoint: span.bind("cleanup".into()),
                condition: None,
            }),
            outputs: vec![],
        },
    ));
    workflow.jobs.push(job(&at, "run", vec![local()]));
    let j = workflow.jobs[0].key();
    let mut rows = [
        Scenario::default(),
        Scenario::default(),
        Scenario::default(),
    ];
    let recursive = Arc::new(Action::new(
        source("cc"),
        ActionKind::Composite {
            steps: CompositeSteps::new(vec![local()]).unwrap(),
            outputs: vec![],
        },
    ));
    for (row, target) in rows
        .iter_mut()
        .zip([first.clone(), docker.clone(), recursive.clone()])
    {
        let id = workflow
            .execution("run", &facts, row)
            .unwrap()
            .step(0)
            .unwrap()
            .id();
        row.attempt_mut(j)
            .actions
            .insert(id, Resolution::Resolved(target));
    }
    let nested = workflow
        .execution("run", &facts, &rows[2])
        .unwrap()
        .step(0)
        .unwrap()
        .nested(0)
        .unwrap()
        .id();
    rows[2]
        .attempt_mut(j)
        .actions
        .insert(nested, Resolution::Resolved(recursive));
    let [a, b, c] = rows.each_ref().map(|row| {
        workflow
            .execution("run", &facts, row)
            .unwrap()
            .step(0)
            .unwrap()
    });
    assert!(a.nested(0).unwrap().commands().count() == 1);
    assert!(b.nested(0).is_none());
    assert!(matches!(b.process().host, ProcessHost::DockerAction(_)));
    assert!(
        b.execution()
            .timeline()
            .operations()
            .any(|op| op.site().stage == Stage::Post)
    );
    assert!(
        !b.environment(Phase::Process)
            .get("IMAGE")
            .candidates
            .is_empty()
    );
    assert!(matches!(
        c.nested(0).unwrap().site().action_selection(),
        Some(ActionSelection::Recursive(_))
    ));
    assert!(c.execution().timeline().operations().count() == 2);
    let graph = DataFlow::new(&facts, workflow.instances(j, &rows)).unwrap();
    assert!(graph.action_callers(first.key()).next().unwrap().id() == a.id());
    assert!(graph.action_callers(docker.key()).count() == 1);
    assert!(graph.declarations().document(first.source.key()).is_some());
    assert!(graph.declarations().document(docker.source.key()).is_some());
}

#[test]
fn pending_and_skipped_writes_keep_the_command_identity() {
    let mut w = Workflow::new(Source::new("bg.yml", "run: echo"));
    let at = w.source.whole();
    let mut producer = script(&at, "echo value=1 >> $GITHUB_OUTPUT".into());
    producer.id = Some(at.bind("producer".into()));
    producer.options_mut().unwrap().background = Some(at.bind(true));
    let mut facts = Facts::default();
    facts.set_effects(
        &producer,
        vec![Change::new(
            at.bind(Effect::Output(Entry::set("value", "1"))),
        )],
    );
    let expr = Expression::read(
        at.clone(),
        Read::StepOutput(StepOutputRef {
            step: producer.key(),
            name: "value".into(),
        }),
    );
    w.jobs.push(job(
        &at,
        "demo",
        vec![
            producer,
            script(&at, Text::Expression(expr.clone())),
            Step::new(at.clone(), StepKind::WaitAll(WaitAll::True)),
            script(&at, Text::Expression(expr.clone())),
        ],
    ));
    let mut row = Scenario::default();
    let execution = w.execution("demo", &facts, &row).unwrap();
    let id = execution.step(0).unwrap().id();
    let before = ValueAt::Expression(execution.step(1).unwrap().id(), expr.key());
    let after = ValueAt::Expression(execution.step(3).unwrap().id(), expr.key());
    let graph = DataFlow::new(&facts, [execution.instance()]).unwrap();
    assert!(graph.sources(&before).next().unwrap().delivery == AvailabilityAtRead::Pending);
    assert!(graph.sources(&after).next().unwrap().delivery == AvailabilityAtRead::Available);
    row.attempt_mut(w.jobs[0].key())
        .outcomes
        .insert(id.clone(), Outcome::skipped());
    let graph = DataFlow::new(&facts, w.instance(w.jobs[0].key(), &row)).unwrap();
    let edge = graph.sources(&after).next().unwrap();
    assert!(edge.delivery == AvailabilityAtRead::Skipped);
    assert!(matches!(&edge.source,ValueAt::Effect(op,_) if *op==id));
}

fn indexed(at: &Span, context: ContextName) -> Expression {
    let base = Expression::new(
        at.clone(),
        Expr::Index {
            base: Expression::read(at.clone(), Read::Context(context)),
            index: Expression::read(
                at.clone(),
                if context == ContextName::Jobs {
                    Read::Variable("JOB".into())
                } else {
                    Read::Matrix("id".into())
                },
            ),
        },
    );
    ["outputs", "version"].into_iter().fold(base, |base, name| {
        Expression::new(
            at.clone(),
            Expr::Property {
                base,
                name: at.bind(name.into()),
            },
        )
    })
}
fn evaluation(expr: &Expression, site: EvaluationSite) -> Evaluation {
    Evaluation {
        expression: expr.clone(),
        site,
        evaluator: Evaluator::Runner,
        alternatives: ["linux", "windows"]
            .into_iter()
            .map(|name| Alternative {
                when: Some(Predicate::Matrix {
                    key: "id".into(),
                    value: name.into(),
                }),
                result: ExpressionResult::Known(KnownValue::Literal(Literal::String(name.into()))),
                sources: vec![ValueSource::Expression(expr.key())],
            })
            .collect(),
    }
}

#[test]
fn dynamic_targets_and_evaluations_survive_nested_script_calls() {
    let mut workflow = Workflow::new(Source::new("ci.yml", "jobs:"));
    let at = workflow.source.whole();
    let mut facts = Facts::default();
    let mut producers = vec![];
    for name in ["linux", "windows"] {
        let mut step = script(&at, "echo version=1 >> $GITHUB_OUTPUT".into());
        step.id = Some(at.bind(name.into()));
        facts.set_effects(
            &step,
            vec![Change::new(
                at.bind(Effect::Output(Entry::set("version", name))),
            )],
        );
        producers.push(step);
    }
    let ids = [producers[0].key(), producers[1].key()];
    let select = indexed(&at, ContextName::Steps);
    let root = Expression::new(
        at.clone(),
        Expr::Call {
            function: Function::Format,
            arguments: vec![
                Expression::new(at.clone(), Expr::Literal(Literal::String("v{0}".into()))),
                select.clone(),
            ],
        },
    );
    producers.push(script(&at, Text::Expression(root.clone())));
    let mut build = job(&at, "build", producers);
    let id = build.key();
    let JobKind::Steps(body) = &mut build.kind else {
        unreachable!()
    };
    let binding = at.bind(Entry::set("version", "1"));
    let output = binding.key();
    body.outputs.push(binding);
    let needs = indexed(&at, ContextName::Needs);
    let mut test = job(
        &at,
        "test",
        vec![script(&at, Text::Expression(needs.clone()))],
    );
    test.needs.push(at.bind(Need::Job(id)));
    let test_id = test.key();
    workflow.jobs.extend([build, test]);
    let row = MatrixRow::from([("id".into(), "linux".into())]);
    let mut scenario = Scenario {
        matrix: Some(&row),
        ..Default::default()
    };
    let op = workflow
        .execution("build", &facts, &scenario)
        .unwrap()
        .step(2)
        .unwrap()
        .id();
    let observations = &mut scenario.attempt_mut(id).evaluations;
    observations.record_operation(op.clone(), evaluation(&root, EvaluationSite::Script));
    observations.record_job(evaluation(&select, EvaluationSite::JobOutput));
    let runs = [id, test_id].map(|j| workflow.instance(j, &scenario).unwrap());
    let mut declarations = Declarations::from_workflow(&workflow);
    for (step, os) in ids.into_iter().zip(["linux", "windows"]) {
        declarations
            .link(
                select.key(),
                ReadTarget::StepOutput(StepOutputRef {
                    step,
                    name: "version".into(),
                }),
                Some(Predicate::Matrix {
                    key: "id".into(),
                    value: os.into(),
                }),
            )
            .unwrap();
    }
    let target = JobOutputRef {
        job: id,
        name: "version".into(),
    };
    assert!(
        declarations.link(
            needs.key(),
            ReadTarget::WorkflowJobOutput(target.clone()),
            None
        ) == Err(LinkError::WrongContext)
    );
    declarations
        .link(needs.key(), ReadTarget::JobOutput(target), None)
        .unwrap();
    let graph = DataFlow::with_declarations(&facts, runs, declarations).unwrap();
    let trace = graph.trace(&ValueAt::Expression(op.clone(), root.key()));
    assert!(
        trace
            .iter()
            .any(|e| matches!(&e.source,ValueAt::Effect(site,_) if site.step==ids[0]))
    );
    assert!(
        !trace
            .iter()
            .any(|e| matches!(&e.source,ValueAt::Effect(site,_) if site.step==ids[1]))
    );
    let consumer = runs[1].execution(&facts).unwrap().step(0).unwrap();
    assert!(
        graph
            .trace(&ValueAt::Expression(consumer.id(), needs.key()))
            .iter()
            .any(|e| e.source == ValueAt::Binding(runs[0].run_id(), output))
    );
    let view = graph
        .operation(&op)
        .unwrap()
        .evaluation(root.key(), EvaluationSite::Script)
        .unwrap();
    assert!(view.alternatives.len() == 1);
    assert!(
        matches!(&view.alternatives[0].0.result,ExpressionResult::Known(KnownValue::Literal(Literal::String(v))) if v=="linux")
    );
    assert!(
        runs[0]
            .evaluation(select.key(), EvaluationSite::JobOutput)
            .unwrap()
            .alternatives
            .len()
            == 1
    );
    assert!(
        consumer
            .evaluation(root.key(), EvaluationSite::Script)
            .is_none()
    );
    assert!(
        runs[1]
            .evaluation(select.key(), EvaluationSite::JobOutput)
            .is_none()
    );
}

#[test]
fn composite_arguments_override_workflow_inputs_and_default_only_in_absence() {
    let mut w = Workflow::new(Source::new("ci.yml", "inputs:"));
    let at = w.source.whole();
    let output = Expression::read(at.clone(), Read::Input("version".into()));
    let mut a = Action::new(
        Source::new("action.yml", "steps:"),
        ActionKind::Composite {
            steps: CompositeSteps::new(vec![script(&at, "echo ok".into())]).unwrap(),
            outputs: vec![OutputBinding::new(
                "result",
                at.bind(Value::Expression(output.clone())),
            )],
        },
    );
    a.inputs.push(input(
        &at,
        ActionInput {
            default: Some(at.bind("default".into())),
            ..Default::default()
        },
    ));
    let a = Arc::new(a);
    let calls = [
        Some(Entry::set("version", "local")),
        None,
        Some(Entry::Insert(Expression::read(
            at.clone(),
            Read::Context(ContextName::Vars),
        ))),
    ]
    .map(|arg| {
        let mut call = Call::resolved(at.bind(ActionRef::Workspace("./a".into())), a.clone());
        if let Some(entry) = arg {
            call.inputs = Setting::Literal(vec![at.bind(entry)])
        }
        Step::uses(call)
    });
    w.jobs.push(job(&at, "demo", calls.into()));
    let mut row = Scenario {
        inputs: [("version".into(), "outer".into())].into(),
        ..Default::default()
    };
    let mut facts = Facts::default();
    let wrapper = w
        .execution("demo", &facts, &row)
        .unwrap()
        .step(0)
        .unwrap()
        .id();
    row.attempt_mut(w.jobs[0].key())
        .evaluations
        .record_operation(
            wrapper,
            input_evaluation(&output, EvaluationSite::ActionOutput),
        );
    let destination = ValueAt::Expression(
        w.execution("demo", &facts, &row)
            .unwrap()
            .step(0)
            .unwrap()
            .id(),
        output.key(),
    );
    let event = ValueAt::EventField(row.id(), vec!["ref".into()]);
    facts.provenance.connect(
        event.clone(),
        destination.clone(),
        Some(Predicate::Input {
            name: "version".into(),
            value: "local".into(),
        }),
    );
    let graph = DataFlow::new(&facts, [w.instance(w.jobs[0].key(), &row).unwrap()]).unwrap();
    assert!(
        graph
            .sources(&destination)
            .any(|e| e.source == event && e.delivery == AvailabilityAtRead::Available)
    );
    let execution = w.execution("demo", &facts, &row).unwrap();
    let wrapper = execution.step(0).unwrap();
    assert_local(
        wrapper
            .evaluation(output.key(), EvaluationSite::ActionOutput)
            .unwrap(),
    );
    for (i, name, expected) in [
        (0, "local", Match::Yes),
        (0, "outer", Match::No),
        (1, "default", Match::Yes),
        (2, "default", Match::Maybe),
    ] {
        let step = execution.step(i).unwrap().nested(0).unwrap();
        assert!(
            row.matches_at(
                &Predicate::Input {
                    name: "version".into(),
                    value: name.into()
                },
                step.site()
            ) == expected
        );
    }
}

#[test]
fn post_hook_transfers_require_both_commands_and_selected_provenance() {
    let mut w = Workflow::new(Source::new("ci.yml", "uses: ./setup"));
    let at = w.source.whole();
    let action = Arc::new(Action::new(
        Source::new("action.yml", "runs:"),
        ActionKind::JavaScript {
            runtime: at.bind(NodeRuntime::Node24),
            main: at.bind("index.js".into()),
            outputs: vec![],
            pre: None,
            post: Some(Hook {
                condition: None,
                entrypoint: at.bind("post.js".into()),
            }),
        },
    ));
    let step = Step::uses(Call::new(at.bind(ActionRef::Workspace("./setup".into()))));
    let mut facts = Facts::default();
    let ids = [0, 1, 2].map(|n| {
        let mut command = Command::new(at.clone(), Program::Builtin(format!("command{n}")));
        if n == 1 {
            command.when = Some(Predicate::Debug(true));
        }
        command
    });
    let [first, middle, last] = ids.each_ref().map(Command::key);
    facts.set_script(
        &step,
        Stage::Post,
        ScriptFacts {
            commands: ids.into(),
            flow: vec![
                ControlFlow {
                    from: first,
                    to: middle,
                    transfer: Transfer::Pipe,
                },
                ControlFlow {
                    from: middle,
                    to: last,
                    transfer: Transfer::Substitution,
                },
            ],
            ..Default::default()
        },
    );
    w.jobs.push(job(&at, "demo", vec![step]));
    let id = w.jobs[0].key();
    let mut row = Scenario {
        debug: Some(false),
        ..Default::default()
    };
    let site = w
        .execution("demo", &facts, &row)
        .unwrap()
        .step(0)
        .unwrap()
        .id();
    row.attempt_mut(id)
        .actions
        .insert(site, Resolution::Resolved(action));
    let root = w.instance(id, &row).unwrap();
    let post = root
        .execution(&facts)
        .unwrap()
        .timeline()
        .operations()
        .last()
        .unwrap()
        .id();
    let command = |command| {
        ValueAt::Command(CommandRunId {
            operation: post.clone(),
            command,
        })
    };
    let other = Scenario::default();
    let foreign = ValueAt::EventField(other.id(), vec!["ref".into()]);
    let local = ValueAt::EventField(row.id(), vec!["ref".into()]);
    facts
        .provenance
        .connect(foreign.clone(), command(first), None);
    facts
        .provenance
        .connect(local.clone(), command(first), None);
    facts
        .provenance
        .connect(command(first), foreign.clone(), None);
    let graph = DataFlow::new(&facts, [root]).unwrap();
    assert!(graph.consumers(&foreign).count() == 0);
    assert!(graph.sources(&foreign).count() == 0);
    assert!(graph.consumers(&local).count() == 1);
    for id in [middle, last] {
        let links = graph
            .sources(&command(id))
            .map(|edge| edge.delivery)
            .collect::<Vec<_>>();
        assert!(links == [AvailabilityAtRead::Skipped]);
    }
}

#[test]
fn dynamic_jobs_export_uses_selected_workflow_revision() {
    let mut parent = Workflow::new(Source::new("caller.yml", "jobs:"));
    let mut child = Workflow::new(Source::new("called.yml", "on: workflow_call"));
    let at = child.source.whole();
    let mut build = job(&at, "build", vec![]);
    let JobKind::Steps(body) = &mut build.kind else {
        unreachable!()
    };
    let output = at.bind(Entry::set("version", "17"));
    let binding = output.key();
    body.outputs.push(output);
    let id = build.key();
    child.jobs.push(build);
    let select = indexed(&at, ContextName::Jobs);
    child.triggers.push(at.bind(Trigger::Call(Contract {
        inputs: vec![input(&at, InputType::String(None))],
        secrets: vec![],
        outputs: vec![OutputBinding::new(
            "tag",
            at.bind(Value::Expression(select.clone())),
        )],
    })));
    let child = Arc::new(child);
    let at = parent.source.whole();
    let mut invocation =
        Call::<Workflow>::new(at.bind(WorkflowRef::SelfRepository("called.yml".into())));
    invocation
        .inputs
        .push(at.bind(Entry::set("version", "local")));
    let job = Job::new(
        at.bind("invoke".into()),
        JobKind::Call {
            workflow: invocation,
            secrets: Secrets::Pass(vec![]),
        },
    );
    let invoke = job.key();
    parent.jobs.push(job);
    let mut row = Scenario::default();
    row.inputs.insert("version".into(), "outer".into());
    row.attempt_mut(invoke)
        .evaluations
        .record_job(input_evaluation(&select, EvaluationSite::WorkflowOutput));
    row.attempt_mut(invoke).workflow = Some(Resolution::Resolved(child.clone()));
    let call = parent.instance(invoke, &row).unwrap();
    assert_local(
        call.evaluation(select.key(), EvaluationSite::WorkflowOutput)
            .unwrap(),
    );
    let inner = call.invocation().unwrap().scenario().unwrap();
    let run = child.instance(id, &inner).unwrap();
    let mut decl = Declarations::from_workflow(&child);
    decl.link(
        select.key(),
        ReadTarget::WorkflowJobOutput(JobOutputRef {
            job: id,
            name: "version".into(),
        }),
        Some(Predicate::All(vec![
            Predicate::Debug(false),
            Predicate::Input {
                name: "version".into(),
                value: "local".into(),
            },
        ])),
    )
    .unwrap();
    let mut facts = Facts::default();
    let destination = ValueAt::JobExpression(call.run_id(), select.key());
    let event = ValueAt::EventField(row.id(), vec!["ref".into()]);
    facts.provenance.connect(
        event.clone(),
        destination.clone(),
        Some(Predicate::Input {
            name: "version".into(),
            value: "local".into(),
        }),
    );
    let graph = DataFlow::with_declarations(&facts, [call, run], decl).unwrap();
    assert!(
        graph
            .sources(&destination)
            .any(|e| e.source == event && e.delivery == AvailabilityAtRead::Available)
    );
    assert!(graph.workflow_callers(child.key()).next().unwrap().run_id() == call.run_id());
    let output = ValueAt::Binding(run.run_id(), binding);
    assert!(graph.consumers(&output).any(|e| e.destination
        == ValueAt::JobExpression(call.run_id(), select.key())
        && e.delivery == AvailabilityAtRead::Possible));
}

#[test]
fn misspelled_function_preserves_argument_reads_and_their_producers() {
    let source = Source::new("ci.yml", "formt(steps.build.outputs.version)");
    let at = source.whole();
    let mut producer = script(&at, "echo version=1 >> $GITHUB_OUTPUT".into());
    producer.id = Some(at.bind("build".into()));
    let mut facts = Facts::default();
    facts.set_effects(
        &producer,
        vec![Change::new(
            at.bind(Effect::Output(Entry::set("version", "1"))),
        )],
    );
    let read = Expression::read(
        source.span(6..source.size() - 1).unwrap(),
        Read::StepOutput(StepOutputRef {
            step: producer.key(),
            name: "version".into(),
        }),
    );
    let call = Expression::new(
        at.clone(),
        Expr::UnresolvedCall {
            name: source.span(0..5).unwrap().bind("formt".into()),
            arguments: vec![read.clone()],
        },
    );
    let Expr::UnresolvedCall { name, .. } = call.node() else {
        unreachable!()
    };
    assert!(name.span.text() == "formt");
    assert!(
        call.walk()
            .map(Expression::key)
            .eq([call.key(), read.key()])
    );
    assert!(call.reads().next().unwrap().key() == read.reads().next().unwrap().key());
    let mut workflow = Workflow::new(source);
    let consumer = script(&at, Text::Expression(call.clone()));
    workflow
        .jobs
        .push(job(&at, "check", vec![producer, consumer]));
    let row = Scenario::default();
    let run = workflow.execution("check", &facts, &row).unwrap();
    let output = run.step(0).unwrap().effects().next().unwrap().value_id();
    let target = ValueAt::Expression(run.step(1).unwrap().id(), call.key());
    let graph = DataFlow::new(&facts, [run.instance()]).unwrap();
    assert!(graph.sources(&target).next().unwrap().delivery == AvailabilityAtRead::Possible);
    assert!(graph.trace(&target).iter().any(|e| e.source == output));
}

fn input_evaluation(expr: &Expression, site: EvaluationSite) -> Evaluation {
    Evaluation {
        expression: expr.clone(),
        site,
        evaluator: Evaluator::Runner,
        alternatives: ["local", "outer"]
            .into_iter()
            .map(|name| Alternative {
                when: Some(Predicate::Input {
                    name: "version".into(),
                    value: name.into(),
                }),
                result: ExpressionResult::Known(KnownValue::Literal(Literal::String(name.into()))),
                sources: vec![],
            })
            .collect(),
    }
}
fn assert_local(view: EvaluationView<'_>) {
    assert!(view.alternatives.len() == 1);
    assert!(
        matches!(&view.alternatives[0].0.result,ExpressionResult::Known(KnownValue::Literal(Literal::String(s))) if s=="local"),
        "{view:?}"
    );
}

#[test]
fn indexed_supplier_filters_only_the_selected_run_and_validates_it() {
    let mut w = Workflow::new(Source::new("ci.yml", "jobs:"));
    let at = w.source.whole();
    let mut build = job(&at, "build", vec![]);
    let JobKind::Steps(body) = &mut build.kind else {
        unreachable!()
    };
    let binding = at.bind(Entry::set("version", "17"));
    let output = binding.key();
    body.outputs.push(binding);
    let read = indexed(&at, ContextName::Needs);
    let reference = read.reads().next().unwrap().key();
    let mut consume = job(
        &at,
        "consume",
        vec![script(&at, Text::Expression(read.clone()))],
    );
    let (a, b) = (build.key(), consume.key());
    consume.needs.push(at.bind(Need::Job(a)));
    w.jobs.extend([build, consume]);
    let facts = Facts::default();
    let mut row = Scenario::default();
    let rows = [
        Export::Published,
        Export::Published,
        Export::Withheld(Suppression::Masked),
    ]
    .map(|status| {
        let mut r = Scenario {
            root_run: row.root_run,
            ..Default::default()
        };
        r.attempt_mut(a).exports.insert(output, status);
        r
    });
    let runs = w.instances(a, &rows).collect::<Vec<_>>();
    for (i, selected) in runs.iter().enumerate() {
        row.attempt_mut(b)
            .suppliers
            .insert(reference, selected.run_id());
        let mut decl = Declarations::from_workflow(&w);
        decl.link(
            read.key(),
            ReadTarget::JobOutput(JobOutputRef {
                job: a,
                name: "version".into(),
            }),
            Some(Predicate::Job(b)),
        )
        .unwrap();
        let consumer = w.instance(b, &row).unwrap();
        let graph =
            DataFlow::with_declarations(&facts, runs.iter().copied().chain([consumer]), decl);
        if i == 2 {
            assert!(matches!(graph, Err(FlowError::InvalidSupplier(..))));
            continue;
        }
        let graph = graph.unwrap();
        let op = consumer.execution(&facts).unwrap().step(0).unwrap().id();
        let destination = ValueAt::Expression(op, read.key());
        let sources = graph
            .sources(&destination)
            .filter(|e| matches!(&e.source, ValueAt::Binding(..)))
            .map(|e| (e.source.clone(), e.delivery))
            .collect::<Vec<_>>();
        assert!(
            sources
                == [(
                    ValueAt::Binding(selected.run_id(), output),
                    AvailabilityAtRead::Available
                )]
        );
    }
    let foreign = Scenario::default();
    let supplier = w.instance(a, &foreign).unwrap().run_id();
    row.attempt_mut(b).suppliers.insert(reference, supplier);
    let mut decl = Declarations::from_workflow(&w);
    decl.link(
        read.key(),
        ReadTarget::JobOutput(JobOutputRef {
            job: a,
            name: "version".into(),
        }),
        Some(Predicate::Job(a)),
    )
    .unwrap();
    let graph = DataFlow::with_declarations(&facts, [w.instance(b, &row).unwrap()], decl);
    assert!(matches!(graph,Err(FlowError::InvalidSupplier(r,id)) if r==reference && id==supplier));
}

#[test]
fn workflow_callers_exclude_attempts_that_cannot_start() {
    let mut parent = Workflow::new(Source::new("ci.yml", "jobs:"));
    let at = parent.source.whole();
    let mut child = Workflow::new(Source::new("child.yml", "on: workflow_call"));
    child.triggers.push(at.bind(Trigger::Call(Contract {
        inputs: vec![],
        secrets: vec![],
        outputs: vec![],
    })));
    let child = Arc::new(child);
    parent.jobs.push(Job::new(
        at.bind("call".into()),
        JobKind::Call {
            workflow: Call::resolved(
                at.bind(WorkflowRef::SelfRepository("child.yml".into())),
                child.clone(),
            ),
            secrets: Secrets::Pass(vec![]),
        },
    ));
    let id = parent.jobs[0].key();
    let rows = [
        JobState::Skipped,
        JobState::FailedBeforeStart,
        JobState::CancelledInQueue(Cancellation::Requested),
        JobState::Running,
    ]
    .map(|state| {
        let mut row = Scenario::default();
        row.attempt_mut(id).state = state;
        row
    });
    let facts = Facts::default();
    let graph = DataFlow::new(&facts, parent.instances(id, &rows)).unwrap();
    assert!(graph.declarations().workflow_callers(child.key()).len() == 1);
    let calls = graph
        .workflow_callers(child.key())
        .map(JobInstance::state)
        .collect::<Vec<_>>();
    assert!(calls == [JobState::Running]);
}

#[test]
fn explicit_provenance_preserves_unobserved_secret_delivery() {
    let mut w = Workflow::new(Source::new("ci.yml", "on: workflow_call"));
    let at = w.source.whole();
    let secret = Secret {
        id: at.bind("key".into()),
        description: None,
        required: None,
    };
    let id = secret.key();
    w.triggers.push(at.bind(Trigger::Call(Contract {
        inputs: vec![],
        secrets: vec![secret],
        outputs: vec![],
    })));
    let expression = Expression::read(at.clone(), Read::Context(ContextName::Secrets));
    w.jobs.push(job(
        &at,
        "build",
        vec![script(&at, Text::Expression(expression.clone()))],
    ));
    let row = Scenario::default();
    let mut facts = Facts::default();
    let run = w.instance(w.jobs[0].key(), &row).unwrap();
    let dest = ValueAt::Expression(
        run.execution(&facts).unwrap().step(0).unwrap().id(),
        expression.key(),
    );
    facts.provenance.connect(
        ValueAt::SecretDeclaration(run.run_id(), id),
        dest.clone(),
        None,
    );
    let graph = DataFlow::new(&facts, [run]).unwrap();
    assert!(graph.sources(&dest).next().unwrap().delivery == AvailabilityAtRead::Unobserved);
}
