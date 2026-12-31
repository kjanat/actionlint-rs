use actionlint_model::*;
use std::sync::Arc;

fn job(at: &Span, steps: Vec<Step>) -> Job {
    let body = StepJob::new(at.bind(RunsOn::Labels(vec!["linux".into()])), steps);
    Job::new(at.bind("check".into()), JobKind::Steps(Box::new(body)))
}

#[test]
fn rejected_children_return_the_untouched_sequence() {
    let source = Source::new(
        "action.yml",
        "steps: [{ uses: ./x }, { wait-all: }, { uses: ./y }]",
    );
    let at = source.whole();
    let action = |s: &str| Step::uses(Call::new(at.bind(ActionRef::Workspace(s.into()))));
    let children = vec![
        action("x"),
        Step::new(at.clone(), StepKind::WaitAll(WaitAll::Bare)),
        action("y"),
    ];
    let ids = children.iter().map(Step::key).collect::<Vec<_>>();
    let invalid = CompositeSteps::new(children).unwrap_err();
    assert!(invalid.index == 1);
    let invalid = ParallelGroup::new(invalid.steps).unwrap_err();
    assert!(invalid.index == 1);
    assert!(invalid.steps.iter().map(Step::key).eq(ids));
}

#[test]
fn typed_strategy_and_environment_preserve_insertions() {
    let file = Source::new("ci.yml", "env: ${{ vars.ALL }}");
    let at = file.whole();
    let mut workflow = Workflow::new(file);
    let expr = Expression::read(at.clone(), Read::Variable("ALL".into()));
    workflow.env = Some(Setting::Expression(expr.clone()));
    let mut check = job(&at, vec![Step::run(at.bind("pwd".into()))]);
    let row = at.bind(Entry::set("os", Value::Array(vec!["ubuntu".into()])));
    let fields = vec![
        at.bind(StrategyField::MaxParallel(Setting::Literal(2.5))),
        at.bind(StrategyField::Insert(Setting::Literal(Strategy {
            fields: vec![at.bind(StrategyField::FailFast(Setting::Literal(false)))],
        }))),
        at.bind(StrategyField::Matrix(Matrix::Axes {
            axes: vec![row],
            include: None,
            exclude: Some(at.bind(Setting::Literal(vec![]))),
        })),
    ];
    check.strategy = Some(Setting::Literal(Strategy { fields }));
    let JobKind::Steps(body) = &mut check.kind else {
        panic!()
    };
    body.env = Some(Setting::Literal(vec![at.bind(Entry::InsertMapping(vec![
        at.bind(Entry::set("KEEP", "known")),
    ]))]));
    body.runs_on = at.bind(RunsOn::Group {
        name: at.bind("runners".into()),
        labels: Some(Setting::Expression(expr.clone())),
    });
    body.container = Some(Setting::Expression(expr.clone()));
    body.services = Some(Setting::Literal(vec![
        at.bind(ServiceEntry::Named {
            name: at.bind("db".into()),
            definition: Setting::Expression(expr.clone()),
        }),
        at.bind(ServiceEntry::Insert(Setting::Expression(expr.clone()))),
    ]));
    workflow.jobs.push(check);
    let facts = Facts::default();
    let scenario = Scenario::default();
    let step = workflow
        .execution("check", &facts, &scenario)
        .unwrap()
        .step(0)
        .unwrap();
    let env = step.environment(Phase::Expression);
    assert!(env.get("KEEP").always_set());
    assert!(
        matches!(env.additional_sources().next().unwrap().origin, Origin::Computed(DeclarationOwner::Workflow(owner),source) if owner==workflow.key() && source.key()==expr.key())
    );
    assert!(
        matches!(step.shell(), Some(Shell::ComputedContainer(source)) if source.key()==expr.key())
    );
    let index = Declarations::from_workflow(&workflow);
    assert!(index.expression_owners(expr.key()).len() == 2);
    let Some(Setting::Literal(strategy)) = &workflow.jobs[0].strategy else {
        panic!()
    };
    assert!(matches!(
        strategy.fields[1].value,
        StrategyField::Insert(Setting::Literal(_))
    ));
    assert!(matches!(
        strategy.fields[2].value,
        StrategyField::Matrix(Matrix::Axes {
            include: None,
            exclude: Some(_),
            ..
        })
    ));
}

#[test]
fn detached_edits_do_not_reuse_an_identity() {
    let file = Source::new("file", "name");
    let original = file.whole().bind("name".to_owned());
    let mut edited = original.detached();
    edited.value.push('2');
    assert_ne!(original.key(), edited.key());
    assert!(original.span == edited.span && original.value == "name");
}

#[test]
fn validates_activity_queue_and_group_without_evaluating_expressions() {
    let source = Source::new("ci.yml", "queue: max");
    let at = source.whole();
    let concurrency = |cancel| Concurrency::Configured {
        group: at.bind("ci".into()),
        cancel_in_progress: Some(at.bind(cancel)),
        queue: Some(at.bind(Setting::Literal(Queue::Max))),
    };
    assert!(matches!(
        concurrency(Setting::Literal(true)).validate(),
        Err(DeclarationError::QueueAndCancel { .. })
    ));
    concurrency(Setting::Expression(Expression::read(
        at.clone(),
        Read::Input("cancel".into()),
    )))
    .validate()
    .unwrap();
    let trigger = Trigger::Activity {
        event: ActivityEvent::Issues,
        types: vec![at.bind(Activity::Synchronize)],
    };
    assert!(matches!(
        trigger.validate(),
        Err(DeclarationError::WrongActivity { .. })
    ));
    let children = ParallelGroup::new(vec![Step::run(at.bind("pwd".into()))]).unwrap();
    let mut group = Step::new(at.clone(), StepKind::Parallel(children));
    group.id = Some(at.bind("invalid".into()));
    assert!(matches!(
        group.validate(),
        Err(DeclarationError::ParallelField { field: "id", .. })
    ));
}

#[test]
fn resolved_index_tracks_both_producers_and_their_owners() {
    let source = Source::new("ci.yml", "env: { ONE: a, TWO: b }");
    let script = Source::local(
        DocumentKind::Script,
        "read.sh",
        "echo ${{ env[inputs.key] }}",
    );
    let at = source.whole();
    let mut workflow = Workflow::new(source);
    let input = Input {
        id: at.bind("key".into()),
        kind: DispatchType::Scalar(InputType::String(None)),
        description: None,
        required: None,
    };
    let input_id = input.key();
    workflow
        .triggers
        .push(at.bind(Trigger::Dispatch(vec![input])));
    let one = at.bind(Entry::set("ONE", "a"));
    let two = at.bind(Entry::set("TWO", "b"));
    let targets = [one.key(), two.key()];
    workflow.env = Some(Setting::Literal(vec![one, two]));
    let input = Expression::read(script.whole(), Read::Input("key".into()));
    let reference = input.reads().next().unwrap().key();
    let index = Expression::new(
        script.whole(),
        Expr::Index {
            base: Expression::read(script.whole(), Read::Context(ContextName::Env)),
            index: input.clone(),
        },
    );
    let step = Step::run(script.whole().bind(Text::Template(vec![
        Part::Text("echo ".into()),
        Part::Expression(index.clone()),
    ])));
    let owner = DeclarationOwner::Step(step.key());
    workflow.jobs.push(job(&at, vec![step]));
    let mut graph = Declarations::from_workflow(&workflow);
    graph
        .link(input.key(), ReadTarget::Input(input_id), None)
        .unwrap();
    for (key, event) in targets
        .into_iter()
        .zip([EventKind::Push, EventKind::PullRequest])
    {
        graph
            .link(
                index.key(),
                ReadTarget::Environment(key),
                Some(Predicate::Event(event)),
            )
            .unwrap();
        assert!(graph.binding_owner(key) == Some(DeclarationOwner::Workflow(workflow.key())));
        assert!(
            graph
                .consumers(ReadTarget::Environment(key))
                .next()
                .unwrap()
                .expression
                == index.key()
        );
    }
    assert!(graph.document(script.key()).unwrap().file().path == "read.sh");
    assert!(graph.expression_owners(index.key()) == [owner]);
    assert!(graph.reference_expression(reference).unwrap().key() == input.key());
    assert!(graph.targets(index.key()).count() == 2);
    let scenario = Scenario {
        event: Some(&Event::new(EventKind::Push)),
        ..Default::default()
    };
    let facts = Facts::default();
    let at_step = workflow
        .instance(workflow.jobs[0].key(), &scenario)
        .unwrap()
        .execution(&facts)
        .unwrap()
        .step(0)
        .unwrap();
    assert!(at_step.targets(&graph, index.key()).count() == 1);
    assert!(
        at_step
            .consumers(&graph, ReadTarget::Environment(targets[0]))
            .count()
            == 1
    );
    assert!(
        at_step
            .consumers(&graph, ReadTarget::Environment(targets[1]))
            .count()
            == 0
    );
    assert!(graph.targets(input.key()).next().unwrap().target == ReadTarget::Input(input_id));
    let dangling = at.bind(Entry::set("other", "out"));
    assert!(
        graph.link(index.key(), ReadTarget::Environment(dangling.key()), None)
            == Err(LinkError::MissingTarget)
    );
    assert!(
        graph.link(index.key(), ReadTarget::Matrix(targets[0]), None)
            == Err(LinkError::WrongContext)
    );
}

#[test]
fn arities_and_runtime_causes_are_site_specific() {
    assert!(EvaluationSite::JobCondition.accepts_call(Function::Failure, 2));
    assert!(!EvaluationSite::StepCondition.accepts_call(Function::Failure, 2));
    assert!(EvaluationSite::Script.accepts_call(Function::Case, 3));
    assert!(!EvaluationSite::Script.accepts_call(Function::Case, 4));
    assert!(!EvaluationSite::Script.accepts_call(Function::HashFiles, 256));
    let at = Source::new("ci.yml", "hashFiles('*.toml')").whole();
    let hash = Expression::new(
        at.clone(),
        Expr::Call {
            function: Function::HashFiles,
            arguments: vec![Expression::new(
                at,
                Expr::Literal(Literal::String("*.toml".into())),
            )],
        },
    );
    let result = ExpressionResult::Runtime {
        kind: ValueType::String,
        cause: RuntimeCause::Filesystem(hash.key()),
    };
    assert!(
        matches!(result,ExpressionResult::Runtime{cause:RuntimeCause::Filesystem(id),..} if id==hash.key())
    );
}

#[test]
fn unresolved_arguments_and_undeclared_inherited_secrets_stay_visible() {
    let at = Source::new("caller.yml", "secrets: inherit").whole();
    let mut target = Workflow::new(Source::new("called.yml", "on: workflow_call"));
    target
        .triggers
        .push(target.source.whole().bind(Trigger::Call(Contract {
            inputs: vec![Input {
                id: at.bind("known".into()),
                kind: InputType::String(None),
                required: Some(at.bind(false)),
                description: None,
            }],
            secrets: vec![],
            outputs: vec![],
        })));
    let mut call = Call::resolved(
        at.bind(WorkflowRef::SelfRepository("called.yml".into())),
        Arc::new(target),
    );
    let expr = Expression::read(at.clone(), Read::Variable("arg".into()));
    assert!(call.input("known").unwrap().is_absent());
    call.inputs.push(at.bind(Entry::Computed {
        key: expr.clone(),
        value: "computed".into(),
    }));
    call.inputs.push(at.bind(Entry::Insert(expr)));
    let argument = call.input("known").unwrap();
    assert!(matches!(&argument.source,ArgumentSource::Entries(entries) if entries.len()==2));
    assert!(argument.supplied_value().is_none());
    let mut job = Job::new(
        at.bind("call".into()),
        JobKind::Call {
            workflow: call,
            secrets: Secrets::Inherit(at.clone()),
        },
    );
    assert!(matches!(
        job.secret("EXTERNAL"),
        Some(SecretBinding {
            declaration: None,
            source: SecretSource::Inherited(_)
        })
    ));
    let JobKind::Call { secrets, .. } = &mut job.kind else {
        panic!()
    };
    *secrets = Secrets::Pass(vec![]);
    assert!(matches!(
        job.secret("EXTERNAL"),
        Some(SecretBinding {
            source: SecretSource::Absent,
            ..
        })
    ));
}

#[test]
fn whole_action_inputs_preserve_source_uncertainty_and_links() {
    let source = Source::new("ci.yml", "with: ${{ vars.ALL }}");
    let at = source.whole();
    let mut workflow = Workflow::new(source);
    let expr = Expression::read(at.clone(), Read::Variable("ALL".into()));
    let mut target = Action::new(
        Source::new("action.yml", "inputs: {version: {default: stable}}"),
        ActionKind::JavaScript {
            runtime: at.bind(NodeRuntime::Node24),
            main: at.bind("index.js".into()),
            pre: None,
            post: None,
            outputs: vec![],
        },
    );
    let field = Input {
        id: target.source.whole().bind("version".into()),
        kind: ActionInput {
            default: Some(target.source.whole().bind("stable".into())),
            ..Default::default()
        },
        required: None,
        description: None,
    };
    let field_id = field.key();
    target.inputs.push(field);
    let mut call = Call::resolved(
        at.bind(ActionRef::Workspace("./version".into())),
        Arc::new(target),
    );
    call.inputs = Setting::Expression(expr.clone());
    let arg = call.input("version").unwrap();
    assert!(matches!(arg.source, ArgumentSource::Expression(whole) if whole.key()==expr.key()));
    assert!(!arg.is_absent() && arg.supplied_value().is_none());
    assert!(arg.value() == Value::Runtime);
    let step = Step::uses(call);
    let docker = Step::new(
        at.clone(),
        StepKind::Docker {
            image: at.bind("docker://alpine".into()),
            args: None,
            entrypoint: None,
            inputs: Setting::Expression(expr.clone()),
            options: Default::default(),
        },
    );
    let mut facts = Facts::default();
    facts.set_effects(&step, vec![]);
    let owners = [step.key(), docker.key()].map(DeclarationOwner::Step);
    workflow.jobs.push(job(&at, vec![step, docker]));
    let config = Source::new("vars", "ALL: {}")
        .whole()
        .bind(Entry::set("ALL", "{}"));
    let mut declarations = Declarations::from_workflow(&workflow);
    declarations.add_configuration(&config);
    declarations
        .link(expr.key(), ReadTarget::Configuration(config.key()), None)
        .unwrap();
    assert!(declarations.expression_owners(expr.key()) == owners);
    let scenario = Scenario::default();
    let run = workflow.execution("check", &facts, &scenario).unwrap();
    let graph = DataFlow::with_declarations(&facts, [run.instance()], declarations).unwrap();
    let id = run.step(0).unwrap().id();
    assert!(
        graph
            .sources(&ValueAt::ActionInput(id.clone(), field_id))
            .any(
                |edge| edge.source == ValueAt::Expression(id.clone(), expr.key())
                    && edge.delivery == AvailabilityAtRead::Possible
            )
    );
    for index in 0..2 {
        let op = run.step(index).unwrap();
        let value = ValueAt::Expression(op.id(), expr.key());
        assert!(
            graph
                .sources(&value)
                .any(|edge| edge.source == ValueAt::Binding(run.id(), config.key()))
        );
        let env = op.environment(Phase::Process);
        assert!(
            env.get("INPUT_EXTRA")
                .candidates
                .iter()
                .any(|entry| entry.applies == Match::Maybe
                    && entry.origin.span() == Some(expr.source())
                    && entry.origin.operation() == Some(op.id()))
        );
        assert!(env.get("EXTRA").candidates.is_empty());
    }
}

#[test]
fn indexed_and_named_inputs_trace_to_the_same_composite_call() {
    let source = Source::new(
        "action.yml",
        "echo ${{ inputs.version }} ${{ inputs['version'] }}",
    );
    let at = source.whole();
    let span = |text: &str| {
        let start = source.text().rfind(text).unwrap();
        source.span(start..start + text.len()).unwrap()
    };
    let direct = Expression::read(span("inputs.version"), Read::Input("version".into()));
    let index = Expression::new(
        span("inputs['version']"),
        Expr::Index {
            base: Expression::read(span("inputs"), Read::Context(ContextName::Inputs)),
            index: Expression::new(
                span("'version'"),
                Expr::Literal(Literal::String("version".into())),
            ),
        },
    );
    let mut child = Step::run(at.bind(Text::Template(vec![
        Part::Text("echo ".into()),
        Part::Expression(direct.clone()),
        Part::Text(" ".into()),
        Part::Expression(index.clone()),
    ])));
    let StepKind::Run { settings, .. } = &mut child.kind else {
        unreachable!()
    };
    settings.shell = Some(at.bind("bash".into()));
    let mut target = Action::new(
        source,
        ActionKind::Composite {
            steps: CompositeSteps::new(vec![child]).unwrap(),
            outputs: vec![],
        },
    );
    target.inputs.push(Input {
        id: at.bind("version".into()),
        kind: ActionInput::default(),
        description: None,
        required: None,
    });
    let input = target.inputs[0].key();
    let target = Arc::new(target);
    let mut w = Workflow::new(Source::new("ci.yml", "version: 17\nversion: 18"));
    let at = w.source.whole();
    let calls = ["17", "18"].map(|version| {
        let mut call = Call::resolved(
            at.bind(ActionRef::Workspace("./action".into())),
            target.clone(),
        );
        call.inputs = Setting::Literal(vec![at.bind(Entry::set("version", version))]);
        Step::uses(call)
    });
    w.jobs.push(job(&at, calls.into()));
    let mut declarations = Declarations::from_workflow(&w);
    declarations
        .link(index.key(), ReadTarget::Input(input), None)
        .unwrap();
    let facts = Facts::default();
    let row = Scenario::default();
    let execution = w.execution("check", &facts, &row).unwrap();
    let graph = DataFlow::with_declarations(&facts, [execution.instance()], declarations).unwrap();
    for i in [0, 1] {
        let caller = execution.step(i).unwrap();
        let op = caller.nested(0).unwrap();
        for expr in [&direct, &index] {
            let producers = graph
                .trace(&ValueAt::Expression(op.id(), expr.key()))
                .into_iter()
                .map(|edge| &edge.source)
                .filter(|value| matches!(value, ValueAt::ActionInput(..)))
                .collect::<Vec<_>>();
            assert!(producers == [&ValueAt::ActionInput(caller.id(), input)]);
        }
    }
}
