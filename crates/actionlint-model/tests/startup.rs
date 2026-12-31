use actionlint_model::*;
use std::sync::Arc;

fn target(value: &str) -> Arc<Workflow> {
    let mut workflow = Workflow::new(Source::new("build.yml", value));
    let span = workflow.source.whole();
    workflow.triggers.push(span.bind(Trigger::Call(Contract {
        inputs: vec![],
        secrets: vec![],
        outputs: vec![OutputBinding::new("tag", span.bind(value.into()))],
    })));
    Arc::new(workflow)
}

fn pipeline(resolution: Resolution<Workflow>) -> Workflow {
    let mut workflow = Workflow::new(Source::new("release.yml", "build deploy"));
    let span = workflow.source.whole();
    let mut call = Call::new(span.bind(WorkflowRef::Repository(RepositoryRef::new(
        "org",
        "repo",
        ".github/workflows/build.yml",
        RevisionRequest::Named("main".into()),
    ))));
    call.resolution = resolution;
    let build = Job::new(
        span.bind("build".into()),
        JobKind::Call {
            workflow: call,
            secrets: Secrets::Pass(vec![]),
        },
    );
    let job = StepJob::new(
        span.bind(RunsOn::Labels(vec!["ubuntu-latest".into()])),
        vec![Step::run(span.bind("echo ran".into()))],
    );
    let mut deploy = Job::new(span.bind("deploy".into()), JobKind::Steps(Box::new(job)));
    deploy.needs.push(span.bind(Need::Job(build.key())));
    workflow.jobs = vec![build, deploy];
    workflow
}

#[test]
fn dependency_output_tracks_the_revision_resolved_for_each_attempt() {
    let old = target("v1");
    let new = target("v2");
    let workflow = pipeline(Resolution::Resolved(old.clone()));
    let build = workflow.jobs[0].key();
    let read = JobOutputRef {
        job: build,
        name: "tag".into(),
    };
    let mut row = Scenario::default();
    let facts = Facts::default();
    let output = |row: &Scenario<'_>| {
        workflow
            .execution("deploy", &facts, row)
            .unwrap()
            .job_output(&read)
            .map(|(_, binding)| binding.key())
    };
    let original = old.contract().unwrap().outputs[0].binding.key();
    assert!(output(&row) == Some(original));
    row.attempt_mut(build).workflow = Some(Resolution::Resolved(new.clone()));
    assert!(output(&row) == Some(new.contract().unwrap().outputs[0].binding.key()));
    row.retry(build).unwrap();
    assert!(output(&row) == Some(original));
    row.attempt_mut(build).workflow = Some(Resolution::MissingRevision);
    assert!(output(&row).is_none());
    let dependency = workflow
        .execution("deploy", &facts, &row)
        .unwrap()
        .needs(build)
        .unwrap();
    assert!(matches!(
        dependency.instance.workflow_resolution(),
        Some(Resolution::MissingRevision)
    ));
}

#[test]
fn a_call_can_resolve_for_the_first_time_during_an_attempt() {
    let workflow = pipeline(Resolution::Unresolved);
    let build = workflow.jobs[0].key();
    let mut row = Scenario::default();
    let facts = Facts::default();
    let read = JobOutputRef {
        job: build,
        name: "tag".into(),
    };
    assert!(
        workflow
            .execution("deploy", &facts, &row)
            .unwrap()
            .job_output(&read)
            .is_none()
    );
    let new = target("v2");
    row.attempt_mut(build).workflow = Some(Resolution::Resolved(new.clone()));
    let execution = workflow.execution("deploy", &facts, &row).unwrap();
    let (dependency, output) = execution.job_output(&read).unwrap();
    assert!(dependency.instance.job().key() == build);
    assert!(output.key() == new.contract().unwrap().outputs[0].binding.key());
}

#[test]
fn startup_failure_can_coexist_with_a_false_job_condition() {
    let mut workflow = pipeline(Resolution::Resolved(target("v1")));
    let condition = Expression::new(
        workflow.source.whole(),
        Expr::Literal(Literal::Boolean(false)),
    );
    workflow.jobs[0].condition = Some(condition.clone());
    let mut row = Scenario {
        run_state: WorkflowRunState::FailedAtStartup,
        conditions: vec![(&condition, false)],
        ..Scenario::default()
    };
    let build = workflow.instance(workflow.jobs[0].key(), &row).unwrap();
    assert!(build.state() == JobState::Skipped);
    assert!(build.scenario().run_state == WorkflowRunState::FailedAtStartup);
    assert!(
        workflow
            .execution("deploy", &Facts::default(), &row)
            .is_none()
    );
    let id = build.job().key();
    row.run_state = WorkflowRunState::Running;
    assert!(
        workflow
            .instance(id, &row)
            .unwrap()
            .invocation()
            .unwrap_err()
            == InvocationError::Skipped
    );
    row.attempt_mut(id).state = JobState::FailedBeforeStart;
    assert!(workflow.instance(id, &row).unwrap().state() == JobState::FailedBeforeStart);
}

#[test]
fn failed_startup_prevents_invocation_but_preserves_the_target() {
    let workflow = pipeline(Resolution::Resolved(target("v1")));
    let mut row = Scenario::default();
    let build = workflow.jobs[0].key();
    row.attempt_mut(build).state = JobState::FailedBeforeStart;
    let run = workflow.instance(build, &row).unwrap();
    assert!(run.workflow_resolution().unwrap().target().is_some());
    assert!(run.invocation().unwrap_err() == InvocationError::FailedBeforeStart);
    row.retry(build).unwrap();
    row.run_state = WorkflowRunState::FailedAtStartup;
    assert!(
        workflow
            .instance(build, &row)
            .unwrap()
            .invocation()
            .is_err()
    );
    row.run_state = WorkflowRunState::Running;
    let caller = workflow
        .instance(build, &row)
        .unwrap()
        .invocation()
        .unwrap();
    let child = caller.scenario().unwrap();
    assert!(child.root_run == row.root_run);
    assert!(child.run_state == WorkflowRunState::Running);
}

#[test]
fn a_pre_worker_failure_has_no_execution_but_a_failed_step_does() {
    let workflow = pipeline(Resolution::Unresolved);
    let facts = Facts::default();
    let deploy = workflow.jobs[1].key();
    let mut row = Scenario::default();
    row.attempt_mut(deploy).state = JobState::FailedBeforeStart;
    assert!(workflow.execution("deploy", &facts, &row).is_none());
    row.retry(deploy).unwrap();
    row.attempt_mut(deploy).state = JobState::Finished(Outcome::skipped());
    assert!(workflow.execution("deploy", &facts, &row).is_none());
    row.retry(deploy).unwrap();
    let failure = Outcome {
        outcome: Status::Failure,
        conclusion: Status::Failure,
    };
    let operation = workflow
        .execution("deploy", &facts, &row)
        .unwrap()
        .step(0)
        .unwrap()
        .id();
    let attempt = row.attempt_mut(deploy);
    attempt.state = JobState::Finished(failure);
    attempt.outcomes.insert(operation, failure);
    let executed = workflow
        .execution("deploy", &facts, &row)
        .unwrap()
        .step(0)
        .unwrap();
    assert!(executed.site().outcome(&row) == Some(failure));
}

#[test]
fn a_call_that_failed_before_start_cannot_deliver_a_workflow_output() {
    let mut workflow = pipeline(Resolution::Resolved(target("v1")));
    let build = workflow.jobs[0].key();
    let read = Expression::read(
        workflow.source.whole(),
        Read::JobOutput(JobOutputRef {
            job: build,
            name: "tag".into(),
        }),
    );
    workflow.jobs[1].condition = Some(read.clone());
    let mut row = Scenario::default();
    row.attempt_mut(build).state = JobState::FailedBeforeStart;
    let producer = workflow.instance(build, &row).unwrap();
    let consumer = workflow.instance(workflow.jobs[1].key(), &row).unwrap();
    let facts = Facts::default();
    let graph = DataFlow::new(&facts, [producer, consumer]).unwrap();
    let key = ValueAt::JobExpression(consumer.run_id(), read.key());
    let edge = graph.sources(&key).next().unwrap();
    assert!(edge.delivery == AvailabilityAtRead::Skipped);
}

#[test]
fn dependency_output_lookup_keeps_insertions_uncertain() {
    let mut workflow = pipeline(Resolution::Unresolved);
    let at = workflow.source.whole();
    let deploy = workflow.jobs[1].key();
    let JobKind::Steps(job) = &mut workflow.jobs[1].kind else {
        unreachable!()
    };
    job.outputs.push(at.bind(Entry::set("tag", "v1")));
    job.outputs.push(at.bind(Entry::Insert(Expression::read(
        at.clone(),
        Read::Context(ContextName::Inputs),
    ))));
    let mut check = Job::new(
        at.bind("check".into()),
        JobKind::Steps(Box::new(StepJob::new(
            at.bind(RunsOn::Labels(vec!["ubuntu-latest".into()])),
            vec![],
        ))),
    );
    check.needs.push(at.bind(Need::Job(deploy)));
    workflow.jobs.push(check);
    let row = Scenario::default();
    let facts = Facts::default();
    let check = workflow.execution("check", &facts, &row).unwrap();
    let instance = check.needs(deploy).unwrap().instance;
    for (name, count) in [("tag", 2), ("other", 1)] {
        assert!(instance.output_candidates(name).len() == count);
        assert!(
            check
                .job_output(&JobOutputRef {
                    job: deploy,
                    name: name.into()
                })
                .is_none()
        );
    }
}
