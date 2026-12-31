use actionlint_model::*;

#[test]
fn lines_count_lone_carriage_returns_and_keep_crlf_together() {
    let source = Source::new("ci.yml", "a\rb\r\nc\nd");
    for (offset, line) in [(0, 1), (2, 2), (4, 2), (5, 3), (7, 4)] {
        assert!(source.span(offset..offset).unwrap().line() == line);
    }
}

fn damaged_steps(source: &Source) -> Vec<Step> {
    let span = source.whole();
    let action = |name: &str| Step::uses(Call::new(span.bind(ActionRef::Workspace(name.into()))));
    vec![
        action("./first"),
        Step::new(
            span.clone(),
            StepKind::Invalid(Fragment {
                source: span.clone(),
                problem: SyntaxProblem::Incomplete,
            }),
        ),
        action("./last"),
    ]
}

#[test]
fn malformed_composite_children_retain_their_parent_and_neighbors() {
    let file = Source::new(
        "action.yml",
        "steps: [{uses: ./first}, {uses: }, {uses: ./last}]",
    );
    let children = damaged_steps(&file);
    let ids = children.iter().map(Step::key).collect::<Vec<_>>();
    let steps = CompositeSteps::new(children).unwrap();
    let action = Action::new(
        file,
        ActionKind::Composite {
            steps,
            outputs: vec![],
        },
    );
    let mut index = Declarations::default();
    index.add_action(&action);
    for id in &ids {
        assert!(
            matches!(index.step_owner(*id), Some(StepOwner::Composite(owner)) if owner.key()==action.key())
        );
    }
    assert!(matches!(
        index.step(ids[1]).unwrap().validate(),
        Err(DeclarationError::Invalid(_))
    ));
}

#[test]
fn malformed_parallel_children_retain_their_parent_and_neighbors() {
    let file = Source::new(
        "ci.yml",
        "parallel: [{uses: ./first}, {uses: }, {uses: ./last}]",
    );
    let children = damaged_steps(&file);
    let ids = children.iter().map(Step::key).collect::<Vec<_>>();
    let group = ParallelGroup::new(children).unwrap();
    assert!(group.steps().iter().map(Step::key).eq(ids));
    let parallel = Step::new(file.whole(), StepKind::Parallel(group));
    assert!(matches!(
        parallel.validate(),
        Err(DeclarationError::Invalid(_))
    ));
}

#[test]
fn missing_runner_selector_keeps_the_job_and_step() {
    let source = Source::new("ci.yml", "jobs: { check: {steps: [{run: pwd}]}}");
    let at = source.whole();
    let mut workflow = Workflow::new(source);
    let step = Step::run(at.bind("pwd".into()));
    let id = step.key();
    let missing = at.source().span(16..16).unwrap();
    let body = StepJob::new(missing.bind(RunsOn::Missing), vec![step]);
    let job = Job::new(at.bind("check".into()), JobKind::Steps(Box::new(body)));
    let job_id = job.key();
    workflow.jobs.push(job);
    assert!(
        matches!(workflow.validate(), Err(DeclarationError::MissingRunnerSelection(span)) if span==&missing)
    );
    assert!(
        matches!(Declarations::from_workflow(&workflow).step_owner(id), Some(StepOwner::Job(_, owner)) if owner.key()==job_id)
    );
}
