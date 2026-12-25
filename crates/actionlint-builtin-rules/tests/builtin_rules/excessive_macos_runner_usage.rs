use indoc::{formatdoc, indoc};

use crate::common::{texts, workflow_findings};

const RULE: &str = "excessive-macos-runner-usage";

fn codes_and_texts(text: &str) -> Vec<(String, String)> {
    similar_asserts::assert_eq!(
        actual: texts(&workflow_findings(text, "syntax-check")),
        expected: [],
        "{text}"
    );
    workflow_findings(text, RULE)
        .into_iter()
        .map(|finding| (finding.code, finding.text))
        .collect()
}

fn superseded(text: &str) -> Vec<(String, String)> {
    vec![("superseded-pull-request-runs".to_owned(), text.to_owned())]
}

fn pull_request_workflow(before_jobs: &str, job_settings: &str) -> String {
    formatdoc! {r#"
        on: pull_request
        permissions: {{}}
        {before_jobs}jobs:
          test:
            {job_settings}strategy:
              matrix:
                os: [macos-15, macos-26]
            runs-on: ${{{{ matrix.os }}}}
            steps:
              - run: echo ok
    "#}
}

#[test]
fn the_go_fixtures_report_the_matrix_key_and_the_pull_request_trigger() {
    let matrix = workflow_findings(
        include_str!(
            "../../../../tests/fixtures/go-codes/excessive-macos-runner-usage/matrix-above-macos-job-limit.yml"
        ),
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: texts(&matrix),
        expected: [("workflow.yml", "matrix-above-macos-job-limit", "matrix")]
    );
    similar_asserts::assert_eq!(
        actual: (matrix[0].message.as_str(), matrix[0].help.as_deref()),
        expected: (
            "job \"test\" starts 6 macOS jobs in each \"push\" run, above the max-macos-jobs-per-matrix limit of 5",
            Some(
                "matrix axes \"go\" (3 values) and \"os\" (2 values) produce them, so remove macOS combinations with exclude or shorter axes, or raise max-macos-jobs-per-matrix"
            )
        )
    );
    let pull_request = workflow_findings(
        include_str!(
            "../../../../tests/fixtures/go-codes/excessive-macos-runner-usage/superseded-pull-request-runs.yml"
        ),
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: texts(&pull_request),
        expected: [("workflow.yml", "superseded-pull-request-runs", "pull_request")]
    );
    similar_asserts::assert_eq!(
        actual: (pull_request[0].message.as_str(), pull_request[0].help.as_deref()),
        expected: (
            "a new commit on a pull request starts another \"pull_request\" run, and the superseded run keeps 2 macOS jobs running",
            Some(
                "add workflow-level concurrency with group ${{ github.workflow }}-${{ github.event.pull_request.number || github.ref }} and cancel-in-progress: true"
            )
        )
    );
}

#[test]
fn a_concurrency_group_that_cancels_the_superseded_run_silences_the_pull_request_warning() {
    let cases = [
        (
            pull_request_workflow(
                "concurrency: { group: 'pr-${{ github.ref }}', cancel-in-progress: true }\n",
                "",
            ),
            vec![],
        ),
        (
            pull_request_workflow(
                "",
                "concurrency: { group: 'pr-${{ github.ref }}', cancel-in-progress: true }\n    ",
            ),
            vec![],
        ),
        (
            pull_request_workflow(
                "concurrency: { group: pr, cancel-in-progress: \"${{ github.event_name == 'pull_request' }}\" }\n",
                "",
            ),
            vec![],
        ),
        (
            pull_request_workflow(
                "concurrency: ${{ fromJSON('{\"group\":\"pr\",\"cancel-in-progress\":true}') }}\n",
                "",
            ),
            vec![],
        ),
        (
            pull_request_workflow(
                "concurrency: { group: 'pr-${{ github.run_id }}', cancel-in-progress: true }\n",
                "",
            ),
            superseded("pull_request"),
        ),
        (
            pull_request_workflow(
                "concurrency: ${{ fromJSON(format('{{\"group\":\"pr-{0}\",\"cancel-in-progress\":true}}', github.run_id)) }}\n",
                "",
            ),
            superseded("pull_request"),
        ),
        (
            pull_request_workflow(
                "concurrency: { group: pr, cancel-in-progress: false }\n",
                "",
            ),
            superseded("pull_request"),
        ),
        (
            pull_request_workflow("concurrency: pr\n", ""),
            superseded("pull_request"),
        ),
        (
            pull_request_workflow("concurrency: ${{ 'pr' }}\n", ""),
            superseded("pull_request"),
        ),
        (
            pull_request_workflow("concurrency: ${{ fromJSON(vars.CONCURRENCY) }}\n", ""),
            vec![],
        ),
        (
            pull_request_workflow(
                "concurrency: { group: pr, cancel-in-progress: \"${{ vars.CANCEL }}\" }\n",
                "",
            ),
            vec![],
        ),
        (
            pull_request_workflow(
                "concurrency: { group: 'pr-${{ github.head_ref }}-${{ github.run_id }}', cancel-in-progress: true }\n",
                "",
            ),
            vec![],
        ),
        (
            pull_request_workflow(
                "concurrency: { group: '${{ github.workflow }}-${{ github.run_id }}-${{ github.run_number }}', cancel-in-progress: true }\n",
                "",
            ),
            vec![],
        ),
        (
            pull_request_workflow(
                "concurrency: { group: '${{ github.workflow }}-${{ github.run_number }}', cancel-in-progress: true }\n",
                "",
            ),
            superseded("pull_request"),
        ),
    ];
    for (text, expected) in cases {
        similar_asserts::assert_eq!(actual: codes_and_texts(&text), expected: expected, "{text}");
    }
}

#[test]
fn the_pull_request_warning_counts_hosted_macos_jobs_that_run_on_each_new_commit() {
    let cases = [
        (pull_request_workflow("", "if: false\n    "), vec![]),
        (
            pull_request_workflow("", "if: ${{ github.event_name == 'push' }}\n    "),
            vec![],
        ),
        (
            pull_request_workflow("", "if: ${{ github.actor == 'me' }}\n    "),
            vec![],
        ),
        (
            indoc! {r#"
                on: { pull_request: { types: [opened] } }
                jobs:
                  test:
                    strategy:
                      matrix:
                        os: [macos-15, macos-26]
                    runs-on: ${{ matrix.os }}
                    steps:
                      - run: echo ok
            "#}
            .to_owned(),
            vec![],
        ),
        (
            indoc! {r#"
                on: { pull_request_target: { types: [opened, synchronize] } }
                jobs:
                  test:
                    strategy:
                      matrix:
                        os: [macos-15, macos-26]
                    runs-on: ${{ matrix.os }}
                    steps:
                      - run: echo ok
            "#}
            .to_owned(),
            superseded("pull_request_target"),
        ),
        (
            indoc! {r#"
                on: pull_request
                jobs:
                  one:
                    runs-on: macos-15
                    steps:
                      - run: echo ok
                  two:
                    runs-on: [macos-26]
                    steps:
                      - run: echo ok
                  linux:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo ok
                  self-hosted:
                    runs-on: [self-hosted, macos]
                    steps:
                      - run: echo ok
            "#}
            .to_owned(),
            superseded("pull_request"),
        ),
        (
            indoc! {r#"
                on: pull_request
                jobs:
                  one:
                    runs-on: macos-15
                    steps:
                      - run: echo ok
                  self-hosted:
                    runs-on: [self-hosted, macos]
                    steps:
                      - run: echo ok
            "#}
            .to_owned(),
            vec![],
        ),
    ];
    for (text, expected) in cases {
        similar_asserts::assert_eq!(actual: codes_and_texts(&text), expected: expected, "{text}");
    }
}

#[test]
fn a_matrix_above_the_limit_is_reported_for_the_events_that_reach_the_job() {
    let matrix_job = |condition: &str, exclude: &str| {
        formatdoc! {r#"
            on: [push, workflow_dispatch]
            jobs:
              test:
                {condition}strategy:
                  matrix:
                    os: [macos-15, macos-26]
                    go: ['1.24', '1.25', '1.26']
                    {exclude}
                runs-on: ${{{{ matrix.os }}}}
                steps:
                  - run: echo ok
        "#}
    };
    let messages = |text: &str| -> Vec<String> {
        workflow_findings(text, RULE)
            .into_iter()
            .map(|finding| finding.message)
            .collect()
    };
    similar_asserts::assert_eq!(
        actual: messages(&matrix_job("", "")),
        expected: [
            "job \"test\" starts 6 macOS jobs in each \"push\" or \"workflow_dispatch\" run, above the max-macos-jobs-per-matrix limit of 5"
        ]
    );
    similar_asserts::assert_eq!(
        actual: messages(&matrix_job("if: github.event_name == 'push'\n    ", "")),
        expected: [
            "job \"test\" starts 6 macOS jobs in each \"push\" run, above the max-macos-jobs-per-matrix limit of 5"
        ]
    );
    similar_asserts::assert_eq!(
        actual: messages(&matrix_job("if: github.event_name == 'schedule'\n    ", "")),
        expected: Vec::<String>::new()
    );
    similar_asserts::assert_eq!(
        actual: messages(&matrix_job("", "exclude: [{ os: macos-15, go: '1.24' }]")),
        expected: Vec::<String>::new()
    );
    similar_asserts::assert_eq!(
        actual: messages(&matrix_job("if: false\n    ", "")),
        expected: Vec::<String>::new()
    );
    similar_asserts::assert_eq!(
        actual: messages(&matrix_job("if: ${{ 'false' }}\n    ", "")),
        expected: Vec::<String>::new()
    );
    similar_asserts::assert_eq!(
        actual: messages(&matrix_job("if: ${{ false && ( }}\n    ", "")),
        expected: [
            "job \"test\" starts 6 macOS jobs in each \"push\" or \"workflow_dispatch\" run, above the max-macos-jobs-per-matrix limit of 5"
        ]
    );
    similar_asserts::assert_eq!(
        actual: messages(&matrix_job("if: \"${{ github.event_name }} == push\"\n    ", "")),
        expected: [
            "job \"test\" starts 6 macOS jobs in each \"push\" or \"workflow_dispatch\" run, above the max-macos-jobs-per-matrix limit of 5"
        ]
    );
}

#[test]
fn the_help_names_the_matrix_axes_or_include_entries_that_add_the_macos_jobs() {
    let one_axis = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                strategy:
                  matrix:
                    xcode: ['16.0', '16.1', '16.2', '16.3', '16.4', '26.0']
                runs-on: macos-15
                steps:
                  - run: echo ok
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: one_axis
            .iter()
            .map(|finding| finding.help.as_deref())
            .collect::<Vec<_>>(),
        expected: [Some(
            "matrix axis \"xcode\" (6 values) produces them, so remove macOS combinations with exclude or shorter axes, or raise max-macos-jobs-per-matrix"
        )]
    );
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                strategy:
                  matrix:
                    include:
                      - { os: macos-15, name: a }
                      - { os: macos-15, name: b }
                      - { os: macos-15, name: c }
                      - { os: macos-15, name: d }
                      - { os: macos-15, name: e }
                      - { os: macos-15, name: f }
                runs-on: ${{ matrix.os }}
                steps:
                  - run: echo ok
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| finding.help.as_deref())
            .collect::<Vec<_>>(),
        expected: [Some(
            "matrix include entries produce them, so remove macOS combinations with exclude or shorter axes, or raise max-macos-jobs-per-matrix"
        )]
    );
}
