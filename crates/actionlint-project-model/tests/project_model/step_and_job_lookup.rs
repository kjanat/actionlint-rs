use actionlint_diagnostics::Location;
use actionlint_diagnostics::source_text::Span;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::calls_at;
use actionlint_project_model::step_sites_of;
use actionlint_workflow_documents::model::DocumentKind;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::Step;

fn project_of(workflow: &str) -> Project {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            "ci.yml",
            workflow,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    builder.build()
}

fn repeated_ids_project() -> Project {
    project_of(include_str!(
        "fixtures/steps-and-jobs-with-repeated-ids-workflow.yml"
    ))
}

fn span_of(text: &str, part: &str) -> Span {
    let start = text.find(part).unwrap();
    Span::between_offsets_saturating(start, start + part.len())
}

/// The last line of a step, which differs for each step of the fixture.
fn last_line<'text>(text: &'text str, step: &Step) -> &'text str {
    text[step.span.start().to_usize()..step.span.end().to_usize()]
        .lines()
        .last()
        .unwrap()
        .trim()
}

#[test]
fn a_place_finds_the_step_and_the_job_around_it() {
    let project = repeated_ids_project();
    let document = &project.documents()[0];
    let text = document.source().text();
    let around = |part: &str| {
        let span = span_of(text, part);
        (
            document
                .first_step_around(span)
                .map(|site| last_line(text, site.step)),
            document
                .first_job_around(span)
                .map(|job| job.id.value.as_str()),
            document
                .first_job_with_its_id_around(span)
                .map(|job| job.id.value.as_str()),
        )
    };
    similar_asserts::assert_eq!(
        actual: [
            around("echo parallel build"),
            around("./in-parallel"),
            around("second:"),
            around("second"),
            around("called.yml"),
            around("on: push"),
        ],
        expected: [
            (Some("run: echo parallel build"), Some("first"), Some("first")),
            (Some("uses: ./in-parallel"), Some("first"), Some("first")),
            (None, None, None),
            (None, None, Some("second")),
            (None, Some("third"), Some("third")),
            (None, None, None),
        ]
    );
}

#[test]
fn every_step_site_is_found_by_the_span_of_its_step() {
    let project = repeated_ids_project();
    let document = &project.documents()[0];
    let sites = step_sites_of(&project);
    similar_asserts::assert_eq!(actual: sites.len(), expected: 6);
    similar_asserts::assert_eq!(
        actual: sites
            .iter()
            .map(|site| document.first_step_around(site.step.span))
            .collect::<Vec<_>>(),
        expected: sites.iter().copied().map(Some).collect::<Vec<_>>()
    );
}

#[test]
fn an_id_finds_the_steps_of_one_sequence_and_those_before_a_position_in_order() {
    let project = repeated_ids_project();
    let document = &project.documents()[0];
    let text = document.source().text();
    let sites = step_sites_of(&project);
    let lines = |steps: Vec<&Step>| -> Vec<String> {
        steps
            .into_iter()
            .map(|step| last_line(text, step).to_owned())
            .collect()
    };
    let steps_named_build: Vec<(String, Vec<String>, Vec<String>)> = sites
        .iter()
        .map(|site| {
            (
                last_line(text, site.step).to_owned(),
                lines(
                    document
                        .steps_of_sequence_with_id(site.owner, "Build")
                        .collect(),
                ),
                lines(
                    document
                        .earlier_steps_with_id(site.owner, site.position, "build")
                        .collect(),
                ),
            )
        })
        .collect();
    let owned = |lines: &[&str]| {
        lines
            .iter()
            .map(|line| (*line).to_owned())
            .collect::<Vec<_>>()
    };
    let first_job = [
        "run: echo first build",
        "run: echo parallel build",
        "run: echo last build",
    ];
    let row = |step: &str, in_sequence: &[&str], earlier: &[&str]| {
        (step.to_owned(), owned(in_sequence), owned(earlier))
    };
    similar_asserts::assert_eq!(
        actual: steps_named_build,
        expected: [
            row("run: echo first build", &first_job, &[]),
            row("run: echo parallel build", &first_job, &first_job[..1]),
            row("uses: ./in-parallel", &first_job, &first_job[..1]),
            row("run: echo first test", &first_job, &first_job[..2]),
            row("run: echo last build", &first_job, &first_job[..2]),
            row("uses: ./second", &["uses: ./second"], &[]),
        ]
    );
}

#[test]
fn a_uses_value_is_found_where_it_is_written() {
    let project = repeated_ids_project();
    let document = &project.documents()[0];
    let text = document.source().text();
    let found = |part: &str| {
        let place = Location {
            source: document.id().source(),
            span: span_of(text, part),
        };
        calls_at(&project, place)
            .into_iter()
            .map(|site| site.specification.text.value.clone())
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: [
            found("./second"),
            found("./.github/workflows/called.yml"),
            found("called.yml"),
        ],
        expected: [
            vec!["./second".to_owned()],
            vec!["./.github/workflows/called.yml".to_owned()],
            vec![],
        ]
    );
}

#[test]
fn a_job_needs_the_jobs_that_its_needs_reach() {
    let project = repeated_ids_project();
    let document = &project.documents()[0];
    let job = |id: &str| document.job_named(id).unwrap();
    let reached_from = |id: &str| -> Vec<&str> {
        ["first", "second", "third", "fourth"]
            .into_iter()
            .filter(|other| document.is_or_needs_the_job(job(id), job(other)))
            .collect()
    };
    similar_asserts::assert_eq!(
        actual: ["FIRST", "second", "third", "fourth"].map(reached_from),
        expected: [
            vec!["first"],
            vec!["first", "second"],
            vec!["first", "second", "third", "fourth"],
            vec!["first", "second", "third", "fourth"],
        ]
    );
}

/// A lookup of each needed job by its id takes minutes for the 4.5 million jobs on these ways.
#[test]
fn the_last_of_three_thousand_jobs_in_a_row_needs_every_other() {
    const JOB_COUNT: usize = 3000;
    let jobs: String = (0..JOB_COUNT)
        .map(|number| match number.checked_sub(1) {
            Some(earlier) => format!("  job{number}: {{needs: job{earlier}}}\n"),
            None => format!("  job{number}: {{}}\n"),
        })
        .collect();
    let project = project_of(
        &include_str!("fixtures/row-of-needs-to-fill-workflow.yml").replace("  JOBS\n", &jobs),
    );
    let document = &project.documents()[0];
    let jobs: &[Job] = &document.workflow().unwrap().jobs.as_ref().unwrap().jobs;
    let last = jobs.last().unwrap();
    let not_reached: Vec<&str> = jobs
        .iter()
        .filter(|job| !document.is_or_needs_the_job(last, job))
        .map(|job| job.id.value.as_str())
        .collect();
    similar_asserts::assert_eq!(actual: jobs.len(), expected: JOB_COUNT);
    similar_asserts::assert_eq!(actual: not_reached, expected: Vec::<&str>::new());
}
