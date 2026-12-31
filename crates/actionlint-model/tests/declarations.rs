use actionlint_model::*;
use std::sync::Arc;

fn at(file: &Source, needle: &str) -> Span {
    let index = file.text().find(needle).unwrap();
    file.span(index..index + needle.len()).unwrap()
}

fn step_job(span: &Span, steps: Vec<Step>) -> Job {
    let body = StepJob::new(
        span.bind(RunsOn::Labels(vec!["ubuntu-latest".into()])),
        steps,
    );
    Job::new(span.bind("test".into()), JobKind::Steps(Box::new(body)))
}

#[test]
fn triage_keeps_cancellation_timeout_and_computed_inputs() {
    let file = Source::local(
        DocumentKind::Workflow,
        ".github/workflows/triage.yml",
        include_str!("../../../.github/workflows/triage.yml"),
    );
    let site = |text: &str| at(&file, text);
    let within = |section: &str, needle: &str| {
        let start = site(section).bytes().start + section.find(needle).unwrap();
        file.span(start..start + needle.len()).unwrap()
    };
    let mut workflow = Workflow::new(file.clone());
    workflow.name = Some(
        site("Triage issues and pull requests").bind("Triage issues and pull requests".into()),
    );
    use Activity::Edited;
    use Activity::Opened;
    use Activity::ReadyForReview;
    use Activity::Reopened;
    use Activity::Synchronize;
    let activities = |event: &str, items: &[Activity]| {
        let start = site(event).bytes().end;
        let mut offset = start + file.text()[start..].find('[').unwrap() + 1;
        items
            .iter()
            .map(|&item| {
                let len = file.text()[offset..].find([',', ']']).unwrap();
                let span = file.span(offset..offset + len).unwrap();
                offset += len + 2;
                span.bind(item)
            })
            .collect()
    };
    workflow.triggers.push(
        within("issues:\n    types", "issues").bind(Trigger::Activity {
            event: ActivityEvent::Issues,
            types: activities("issues:", &[Opened, Edited, Reopened]),
        }),
    );
    workflow
        .triggers
        .push(
            site("pull_request_target").bind(Trigger::PullRequestTarget(PullRequest {
                activities: activities(
                    "pull_request_target",
                    &[Opened, Edited, Reopened, Synchronize, ReadyForReview],
                ),
                ..Default::default()
            })),
        );
    let desc = "Issues or pull requests to triage. Empty triages every unlabeled one.";
    workflow.triggers.push(
        site("workflow_dispatch").bind(Trigger::Dispatch(vec![Input {
            id: within("target:\n        description", "target").bind("target".into()),
            required: Some(within("required: false", "false").bind(false)),
            description: Some(site(desc).bind(desc.into())),
            kind: DispatchType::Scalar(InputType::String(None)),
        }])),
    );
    let key = "triage-${{ github.repository }}-${{ github.event.issue.number || github.event.pull_request.number || inputs.target }}";
    let github = |path: &str| {
        let span = site(path);
        let start = span.bytes().start;
        let mut expr = Expression::read(
            file.span(start..start + 6).unwrap(),
            Read::Context(ContextName::Github),
        );
        let mut end = start + 6;
        for property in path.split('.').skip(1) {
            let at = end + 1;
            end = at + property.len();
            expr = Expression::new(
                file.span(start..end).unwrap(),
                Expr::Property {
                    base: expr,
                    name: file.span(at..end).unwrap().bind(property.into()),
                },
            );
        }
        expr
    };
    let selection = Expression::new(
        site("github.event.issue.number || github.event.pull_request.number || inputs.target"),
        Expr::Binary {
            left: Expression::new(
                site("github.event.issue.number || github.event.pull_request.number"),
                Expr::Binary {
                    left: github("github.event.issue.number"),
                    operator: Binary::Or,
                    right: github("github.event.pull_request.number"),
                },
            ),
            operator: Binary::Or,
            right: Expression::read(site("inputs.target"), Read::Input("target".into())),
        },
    );
    let group = site(key).bind(Text::Template(vec![
        Part::Text("triage-".into()),
        Part::Expression(github("github.repository")),
        Part::Text("-".into()),
        Part::Expression(selection),
    ]));
    workflow.concurrency = Some(
        site(&format!(
            "concurrency:\n  group: {key}\n  cancel-in-progress: true"
        ))
        .bind(Concurrency::Configured {
            group,
            cancel_in_progress: Some(site("true").bind(Setting::Literal(true))),
            queue: None,
        }),
    );
    workflow.permissions = Some(site("{}").bind(Permissions::Scopes(Grants::default())));
    let mut call = Call::new(site("kjanat/actions@triage").bind(ActionRef::Repository(
        RepositoryRef::new(
            "kjanat",
            "actions",
            "",
            RevisionRequest::Named("triage".into()),
        ),
    )));
    call.inputs = Setting::Literal(vec![
        site("${{ insert }}: ${{ inputs }}").bind(Entry::Insert(Expression::read(
            within("${{ inputs }}", "inputs"),
            Read::Context(ContextName::Inputs),
        ))),
        site("typesafe-api-key: ${{ secrets.TYPESAFE_API_KEY }}").bind(Entry::set(
            "typesafe-api-key",
            Value::Expression(Expression::read(
                site("secrets.TYPESAFE_API_KEY"),
                Read::Secret("TYPESAFE_API_KEY".into()),
            )),
        )),
    ]);
    let mut body = StepJob::new(
        site("ubuntu-slim").bind(RunsOn::Labels(vec!["ubuntu-slim".into()])),
        vec![Step::uses(call)],
    );
    body.timeout_minutes = Some(within("timeout-minutes: 2", "2").bind(Setting::Literal(2.)));
    body.cancel_timeout_minutes =
        Some(within("cancel-timeout-minutes: 1", "1").bind(Setting::Literal(1.)));
    body.deployment = Some(Setting::Literal(Deployment {
        name: within("name: triage", "triage").bind("triage".into()),
        url: None,
        deployment: Some(within("deployment: false", "false").bind(Setting::Literal(false))),
    }));
    let mut job = Job::new(
        within("triage:", "triage").bind("triage".into()),
        JobKind::Steps(Box::new(body)),
    );
    let mut grants = Grants::default();
    grants.set(Scope::Issues, Access::Write).unwrap();
    grants.set(Scope::PullRequests, Access::Write).unwrap();
    job.permissions =
        Some(site("{ issues: write, pull-requests: write }").bind(Permissions::Scopes(grants)));
    workflow.jobs.push(job);

    let job = workflow.job("triage").unwrap();
    let JobKind::Steps(body) = &job.kind else {
        panic!()
    };
    assert!(body.timeout_minutes.as_ref().unwrap().value == Setting::Literal(2.));
    assert!(body.cancel_timeout_minutes.as_ref().unwrap().value == Setting::Literal(1.));
    let Some(Setting::Literal(deployment)) = &body.deployment else {
        panic!()
    };
    assert!(deployment.deployment.as_ref().unwrap().value == Setting::Literal(false));
    assert!(job.id.span.text() == "triage");
    assert!(deployment.name.span.text() == "triage");
    assert!(body.timeout_minutes.as_ref().unwrap().span.text() == "2");
    assert!(body.cancel_timeout_minutes.as_ref().unwrap().span.text() == "1");
    workflow.validate().unwrap();
    let Concurrency::Configured {
        group,
        cancel_in_progress,
        ..
    } = &workflow.concurrency.as_ref().unwrap().value
    else {
        panic!()
    };
    assert!(cancel_in_progress.as_ref().unwrap().value == Setting::Literal(true));
    let Text::Template(parts) = &group.value else {
        panic!()
    };
    let Part::Expression(choice) = &parts[3] else {
        panic!()
    };
    assert!(choice.reads().count() == 3);
    assert!(matches!(choice.reads().last().unwrap().value,Read::Input(ref name) if name=="target"));
    let StepKind::Uses { action, .. } = &body.steps[0].kind else {
        panic!()
    };
    let arguments = action.inputs.literal().unwrap();
    assert!(
        matches!(&arguments[0].value,Entry::Insert(expr) if matches!(expr.node(),Expr::Read(r) if r.value==Read::Context(ContextName::Inputs)))
    );
    assert!(
        matches!(&arguments[1].value.value().unwrap().reads().next().unwrap().value,Read::Secret(name) if name=="TYPESAFE_API_KEY")
    );
    // This policy is supplied for the example. The workflow names the
    // environment but leaves its protection settings to the repository.
    let mut scenario = Scenario {
        event: Some(&Event::new(EventKind::PullRequestTarget)),
        ..Default::default()
    };
    let attempt = scenario.attempt_mut(job.key());
    attempt.state = JobState::Queued(QueueReason::Approval);
    let reviewers = RequiredReviewers::new(
        vec![
            Reviewer::User("maintainer".into()),
            Reviewer::Team {
                organization: "example".into(),
                slug: "triage".into(),
            },
        ],
        SelfReview::Forbidden,
    )
    .unwrap();
    let gates = [
        Protection::Review(reviewers),
        Protection::Wait(WaitMinutes::new(5).unwrap()),
        Protection::SelectedRefs(vec![
            RefPattern::Branch("main".into()),
            RefPattern::Tag("v*".into()),
        ]),
        Protection::Custom {
            app_id: 42,
            name: "release approval".into(),
        },
    ]
    .map(|rule| Gate {
        requirement: Arc::new(rule),
        when: Some(Predicate::Event(EventKind::PullRequestTarget)),
        decision: GateDecision::Pending,
    });
    attempt.deployment = Some(DeploymentRecord {
        environment: "triage".into(),
        bypass: AdminBypass::Forbidden,
        gates: gates.into(),
    });
    attempt.credentials.secrets.push(ScopedSecret::new(
        "TYPESAFE_API_KEY",
        SecretOrigin::Environment("triage".into()),
        CredentialStatus::Withheld(Withheld::AwaitingApproval),
    ));
    let instance = workflow.instance(job.key(), &scenario).unwrap();
    let facts = Facts::default();
    let step = instance.execution(&facts).unwrap().step(0).unwrap();
    let graph = DataFlow::new(&facts, [instance]).unwrap();
    let Entry::Insert(inputs) = &arguments[0].value else {
        panic!()
    };
    let inserted = ValueAt::ActionBinding(step.id(), arguments[0].key());
    assert!(graph.trace(&inserted).iter().any(|edge| {
        edge.source == ValueAt::Expression(step.id(), inputs.key()) && edge.destination == inserted
    }));
    let view = instance.deployment().unwrap();
    assert!(view.run == instance.run_id() && view.environment() == Some("triage"));
    assert!(view.gates().count() == 4);
    let (review, applies) = view.gates().next().unwrap();
    assert!(applies == Match::Yes && matches!(review.decision, GateDecision::Pending));
    assert!(
        matches!(review.requirement.as_ref(),Protection::Review(r) if r.eligible().len()==2 && r.self_review==SelfReview::Forbidden)
    );
    assert!(
        view.secrets().next().unwrap().availability
            == CredentialStatus::Withheld(Withheld::AwaitingApproval)
    );
    assert!(RequiredReviewers::new(vec![], SelfReview::Allowed).is_err());
    assert!(WaitMinutes::new(0).is_none() && WaitMinutes::new(43201).is_none());
    scenario.retry(job.key()).unwrap();
    let view = workflow
        .instance(job.key(), &scenario)
        .unwrap()
        .deployment()
        .unwrap();
    assert!(
        view.environment() == Some("triage")
            && view.record.is_none()
            && view.secrets().next().is_none()
    );
}

#[test]
fn malformed_edits_leave_valid_siblings_navigable() {
    let file = Source::local(
        DocumentKind::Workflow,
        "broken.yml",
        "- run: echo 🐚\n  uses: ./x\n- uses:\n- run: pwd\n",
    );
    let script = at(&file, "🐚");
    assert!(
        file.span(script.bytes().start + 1..script.bytes().end)
            .is_none()
    );
    let conflict = at(&file, "- run: echo 🐚\n  uses: ./x");
    let incomplete = at(&file, "- uses:\n");
    let mut workflow = Workflow::new(file.clone());
    let steps = vec![
        Step::new(
            conflict.clone(),
            StepKind::Invalid(Fragment {
                source: conflict,
                problem: SyntaxProblem::ConflictingFields(vec!["run".into(), "uses".into()]),
            }),
        ),
        Step::new(
            incomplete.clone(),
            StepKind::Invalid(Fragment {
                source: incomplete,
                problem: SyntaxProblem::Incomplete,
            }),
        ),
        Step::run(at(&file, "pwd").bind("pwd".into())),
    ];
    let ids = steps.iter().map(Step::key).collect::<Vec<_>>();
    workflow.jobs.push(step_job(&file.whole(), steps));
    let declarations = Declarations::from_workflow(&workflow);
    assert!(
        matches!(&declarations.step(ids[0]).unwrap().kind, StepKind::Invalid(problem) if matches!(problem.problem,SyntaxProblem::ConflictingFields(_)))
    );
    assert!(declarations.step(ids[1]).unwrap().span.line() == 3);
    assert!(declarations.step(ids[2]).unwrap().span.text() == "pwd");
    assert!(
        matches!(declarations.step_owner(ids[2]),Some(StepOwner::Job(w,j)) if w.key()==workflow.key() && j.key()==workflow.jobs[0].key())
    );
    let control = Step::new(file.whole(), StepKind::WaitAll(WaitAll::True));
    let id = control.key();
    let error =
        ParallelGroup::new(vec![Step::run(script.bind("pwd".into())), control]).unwrap_err();
    assert!(error.index == 1 && error.steps[1].key() == id);
    assert!(matches!(error.steps[0].kind, StepKind::Run { .. }));
    assert!(CompositeSteps::new(vec![Step::run(script.bind("pwd".into()))]).is_err());
}

#[test]
fn declarations_and_references_survive_moves_and_shared_spans() {
    let file = Source::new("ci.yml", "script");
    let at = file.whole();
    let a = Step::run(at.bind("script".into()));
    let b = Step::run(at.bind("script".into()));
    assert_ne!(a.key(), b.key());
    let mut facts = Facts::default();
    facts.set_effects(
        &a,
        vec![Change::new(at.bind(Effect::AddPath("bin".into())))],
    );
    let mut workflow = Workflow::new(file.clone());
    let first = step_job(&at, vec![a, b]);
    let mut second = Job::new(
        at.bind("publish".into()),
        JobKind::Steps(Box::new(StepJob::new(
            at.bind(RunsOn::Labels(vec!["linux".into()])),
            vec![],
        ))),
    );
    second.needs.push(at.bind(Need::Job(first.key())));
    workflow.jobs.extend([first, second]);
    assert!(
        workflow
            .dependencies(workflow.jobs[1].key())
            .next()
            .unwrap()
            .key()
            == workflow.jobs[0].key()
    );
    assert!(
        workflow
            .dependents(workflow.jobs[0].key())
            .next()
            .unwrap()
            .key()
            == workflow.jobs[1].key()
    );
    let JobKind::Steps(body) = &workflow.jobs[0].kind else {
        panic!()
    };
    assert!(facts.effects(&body.steps[0]).unwrap().len() == 1);
    assert!(facts.effects(&body.steps[1]).is_none());
    let a = Expression::read(at.clone(), Read::Matrix("os".into()));
    let b = Expression::read(at.clone(), Read::Matrix("os".into()));
    let scenario = Scenario {
        conditions: vec![(&a, true)],
        ..Default::default()
    };
    assert!(scenario.condition(&a.clone()) == Match::Yes);
    assert!(scenario.condition(&b) == Match::Maybe);
    let filter = Expression::new(
        at.clone(),
        Expr::Filter(Expression::new(
            at.clone(),
            Expr::Index {
                base: Expression::read(at.clone(), Read::Context(ContextName::Github)),
                index: b,
            },
        )),
    );
    let expr = Expression::new(
        at,
        Expr::Call {
            function: Function::ToJson,
            arguments: vec![filter],
        },
    );
    assert!(expr.reads().count() == 2);
    assert!(
        EvaluationSite::StepCondition
            .availability()
            .allows(Function::HashFiles)
    );
    assert!(
        !EvaluationSite::JobCondition
            .availability()
            .allows(Function::HashFiles)
    );
    assert!(
        !EvaluationSite::JobCondition
            .availability()
            .contexts
            .contains(&ContextName::Matrix)
    );
    assert!(
        EvaluationSite::RunsOn
            .availability()
            .contexts
            .contains(&ContextName::Matrix)
    );
}

#[test]
fn empty_job_run_mapping_replaces_workflow_defaults() {
    let mut workflow = Workflow::new(Source::new("ci.yml", "defaults: { run: {} }"));
    let site = workflow.source.whole();
    workflow.defaults = Some(site.bind(Setting::Literal(Defaults {
        shell: Some(site.bind("sh".into())),
        ..Default::default()
    })));
    let mut job = step_job(&site, vec![Step::run(site.bind("echo".into()))]);
    let JobKind::Steps(body) = &mut job.kind else {
        panic!()
    };
    body.defaults = Some(site.bind(Setting::Literal(Defaults::default())));
    workflow.jobs.push(job);
    let facts = Facts::default();
    let scenario = Scenario {
        runner: Runner {
            os: Some(Os::Linux),
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(matches!(
        workflow
            .execution("test", &facts, &scenario)
            .unwrap()
            .step(0)
            .unwrap()
            .shell(),
        Some(Shell::UnixDefault)
    ));
}

#[test]
fn resolved_subdirectory_actions_share_one_remote_manifest() {
    let reference = || {
        RepositoryRef::new(
            "actions",
            "cache",
            "restore",
            RevisionRequest::Named("v6".into()),
        )
    };
    let revision = Arc::new(Revision {
        repository: reference().repository,
        commit: Commit("a".repeat(40)),
    });
    let file = Source::from_file(
        File {
            origin: FileOrigin::Remote(revision),
            kind: DocumentKind::ActionManifest,
            path: "restore/action.yml".into(),
        },
        "runs: { using: node24, main: index.js }",
    );
    let action = Arc::new(Action::new(
        file.clone(),
        ActionKind::JavaScript {
            runtime: at(&file, "node24").bind(NodeRuntime::Node24),
            main: at(&file, "index.js").bind("index.js".into()),
            pre: None,
            post: None,
            outputs: vec![],
        },
    ));
    let mut workflow = Workflow::new(Source::new("ci.yml", "actions/cache/restore@v6"));
    let site = workflow.source.whole();
    let steps = ["v6", "main"]
        .into_iter()
        .map(|name| {
            let request = RepositoryRef {
                revision: RevisionRequest::Named(name.into()),
                ..reference()
            };
            Step::uses(Call::resolved(
                site.bind(ActionRef::Repository(request)),
                action.clone(),
            ))
        })
        .collect();
    workflow.jobs.push(step_job(&site, steps));
    let index = Declarations::from_workflow(&workflow);
    let callers = index.action_callers(action.key());
    assert!(callers.len() == 2);
    assert_ne!(callers[0].key(), callers[1].key());
    for (caller, version) in callers.iter().zip(["v6", "main"]) {
        let StepKind::Uses { action: call, .. } = &caller.kind else {
            panic!()
        };
        let ActionRef::Repository(request) = &call.uses.value else {
            panic!()
        };
        assert!(request.revision == RevisionRequest::Named(version.into()));
        assert!(call.target().unwrap().source.key() == file.key());
    }
    assert!(index.document(action.source.key()).unwrap().file().path == "restore/action.yml");
}

#[test]
fn labels_mapping_indexes_its_expression_without_a_group() {
    let source = Source::new("ci.yml", "runs-on: { labels: ${{ matrix.os }} }");
    let mut workflow = Workflow::new(source.clone());
    let expression = Expression::read(at(&source, "matrix.os"), Read::Matrix("os".into()));
    let labels = at(&source, "${{ matrix.os }}");
    for setting in [
        Setting::Expression(expression.clone()),
        Setting::Literal(vec![labels.bind(Text::Expression(expression.clone()))]),
    ] {
        let body = StepJob::new(
            source
                .whole()
                .bind(RunsOn::LabelMapping(labels.bind(setting))),
            vec![],
        );
        let job = Job::new(
            source.whole().bind("check".into()),
            JobKind::Steps(Box::new(body)),
        );
        let id = job.key();
        workflow.jobs = vec![job];
        workflow.validate().unwrap();
        let index = Declarations::from_workflow(&workflow);
        assert!(index.expression_owners(expression.key()) == [DeclarationOwner::Job(id)]);
        assert!(index.expression(expression.key()).unwrap().source().text() == "matrix.os");
    }
    let body = StepJob::new(
        source
            .whole()
            .bind(RunsOn::LabelMapping(labels.bind(Setting::Literal(vec![])))),
        vec![],
    );
    workflow.jobs = vec![Job::new(
        source.whole().bind("empty".into()),
        JobKind::Steps(Box::new(body)),
    )];
    assert!(matches!(
        workflow.validate(),
        Err(DeclarationError::EmptyRunnerSelection(_))
    ));
}

#[test]
fn foreign_and_unfinished_dependencies_preserve_the_written_reference() {
    let source = Source::new("ci.yml", "needs: build");
    let mut workflow = Workflow::new(source.clone());
    let other = step_job(&source.whole(), vec![]);
    let mut local = step_job(&source.whole(), vec![]);
    let span = at(&source, "build");
    local.needs.push(span.bind(Need::Job(other.key())));
    workflow.jobs.push(local);
    assert!(
        matches!(workflow.validate(),Err(DeclarationError::ForeignDependency{job,reference,target})
        if job==workflow.jobs[0].key() && reference.span.text()=="build" && target==other.key())
    );
    assert!(
        workflow
            .dependencies(workflow.jobs[0].key())
            .next()
            .is_none()
    );
    workflow.jobs[0].needs[0] = span.bind(Need::Invalid(SyntaxProblem::Incomplete));
    assert!(
        matches!(workflow.validate(),Err(DeclarationError::InvalidDependency(reference)) if reference.span.text()=="build")
    );
}
