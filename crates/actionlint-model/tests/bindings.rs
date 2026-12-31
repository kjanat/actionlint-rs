use actionlint_model::*;
use std::sync::Arc;

fn job(at: &Span, steps: Vec<Step>) -> Job {
    Job::new(
        at.bind("run".into()),
        JobKind::Steps(Box::new(StepJob::new(
            at.bind(RunsOn::Labels(vec!["linux".into()])),
            steps,
        ))),
    )
}
fn input<T>(at: &Span, kind: T) -> Input<T> {
    Input {
        id: at.bind("target".into()),
        kind,
        required: None,
        description: None,
    }
}
#[test]
fn triage_insertion_traces_the_dispatch_input_and_secret_separately() {
    let source = Source::local(
        DocumentKind::Workflow,
        ".github/workflows/triage.yml",
        include_str!("../../../.github/workflows/triage.yml"),
    );
    let at = |text: &str| {
        let start = source.text().find(text).unwrap();
        source.span(start..start + text.len()).unwrap()
    };
    let mut w = Workflow::new(source.clone());
    let target = input(
        &at("target:\n        description"),
        DispatchType::Scalar(InputType::String(None)),
    );
    let id = target.key();
    w.triggers
        .push(at("workflow_dispatch").bind(Trigger::Dispatch(vec![target])));
    let mut call = Call::new(at("kjanat/actions@triage").bind(ActionRef::Repository(
        RepositoryRef::new(
            "kjanat",
            "actions",
            "",
            RevisionRequest::Named("triage".into()),
        ),
    )));
    let inputs = Expression::read(at("${{ inputs }}"), Read::Context(ContextName::Inputs));
    let entry = at("${{ insert }}: ${{ inputs }}").bind(Entry::Insert(inputs.clone()));
    let inserted = entry.key();
    let secret = Expression::read(
        at("${{ secrets.TYPESAFE_API_KEY }}"),
        Read::Secret("TYPESAFE_API_KEY".into()),
    );
    let explicit = at("typesafe-api-key: ${{ secrets.TYPESAFE_API_KEY }}")
        .bind(Entry::set("typesafe-api-key", Value::Expression(secret)));
    let key = explicit.key();
    call.inputs = Setting::Literal(vec![entry, explicit]);
    let j = job(&source.whole(), vec![Step::uses(call)]);
    let owner = j.key();
    w.jobs.push(j);
    let mut row = Scenario {
        event: Some(&Event::new(EventKind::WorkflowDispatch)),
        ..Default::default()
    };
    let credential = ScopedSecret::new(
        "TYPESAFE_API_KEY",
        SecretOrigin::Environment("triage".into()),
        CredentialStatus::Available,
    );
    let secret_id = credential.key();
    row.attempt_mut(owner).credentials.secrets.push(credential);
    let run = w.instance(owner, &row).unwrap();
    let facts = Facts::default();
    let op = run.execution(&facts).unwrap().step(0).unwrap().id();
    let mut decl = Declarations::from_workflow(&w);
    decl.link(
        inputs.key(),
        ReadTarget::Input(id),
        Some(Predicate::Event(EventKind::WorkflowDispatch)),
    )
    .unwrap();
    let graph = DataFlow::with_declarations(&facts, [run], decl).unwrap();
    let trace = graph.trace(&ValueAt::ActionBinding(op.clone(), inserted));
    assert!(
        trace
            .iter()
            .any(|e| e.source == ValueAt::Expression(op.clone(), inputs.key()))
    );
    assert!(
        trace
            .iter()
            .any(|e| e.source == ValueAt::Input(run.run_id(), id))
    );
    assert!(!trace.iter().any(|e| e.source == ValueAt::Secret(secret_id)));
    let secret_trace = graph.trace(&ValueAt::ActionBinding(op, key));
    assert!(
        secret_trace
            .iter()
            .any(|e| e.source == ValueAt::Secret(secret_id))
    );
}

#[test]
fn links_reject_unrelated_declarations() {
    let mut w = Workflow::new(Source::new("ci.yml", "jobs:"));
    let at = w.source.whole();
    let env = Expression::read(at.clone(), Read::Env("X".into()));
    let matrix = Expression::read(at.clone(), Read::Matrix("x".into()));
    let args = Expression::read(at.clone(), Read::Input("target".into()));
    let steps = Expression::read(at.clone(), Read::Context(ContextName::Steps));
    let needs = Expression::read(at.clone(), Read::Context(ContextName::Needs));
    let expressions = [&env, &matrix, &args, &steps, &needs].map(|e| Part::Expression(e.clone()));
    w.jobs.push(job(
        &at,
        vec![Step::run(at.bind(Text::Template(expressions.into())))],
    ));
    let other_step = Step::run(at.bind("echo".into()));
    let step_id = other_step.key();
    let mut other = job(&at, vec![other_step]);
    let other_id = other.key();
    let JobKind::Steps(body) = &mut other.kind else {
        unreachable!()
    };
    let binding = at.bind(Entry::set("X", "wrong"));
    let env_id = binding.key();
    body.env = Some(Setting::Literal(vec![binding]));
    let axis = at.bind(Entry::set("x", "wrong"));
    let axis_id = axis.key();
    other.strategy = Some(Setting::Literal(Strategy {
        fields: vec![at.bind(StrategyField::Matrix(Matrix::Axes {
            axes: vec![axis],
            include: None,
            exclude: None,
        }))],
    }));
    w.jobs.push(other);
    let mut unrelated = Workflow::new(Source::new("other.yml", "workflow_dispatch"));
    let arg = input(&at, DispatchType::Scalar(InputType::String(None)));
    let arg_id = arg.key();
    unrelated
        .triggers
        .push(at.bind(Trigger::Dispatch(vec![arg])));
    let mut d = Declarations::from_workflow(&w);
    d.add_workflow(&unrelated);
    for (expr, target) in [
        (env, ReadTarget::Environment(env_id)),
        (matrix, ReadTarget::Matrix(axis_id)),
        (args, ReadTarget::Input(arg_id)),
        (
            steps,
            ReadTarget::StepOutput(StepOutputRef {
                step: step_id,
                name: "x".into(),
            }),
        ),
        (
            needs,
            ReadTarget::JobOutput(JobOutputRef {
                job: other_id,
                name: "x".into(),
            }),
        ),
    ] {
        assert!(d.link(expr.key(), target, None).is_err());
    }
}

#[test]
fn repeated_composite_environment_reads_keep_separate_origins() {
    let mut w = Workflow::new(Source::new("ci.yml", "steps:"));
    let at = w.source.whole();
    let manifest = Source::new("action.yml", "steps:");
    let site = manifest.whole();
    let read = Expression::read(site.clone(), Read::Env("VERSION".into()));
    let mut inner = Step::run(site.bind(Text::Expression(read.clone())));
    let StepKind::Run { settings, .. } = &mut inner.kind else {
        unreachable!()
    };
    settings.shell = Some(site.bind("bash".into()));
    let binding = site.bind(Entry::set(
        "VERSION",
        Value::Expression(Expression::read(site.clone(), Read::Input("target".into()))),
    ));
    let id = binding.key();
    inner.options_mut().unwrap().env = Some(Setting::Literal(vec![binding]));
    let mut action = Action::new(
        manifest,
        ActionKind::Composite {
            steps: CompositeSteps::new(vec![inner]).unwrap(),
            outputs: vec![],
        },
    );
    action.inputs.push(input(&site, ActionInput::default()));
    let action = Arc::new(action);
    let uses = ["a", "b"].map(|v| {
        let mut call = Call::resolved(at.bind(ActionRef::Workspace("./a".into())), action.clone());
        call.inputs = Setting::Literal(vec![at.bind(Entry::set("target", v))]);
        Step::uses(call)
    });
    w.jobs.push(job(&at, uses.into()));
    let mut d = Declarations::from_workflow(&w);
    d.link(read.key(), ReadTarget::Environment(id), None)
        .unwrap();
    let row = Scenario::default();
    let facts = Facts::default();
    let run = w.instance(w.jobs[0].key(), &row).unwrap();
    let g = DataFlow::with_declarations(&facts, [run], d).unwrap();
    let wrappers = [0, 1].map(|i| run.execution(&facts).unwrap().step(i).unwrap());
    let origins = wrappers.each_ref().map(|wrapper| {
        let op = wrapper.nested(0).unwrap().id();
        let destination = ValueAt::Expression(op, read.key());
        g.sources(&destination).next().unwrap().source.clone()
    });
    assert_ne!(origins[0], origins[1]);
    for (origin, wrapper) in origins.iter().zip(wrappers) {
        let inputs = g
            .trace(origin)
            .into_iter()
            .filter_map(|edge| {
                let ValueAt::ActionInput(op, _) = &edge.source else {
                    return None;
                };
                Some(op.clone())
            })
            .collect::<Vec<_>>();
        assert!(inputs == [wrapper.id()]);
    }
}

#[test]
fn explicit_secret_and_input_links_follow_the_invocation_and_credential_status() {
    let source = Source::new("reusable.yml", "on: workflow_call");
    let at = source.whole();
    let mut child = Workflow::new(source);
    let input = input(&at, InputType::String(None));
    let input_id = input.key();
    let secret = Secret {
        id: at.bind("TOKEN".into()),
        description: None,
        required: None,
    };
    let secret_id = secret.key();
    child.triggers.push(at.bind(Trigger::Call(Contract {
        inputs: vec![input],
        secrets: vec![secret],
        outputs: vec![],
    })));
    let indexed = |context| {
        Expression::new(
            at.clone(),
            Expr::Index {
                base: Expression::read(at.clone(), Read::Context(context)),
                index: Expression::read(at.clone(), Read::Variable("KEY".into())),
            },
        )
    };
    let token = indexed(ContextName::Secrets);
    let argument = indexed(ContextName::Inputs);
    let direct = Expression::read(at.clone(), Read::Secret("token".into()));
    let suppressed = Expression::read(at.clone(), Read::Secret("token".into()));
    let parts =
        [&token, &argument, &direct, &suppressed].map(|expr| Part::Expression(expr.clone()));
    let mut j = job(&at, vec![Step::run(at.bind(Text::Template(parts.into())))]);
    let owner = j.key();
    j.name = Some(at.bind(Text::Literal("read".into())));
    child.jobs.push(j);
    let child = Arc::new(child);
    let mut parent = Workflow::new(Source::new("parent.yml", "jobs:"));
    let invoke = Job::new(
        at.bind("invoke".into()),
        JobKind::Call {
            workflow: Call::resolved(
                at.bind(WorkflowRef::SelfRepository("reusable.yml".into())),
                child.clone(),
            ),
            secrets: Secrets::Inherit(at.clone()),
        },
    );
    let key = invoke.key();
    parent.jobs.push(invoke);
    let row = Scenario::default();
    let call = parent.instance(key, &row).unwrap();
    let facts = Facts::default();
    for (status, delivery) in [
        (None, AvailabilityAtRead::Unobserved),
        (
            Some(CredentialStatus::Unobserved),
            AvailabilityAtRead::Unobserved,
        ),
        (Some(CredentialStatus::Absent), AvailabilityAtRead::Absent),
        (
            Some(CredentialStatus::Available),
            AvailabilityAtRead::Available,
        ),
        (
            Some(CredentialStatus::Withheld(Withheld::Fork)),
            AvailabilityAtRead::Withheld(Suppression::Credential(Withheld::Fork)),
        ),
    ] {
        let mut inner = call.invocation().unwrap().scenario().unwrap();
        let source = status.map(|availability| {
            let s = ScopedSecret::new("token", SecretOrigin::Inherited(key), availability);
            let id = s.key();
            inner.attempt_mut(owner).credentials.secrets.push(s);
            ValueAt::Secret(id)
        });
        let run = child.instance(owner, &inner).unwrap();
        let mut d = Declarations::from_workflow(&parent);
        d.link(
            suppressed.key(),
            ReadTarget::Secret(secret_id),
            Some(Predicate::Job(key)),
        )
        .unwrap();
        d.link(token.key(), ReadTarget::Secret(secret_id), None)
            .unwrap();
        d.link(argument.key(), ReadTarget::Input(input_id), None)
            .unwrap();
        let graph = DataFlow::with_declarations(&facts, [call, run], d).unwrap();
        let op = run.execution(&facts).unwrap().step(0).unwrap().id();
        assert!(
            graph
                .sources(&ValueAt::Expression(op.clone(), suppressed.key()))
                .next()
                .is_none()
        );
        let expected = source.unwrap_or(ValueAt::SecretDeclaration(run.run_id(), secret_id));
        for expr in [&token, &direct] {
            let destination = ValueAt::Expression(op.clone(), expr.key());
            let sources = graph
                .sources(&destination)
                .filter(|e| {
                    matches!(
                        &e.source,
                        ValueAt::Secret(_) | ValueAt::SecretDeclaration(..)
                    )
                })
                .map(|e| (&e.source, e.delivery))
                .collect::<Vec<_>>();
            assert!(sources == [(&expected, delivery)]);
        }
        let dest = ValueAt::Expression(op.clone(), argument.key());
        assert!(
            graph
                .sources(&dest)
                .any(|e| e.source == ValueAt::Input(call.run_id(), input_id))
        );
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
fn composite(steps: Vec<Step>) -> Arc<Action> {
    Arc::new(Action::new(
        Source::new("action.yml", "steps:"),
        ActionKind::Composite {
            steps: CompositeSteps::new(steps).unwrap(),
            outputs: vec![],
        },
    ))
}
#[test]
fn nested_environment_links_require_a_real_caller_path() {
    let mut w = Workflow::new(Source::new("ci.yml", "jobs:"));
    let at = w.source.whole();
    let env = Expression::read(at.clone(), Read::Env("X".into()));
    let mut sibling = script(&at, "echo".into());
    let bad = at.bind(Entry::set("X", "wrong"));
    let sibling_id = bad.key();
    sibling.options_mut().unwrap().env = Some(Setting::Literal(vec![bad]));
    let inner = composite(vec![sibling, script(&at, Text::Expression(env.clone()))]);
    let uses = |action| {
        Step::uses(Call::resolved(
            at.bind(ActionRef::Workspace("./a".into())),
            action,
        ))
    };
    let outer = composite(vec![uses(inner)]);
    let [a, b] = ["a", "b"].map(|v| at.bind(Entry::set("X", v)));
    let ids = [a.key(), b.key()];
    let wrappers = [a, b].map(|entry| {
        let mut step = uses(outer.clone());
        step.options_mut().unwrap().env = Some(Setting::Literal(vec![entry]));
        step
    });
    w.jobs.push(job(&at, wrappers.into()));
    let mut unrelated = Workflow::new(Source::new("unrelated.yml", "env:"));
    let foreign = at.bind(Entry::set("X", "unrelated"));
    let foreign_id = foreign.key();
    unrelated.env = Some(Setting::Literal(vec![foreign]));
    let mut d = Declarations::from_workflow(&w);
    d.add_workflow(&unrelated);
    for id in [sibling_id, foreign_id] {
        assert!(d.link(env.key(), ReadTarget::Environment(id), None) == Err(LinkError::WrongOwner));
    }
    for id in ids {
        d.link(env.key(), ReadTarget::Environment(id), None)
            .unwrap();
    }
    let row = Scenario::default();
    let facts = Facts::default();
    let exec = w.execution("run", &facts, &row).unwrap();
    let graph = DataFlow::with_declarations(&facts, [exec.instance()], d).unwrap();
    let d = graph.declarations();
    for (i, id) in ids.into_iter().enumerate() {
        let wrapper = exec.step(i).unwrap();
        let parent = wrapper.nested(0).unwrap();
        let reader = parent.nested(1).unwrap();
        assert!(
            parent
                .nested(0)
                .unwrap()
                .targets(d, env.key())
                .next()
                .is_none()
        );
        let targets = reader
            .targets(d, env.key())
            .map(|(link, _)| link.target.clone())
            .collect::<Vec<_>>();
        assert!(targets == [ReadTarget::Environment(id)]);
        assert!(reader.consumers(d, ReadTarget::Environment(id)).count() == 1);
        assert!(
            reader
                .consumers(d, ReadTarget::Environment(ids[1 - i]))
                .next()
                .is_none()
        );
        let dest = ValueAt::Expression(reader.id(), env.key());
        let origins = graph
            .sources(&dest)
            .map(|edge| edge.source.clone())
            .collect::<Vec<_>>();
        assert!(origins == [ValueAt::OperationBinding(wrapper.id(), id)]);
    }
}
#[test]
fn job_and_service_container_environment_is_process_only() {
    let mut w = Workflow::new(Source::new("ci.yml", "jobs:"));
    let at = w.source.whole();
    let read = Expression::read(at.clone(), Read::Env("X".into()));
    let mut build = job(
        &at,
        vec![Step::run(at.bind(Text::Expression(read.clone())))],
    );
    let JobKind::Steps(body) = &mut build.kind else {
        unreachable!()
    };
    let [(job_container, job_id), (service_container, service_id)] =
        ["job", "service"].map(|name| {
            let mut container = Container::configured(Some(at.bind(name.into())));
            let value = at.bind(Entry::set("X", name));
            let id = value.key();
            container.env = Some(Setting::Literal(vec![
                at.bind(Entry::InsertMapping(vec![value])),
            ]));
            (container, id)
        });
    body.container = Some(Setting::Literal(job_container));
    body.services = Some(Setting::Literal(vec![at.bind(ServiceEntry::Named {
        name: at.bind("db".into()),
        definition: Setting::Literal(Box::new(Service {
            container: service_container,
            entrypoint: None,
            command: None,
        })),
    })]));
    let env = at.bind(Entry::set("X", "job env"));
    let valid = env.key();
    body.env = Some(Setting::Literal(vec![env]));
    w.jobs.push(build);
    let mut d = Declarations::from_workflow(&w);
    for id in [job_id, service_id] {
        assert!(d.binding(id).is_some());
        assert!(
            d.link(read.key(), ReadTarget::Environment(id), None) == Err(LinkError::WrongContext)
        );
    }
    d.link(read.key(), ReadTarget::Environment(valid), None)
        .unwrap();
}

#[test]
fn supplied_action_resolutions_bind_only_the_calling_jobs_matrix() {
    let mut w = Workflow::new(Source::new("ci.yml", "jobs:"));
    let at = w.source.whole();
    let matrix = Expression::read(at.clone(), Read::Matrix("name".into()));
    let inner = composite(vec![script(&at, Text::Expression(matrix.clone()))]);
    let outer = composite(vec![Step::uses(Call::resolved(
        at.bind(ActionRef::Workspace("./inner".into())),
        inner.clone(),
    ))]);
    let cases = ["a", "b"].map(|name| {
        let uses = Step::uses(Call::new(at.bind(ActionRef::Workspace("./outer".into()))));
        let mut caller = job(&at, vec![uses]);
        let axis = at.bind(Entry::set("name", name));
        let id = axis.key();
        caller.strategy = Some(Setting::Literal(Strategy {
            fields: vec![at.bind(StrategyField::Matrix(Matrix::Axes {
                axes: vec![axis],
                include: None,
                exclude: None,
            }))],
        }));
        let key = caller.key();
        w.jobs.push(caller);
        (key, id)
    });
    let facts = Facts::default();
    let mut row = Scenario::default();
    for (job, _) in cases {
        let op = w
            .instance(job, &row)
            .unwrap()
            .execution(&facts)
            .unwrap()
            .step(0)
            .unwrap()
            .id();
        row.attempt_mut(job)
            .actions
            .insert(op, Resolution::Resolved(outer.clone()));
    }
    let runs = cases.map(|(job, _)| w.instance(job, &row).unwrap());
    let mut d = Declarations::default();
    for (run, (_, id)) in runs.into_iter().zip(cases) {
        d.add_execution(run.execution(&facts).unwrap());
        d.link(matrix.key(), ReadTarget::Matrix(id), None).unwrap();
    }
    assert!(d.action_callers(outer.key()).is_empty());
    let graph = DataFlow::with_declarations(&facts, runs, d).unwrap();
    assert!(graph.action_callers(inner.key()).count() == 2);
    for (run, (_, id)) in runs.into_iter().zip(cases) {
        let reader = run
            .execution(&facts)
            .unwrap()
            .step(0)
            .unwrap()
            .nested(0)
            .unwrap()
            .nested(0)
            .unwrap();
        let targets = reader
            .targets(graph.declarations(), matrix.key())
            .map(|(edge, _)| edge.target.clone())
            .collect::<Vec<_>>();
        assert!(targets == [ReadTarget::Matrix(id)]);
        let dest = ValueAt::Expression(reader.id(), matrix.key());
        let origins = graph
            .sources(&dest)
            .map(|edge| edge.source.clone())
            .collect::<Vec<_>>();
        assert!(origins == [ValueAt::Binding(run.run_id(), id)]);
    }
}
