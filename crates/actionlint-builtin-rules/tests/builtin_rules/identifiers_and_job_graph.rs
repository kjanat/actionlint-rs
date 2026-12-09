use crate::common::{ProjectFixture, findings, texts, workflow_findings};
use indoc::{formatdoc, indoc};

fn codes_and_texts(text: &str, rule: &str) -> Vec<(String, String)> {
    workflow_findings(text, rule)
        .into_iter()
        .map(|finding| (finding.code, finding.text))
        .collect()
}

fn owned(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(code, text)| ((*code).to_owned(), (*text).to_owned()))
        .collect()
}

#[test]
fn job_ids_from_the_language_service_fixture_are_rejected() {
    assert_eq!(
        codes_and_texts(
            include_str!("testdata/identifiers_and_job_graph/errors-job-id-format.yml"),
            "job-id"
        ),
        owned(&[
            ("invalid-job-id", "my.job"),
            ("invalid-job-id", "my%job"),
            ("invalid-job-id", "my^job"),
            ("invalid-job-id", ".myjob"),
            ("invalid-job-id", "0myjob"),
            ("invalid-job-id", "\" myjob\""),
            ("invalid-job-id", "\" \""),
            ("invalid-job-id", "-myjob"),
        ])
    );
    let findings = workflow_findings(
        include_str!("testdata/identifiers_and_job_graph/errors-job-id-format.yml"),
        "job-id",
    );
    assert_eq!(findings[0].message, "job id \"my.job\" contains \".\"");
    assert_eq!(
        findings[0].help.as_deref(),
        Some("an id holds only ASCII letters, digits, \"_\" and \"-\"")
    );
    assert_eq!(findings[6].message, "job id \" \" starts with U+0020");
    assert_eq!(
        findings[6].help.as_deref(),
        Some("an id starts with an ASCII letter or \"_\"")
    );
}

#[test]
fn job_ids_with_two_leading_underscores_are_reserved() {
    let findings = workflow_findings(
        include_str!("testdata/identifiers_and_job_graph/errors-job-id-leading-underscores.yml"),
        "job-id",
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "reserved-job-id-prefix", "__"),
            ("workflow.yml", "reserved-job-id-prefix", "__a"),
        ]
    );
    assert_eq!(
        findings[1].message,
        "job id \"__a\" starts with \"__\", a prefix GitHub Actions reserves for ids it generates"
    );
}

#[test]
fn job_ids_of_one_hundred_characters_are_too_long() {
    let accepted = "a".repeat(99);
    let rejected = "a".repeat(100);
    let findings = workflow_findings(
        &formatdoc!(
            r#"
                on: push
                jobs:
                  {accepted}:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
                  {rejected}:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#
        ),
        "job-id",
    );
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].text, rejected);
    assert_eq!(
        findings[0].message,
        format!(
            "job id \"{rejected}\" is 100 characters long, and GitHub Actions accepts ids of at most 99 characters"
        )
    );
    assert_eq!(findings[0].help, None);
}

#[test]
fn step_ids_from_the_language_service_fixture_are_rejected() {
    let findings = workflow_findings(
        include_str!("testdata/identifiers_and_job_graph/errors-step-id.yml"),
        "step-id",
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "duplicate-step-id", "my-step"),
            ("workflow.yml", "duplicate-step-id", "STEP1"),
            ("workflow.yml", "invalid-step-id", "_invalid$stuff"),
            ("workflow.yml", "invalid-step-id", "-invalid-step!"),
            ("workflow.yml", "reserved-step-id-prefix", "__"),
            ("workflow.yml", "reserved-step-id-prefix", "__a"),
        ]
    );
    assert_eq!(
        findings[1].message,
        "step id \"STEP1\" repeats the id \"step1\" of an earlier step"
    );
    assert_eq!(
        findings[1].help.as_deref(),
        Some("step ids in one sequence compare without case")
    );
    assert_eq!(
        findings[2].message,
        "step id \"_invalid$stuff\" contains \"$\""
    );
    assert_eq!(
        findings[2].help.as_deref(),
        Some("an id holds only ASCII letters, digits, \"_\" and \"-\"")
    );
}

#[test]
fn step_id_reports_job_steps_and_composite_action_steps() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - id: build
                    run: echo
                  - id: Build
                    run: echo
              other:
                runs-on: ubuntu-latest
                steps:
                  - id: build
                    run: echo
        "#},
    );
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - id: 1build
                  run: echo
                  shell: bash
                - id: ok
                  run: echo
                  shell: bash
                - id: OK
                  run: echo
                  shell: bash
        "#},
    );
    let findings = findings(&fixture.build(), "step-id");
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "duplicate-step-id", "Build"),
            ("action.yml", "invalid-step-id", "1build"),
            ("action.yml", "duplicate-step-id", "OK"),
        ]
    );
}

#[test]
fn an_empty_step_id_is_skipped_like_the_runner() {
    assert_eq!(
        workflow_findings(
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - id: ''
                        run: echo
                      - id: ''
                        run: echo
            "#},
            "step-id"
        ),
        []
    );
}

#[test]
fn an_empty_job_id_is_invalid() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              '':
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
        "job-id",
    );
    assert_eq!(texts(&findings), [("workflow.yml", "invalid-job-id", "''")]);
    assert_eq!(findings[0].message, "job id is empty");
}

#[test]
fn needs_on_unknown_jobs_from_the_language_service_fixture() {
    let findings = workflow_findings(
        include_str!("testdata/identifiers_and_job_graph/errors-job-needs-unknown-job.yml"),
        "job-needs",
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "needs-unknown-job", "two"),
            ("workflow.yml", "needs-unknown-job", "four"),
            ("workflow.yml", "needs-unknown-job", "five"),
        ]
    );
    assert_eq!(
        findings[0].message,
        "job \"one\" needs job \"two\", and the workflow has no job with that id"
    );
}

#[test]
fn needs_cycles_from_the_language_service_fixture() {
    let findings = workflow_findings(
        include_str!("testdata/identifiers_and_job_graph/errors-job-needs-cycle.yml"),
        "job-needs",
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "needs-dependency-cycle", "three"),
            ("workflow.yml", "needs-dependency-cycle", "two"),
        ]
    );
    assert_eq!(
        findings[0].message,
        "job \"two\" needs job \"three\", and \"three\" depends on itself through needs, so neither job starts"
    );
}

#[test]
fn a_job_waiting_on_a_cycle_never_starts() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              first:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
              waiting:
                needs: [first, looping]
                runs-on: ubuntu-latest
                steps:
                  - run: echo
              looping:
                needs: Looping
                runs-on: ubuntu-latest
                steps:
                  - run: echo
              blocked:
                needs: missing-parent
                runs-on: ubuntu-latest
                steps:
                  - run: echo
              downstream:
                needs: blocked
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
        "job-needs",
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "needs-dependency-cycle", "looping"),
            ("workflow.yml", "needs-dependency-cycle", "Looping"),
            ("workflow.yml", "needs-unknown-job", "missing-parent"),
            ("workflow.yml", "needs-job-that-never-starts", "blocked"),
        ]
    );
}

#[test]
fn needs_compare_job_ids_without_case() {
    assert_eq!(
        workflow_findings(
            indoc! {r#"
                on: push
                jobs:
                  Build:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
                  test:
                    needs: [build, BUILD]
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#},
            "job-needs"
        ),
        []
    );
}

#[test]
fn a_workflow_without_a_job_free_of_needs_has_no_entry_job() {
    let cycle = workflow_findings(
        include_str!("testdata/identifiers_and_job_graph/errors-job-needs-no-start-node.yml"),
        "workflow-entry-job",
    );
    assert_eq!(cycle.len(), 1);
    assert_eq!(cycle[0].code, "no-job-without-needs");
    assert_eq!(cycle[0].message, "every job has needs, so no job can start");
    assert_eq!(
        cycle[0].help.as_deref(),
        Some("give at least one job no needs")
    );
    let empty = workflow_findings(
        include_str!("testdata/identifiers_and_job_graph/errors-jobs-at-least-one.yml"),
        "workflow-entry-job",
    );
    assert_eq!(
        texts(&empty),
        [("workflow.yml", "no-job-without-needs", "{}")]
    );
    assert_eq!(empty[0].message, "jobs has no job");
    assert_eq!(
        empty[0].help.as_deref(),
        Some("a workflow needs at least one job without needs to start")
    );
    assert_eq!(
        workflow_findings(
            include_str!("testdata/identifiers_and_job_graph/errors-job-needs-cycle.yml"),
            "workflow-entry-job"
        ),
        []
    );
}
