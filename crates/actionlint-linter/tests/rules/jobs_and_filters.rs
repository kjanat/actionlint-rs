use crate::common::texts;
use crate::common::workflow_findings;
use indoc::formatdoc;
use indoc::indoc;

fn job(body: &str) -> String {
    formatdoc!(
        r#"
        on: push
        jobs:
          test:
        {body}    steps:
              - run: echo
    "#
    )
}

#[test]
fn an_empty_filter_pattern_is_one_syntax_check_finding() {
    similar_asserts::assert_eq!(
        actual: crate::common::rule_code_and_text_of_every_workflow_finding(indoc! {r#"
            on:
              push:
                paths: ['', 'src/**']
            permissions: {}
            jobs:
              test:
                runs-on: ubuntu-latest
                timeout-minutes: 5
                steps:
                  - run: echo
        "#}),
        expected: [(
            "syntax-check".to_owned(),
            "empty-string".to_owned(),
            "''".to_owned()
        )]
    );
}

#[test]
fn glob_reports_pattern_problems_at_their_source_characters() {
    let findings = workflow_findings(
        indoc! {r#"
            on:
              push:
                branches: ['feature/[z-a]', 'ok']
                paths: ['/src']
              workflow_run:
                workflows: ['!Build']
                types: [completed]
              pull_request:
                branches-ignore: ['!main']
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
        "glob",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("workflow.yml", "invalid-filter-pattern", "a"),
            ("workflow.yml", "filter-pattern-that-matches-nothing", "/"),
            ("workflow.yml", "no-including-filter-pattern", "['!Build']"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "branches pattern has the range \"z\"-\"a\" the wrong way around"
    );
    similar_asserts::assert_eq!(
        actual: findings[1].message,
        expected: "paths pattern starts with \"/\", so it never matches a changed file path"
    );
    similar_asserts::assert_eq!(actual: findings[1].help, expected: None);
    similar_asserts::assert_eq!(
        actual: findings[2].message,
        expected: "every workflows pattern starts with \"!\", so workflows never matches anything"
    );
    similar_asserts::assert_eq!(
        actual: findings[2].help.as_deref(),
        expected: None
    );
}

#[test]
fn glob_reports_patterns_that_match_nothing_and_keeps_unusual_patterns_that_github_matches() {
    let findings = workflow_findings(
        indoc! {r#"
            on:
              push:
                branches: ['probe/**', "a\nb"]
                tags: ['v1..2', '+', '!', '[1]']
                paths-ignore: [' docs/**', "x\ny", 'docs/']
              workflow_run:
                workflows: [Build, "a\nb"]
                types: [completed]
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
        "glob",
    );
    let matches_nothing = "filter-pattern-that-matches-nothing";
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| {
                (
                    finding.code.as_str(),
                    finding.message.as_str(),
                    finding.help.as_deref(),
                )
            })
            .collect::<Vec<_>>(),
        expected: [
            (
                matches_nothing,
                "branches pattern has the line break U+000A in it, so it never matches a branch",
                None
            ),
            (
                matches_nothing,
                "tags pattern has \".\", and branch and tag names can't have \"..\", so it never matches a tag",
                None
            ),
            (
                matches_nothing,
                "tags pattern is only \"+\", so it never matches a tag",
                None
            ),
            (
                matches_nothing,
                "tags pattern has nothing after \"!\", so it never matches a tag",
                None
            ),
            (
                matches_nothing,
                "paths-ignore pattern ends with \"/\", so it never matches a changed file path",
                None
            ),
        ]
    );
}

/// GitHub folds a literal expression in a filter and rejects the empty value.
///
/// ```yaml
/// on:
///   workflow_run:
///     workflows: ["${{ '' }}"]
/// ```
///
/// GitHub said "Unexpected value ''" at the value.
#[test]
fn an_empty_filter_pattern_is_reported_once_as_an_empty_string() {
    let workflow = indoc! {r#"
        on:
          workflow_run:
            workflows: ["${{ '' }}"]
            types: [completed]
          push:
            branches: ['']
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#};
    similar_asserts::assert_eq!(
        actual: crate::common::rule_code_and_text_of_every_workflow_finding(workflow)
            .into_iter()
            .filter(|(_, _, text)| text == "\"${{ '' }}\"" || text == "''")
            .collect::<Vec<_>>(),
        expected: [
            (
                "syntax-check".to_owned(),
                "empty-string".to_owned(),
                "\"${{ '' }}\"".to_owned()
            ),
            (
                "syntax-check".to_owned(),
                "empty-string".to_owned(),
                "''".to_owned()
            ),
        ]
    );
    similar_asserts::assert_eq!(actual: workflow_findings(workflow, "glob"), expected: []);
}

#[test]
fn glob_accepts_negations_after_an_including_pattern() {
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            indoc! {r#"
                on:
                  push:
                    branches: ['releases/**', '!releases/**-alpha']
                    tags-ignore: ['!v1']
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#},
            "glob"
        ),
        expected: []
    );
}

#[test]
fn matrix_empty_vector_from_the_language_service_fixture() {
    let findings = workflow_findings(
        include_str!("testdata/jobs_and_filters/errors-matrix-empty-vector.yml"),
        "matrix",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("workflow.yml", "empty-matrix-vector", "[]")]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "matrix \"os\" has no values"
    );
}

#[test]
fn matrix_accepts_the_language_service_matrix_fixture() {
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            include_str!("testdata/jobs_and_filters/matrix-basic.yml"),
            "matrix"
        ),
        expected: []
    );
}

#[test]
fn matrix_reports_entries_the_runner_rejects() {
    let findings = workflow_findings(
        &job(concat!(
            "    runs-on: ubuntu-latest\n",
            "    strategy:\n",
            "      matrix:\n",
            "        os: [linux, Linux, linux]\n",
            "        node: [18, 20]\n",
            "        include:\n",
            "          - {}\n",
            "          - os: windows\n",
            "        exclude:\n",
            "          - {}\n",
            "          - OS: LINUX\n",
            "          - arch: arm\n",
            "          - node: 16\n",
            "          - node: '18'\n",
        )),
        "matrix",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("workflow.yml", "duplicate-matrix-value", "linux"),
            ("workflow.yml", "empty-matrix-include-entry", "{}"),
            ("workflow.yml", "empty-matrix-exclude-entry", "{}"),
            ("workflow.yml", "unknown-matrix-exclude-key", "arch"),
            ("workflow.yml", "exclude-matches-no-combination", "16"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[3].message,
        expected: "exclude key \"arch\" isn't in the matrix"
    );
    similar_asserts::assert_eq!(
        actual: findings[3].help.as_deref(),
        expected: Some("the keys are \"os\", \"node\"")
    );
    similar_asserts::assert_eq!(
        actual: findings[4].message,
        expected: "exclude value 16 isn't in matrix \"node\", so it excludes nothing"
    );
}

#[test]
fn matrix_names_an_exclude_mapping_or_sequence_that_matches_no_value_of_its_vector() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                strategy:
                  matrix:
                    os:
                      - { runner: ubuntu-latest }
                      - [ubuntu, latest]
                    exclude:
                      - os: { RUNNER: UBUNTU-LATEST }
                      - os: { runner: { name: ubuntu-latest } }
                      - os: [ubuntu, { version: "22.04" }]
                steps:
                  - run: echo
        "#},
        "matrix",
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (finding.code.as_str(), finding.message.as_str()))
            .collect::<Vec<_>>(),
        expected: [
            (
                "exclude-matches-no-combination",
                "exclude value {\"runner\": {\"name\": \"ubuntu-latest\"}} isn't in matrix \"os\", so it excludes nothing",
            ),
            (
                "exclude-matches-no-combination",
                "exclude value [\"ubuntu\", {\"version\": \"22.04\"}] isn't in matrix \"os\", so it excludes nothing",
            ),
        ]
    );
}

#[test]
fn matrix_accepts_an_exclude_value_that_an_expression_can_make_match() {
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            indoc! {r#"
                on: push
                jobs:
                  expression-in-the-exclude-value:
                    runs-on: ubuntu-latest
                    strategy:
                      matrix:
                        os: [ubuntu, windows]
                        exclude:
                          - os: ${{ github.ref_name }}
                    steps:
                      - run: echo
                  expression-in-the-vector-value:
                    runs-on: ubuntu-latest
                    strategy:
                      matrix:
                        os: ['${{ github.ref_name }}']
                        exclude:
                          - os: windows
                    steps:
                      - run: echo
            "#},
            "matrix",
        ),
        expected: []
    );
}

#[test]
fn matrix_needs_a_vector_or_an_include_entry() {
    let findings = workflow_findings(
        &job(concat!(
            "    runs-on: ubuntu-latest\n",
            "    strategy:\n",
            "      matrix:\n",
            "        include: []\n",
        )),
        "matrix",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("workflow.yml", "matrix-without-vector", "include: []")]
    );
    for accepted in [
        concat!("      matrix:\n", "        include: [{os: linux}]\n",),
        concat!("      matrix:\n", "        ${{ inputs.key }}: [a]\n",),
        "      matrix: ${{ fromJSON(inputs.matrix) }}\n",
        concat!(
            "      matrix:\n",
            "        os: ${{ fromJSON(inputs.list) }}\n",
            "        exclude: [{os: x}]\n",
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: workflow_findings(
                &job(&formatdoc!(
                    r#"
                            runs-on: ubuntu-latest
                            strategy:
                        {accepted}"#
                )),
                "matrix"
            ),
            expected: [],
            "{accepted}"
        );
    }
}

#[test]
fn container_image_reports_job_containers_and_services() {
    let findings = workflow_findings(
        include_str!("testdata/jobs_and_filters/job-container-missing-image.yml"),
        "container-image",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "container-without-image",
                "options: someoption"
            ),
            (
                "workflow.yml",
                "container-without-image",
                "options: someoption"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| finding.message.as_str())
            .collect::<Vec<_>>(),
        expected: [
            "job container has no image",
            "service container \"nginx\" has no image",
        ]
    );
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            indoc! {r#"
                on: push
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    container:
                      image: ''
                    steps:
                      - run: echo
            "#},
            "container-image"
        ),
        expected: []
    );
}

#[test]
fn container_image_reports_an_empty_image_after_the_docker_prefix() {
    let findings = workflow_findings(
        &job(concat!(
            "    runs-on: ubuntu-latest\n",
            "    container: docker://\n",
            "    services:\n",
            "      empty: ''\n",
            "      prefixed:\n",
            "        image: docker://\n",
            "      named: redis\n",
            "      templated:\n",
            "        image: ${{ inputs.image }}\n",
        )),
        "container-image",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "empty-image-after-docker-prefix",
                "docker://"
            ),
            ("workflow.yml", "container-without-image", "''"),
            (
                "workflow.yml",
                "empty-image-after-docker-prefix",
                "docker://"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            include_str!("testdata/jobs_and_filters/job-services.yml"),
            "container-image"
        ),
        expected: []
    );
}

#[test]
fn credentials_reports_passwords_written_in_job_containers_and_services() {
    let findings = workflow_findings(
        &job(concat!(
            "    runs-on: ubuntu-latest\n",
            "    container:\n",
            "      image: ghcr.io/owner/image\n",
            "      credentials:\n",
            "        username: user\n",
            "        password: plaintext\n",
            "    services:\n",
            "      cache:\n",
            "        image: redis\n",
            "        credentials:\n",
            "          username: user\n",
            "          password: hunter2\n",
            "      database:\n",
            "        image: postgres\n",
            "        credentials:\n",
            "          username: user\n",
            "          password: ${{ secrets.PASSWORD }}\n",
        )),
        "credentials",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("workflow.yml", "hardcoded-container-password", "plaintext"),
            ("workflow.yml", "hardcoded-container-password", "hunter2"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[1].message,
        expected: "anyone who can read this file can read the registry password of service container \"cache\""
    );
    similar_asserts::assert_eq!(
        actual: findings[1].help.as_deref(),
        expected: Some("put it in a secret and write secrets.<name> here")
    );
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            include_str!("testdata/jobs_and_filters/job-services.yml"),
            "credentials"
        ),
        expected: []
    );
}

#[test]
fn credentials_warns_about_registry_credentials_with_only_a_username_or_only_a_password() {
    let findings = workflow_findings(
        include_str!("testdata/jobs_and_filters/registry-credentials-halves.yml"),
        "credentials",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "incomplete-registry-credentials",
                "username: probe"
            ),
            (
                "workflow.yml",
                "incomplete-registry-credentials",
                "password: ${{ secrets.REGISTRY_PASSWORD }}"
            ),
            (
                "workflow.yml",
                "incomplete-registry-credentials",
                indoc! {r#"
                    username: ${{ vars.REGISTRY_USER }}
                              password: """#}
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "the job container has only a username for the registry, so the image is pulled without a login"
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: None
    );
    similar_asserts::assert_eq!(
        actual: findings[1].message,
        expected: "service container \"password-only\" has only a password for the registry, so the image is pulled without a login"
    );
    similar_asserts::assert_eq!(
        actual: findings[1].help.as_deref(),
        expected: None
    );
}

#[test]
fn container_runner_requires_linux_with_a_docker_daemon() {
    let on = |runs_on: &str| {
        workflow_findings(
            &job(&format!(
                concat!(
                    "    runs-on: {runs_on}\n",
                    "    container: alpine:3\n",
                    "    services:\n",
                    "      cache: redis\n",
                ),
                runs_on = runs_on
            )),
            "container-runner",
        )
    };
    let windows = on("windows-latest");
    similar_asserts::assert_eq!(
        actual: texts(&windows),
        expected: [
            (
                "workflow.yml",
                "container-on-runner-without-linux",
                "alpine:3"
            ),
            ("workflow.yml", "container-on-runner-without-linux", "cache"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: windows[0].message,
        expected: "job container needs Linux, this job runs on Windows"
    );
    similar_asserts::assert_eq!(
        actual: on("[self-hosted, macos]")[1].message,
        expected: "service container \"cache\" needs Linux, this job runs on macOS"
    );
    let slim = on("ubuntu-slim");
    similar_asserts::assert_eq!(actual: slim[0].code, expected: "container-on-runner-without-docker-daemon");
    similar_asserts::assert_eq!(
        actual: slim[0].message,
        expected: "job container needs a running Docker daemon, ubuntu-slim has none"
    );
    for accepted in [
        "ubuntu-latest",
        "[self-hosted, linux]",
        "self-hosted",
        "${{ matrix.os }}",
        "[ubuntu-latest, windows-latest]",
    ] {
        similar_asserts::assert_eq!(actual: on(accepted), expected: [], "{accepted}");
    }
}

/// GitHub ran a job with a null `container` on ubuntu-slim:
///
/// ```yaml
/// runs-on: ubuntu-slim
/// container:
/// ```
#[test]
fn container_runner_ignores_a_null_or_empty_job_container() {
    for container in ["    container:\n", "    container: ''\n"] {
        similar_asserts::assert_eq!(
            actual: workflow_findings(
                &job(&format!("    runs-on: ubuntu-slim\n{container}")),
                "container-runner",
            ),
            expected: [],
            "{container}"
        );
    }
}

#[test]
fn runner_group_names_from_the_language_service_fixture() {
    let findings = workflow_findings(
        include_str!("testdata/jobs_and_filters/errors-job-runs-on-group-invalid-prefix.yml"),
        "runner-label",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "invalid-runner-group-name",
                "ent/org/my-group"
            ),
            ("workflow.yml", "invalid-runner-group-name", "asdf/my-group"),
            ("workflow.yml", "invalid-runner-group-name", "ent/"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[2].message,
        expected: "runner group \"ent/\" has no name after \"ent/\""
    );
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            &job(concat!(
                "    runs-on:\n",
                "      group: organization/runners\n",
            )),
            "runner-label"
        ),
        expected: []
    );
}

#[test]
fn runner_labels_of_different_images_conflict() {
    let findings = workflow_findings(
        &job("    runs-on: [ubuntu-latest, self-hosted, Windows-latest, linux]\n"),
        "runner-label",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [(
            "workflow.yml",
            "conflicting-runner-labels",
            "Windows-latest"
        )]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "one job can't run on both \"Windows-latest\" and \"ubuntu-latest\""
    );
    similar_asserts::assert_eq!(
        actual: findings[0].help.as_deref(),
        expected: Some("use a matrix to run the job on each")
    );
    for accepted in [
        "[self-hosted, linux, x64]",
        "[ubuntu-latest, ubuntu-24.04]",
        "{group: runners, labels: [macos, macos-15]}",
        "[macos, my-custom-label]",
    ] {
        similar_asserts::assert_eq!(
            actual: workflow_findings(&job(&format!("    runs-on: {accepted}\n")), "runner-label"),
            expected: [],
            "{accepted}"
        );
    }
}

#[test]
fn runner_labels_from_matrix_values_conflict_with_fixed_labels() {
    let findings = workflow_findings(
        include_str!("testdata/jobs_and_filters/runner-labels-from-matrix.yml"),
        "runner-label",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "conflicting-runner-labels",
                "windows-latest"
            ),
            ("workflow.yml", "conflicting-runner-labels", "macos-latest"),
            ("workflow.yml", "conflicting-runner-labels", "windows"),
            ("workflow.yml", "conflicting-runner-labels", "macos-15"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "one job can't run on both \"windows-latest\" from ${{ matrix.os }} and \"ubuntu-latest\""
    );
}

#[test]
fn concurrency_group_reports_workflow_and_job_blocks() {
    let long = "g".repeat(401);
    let findings = workflow_findings(
        &formatdoc!(
            r#"
                on: push
                concurrency: ''
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    concurrency: {long}
                    steps:
                      - run: echo
                  other:
                    runs-on: ubuntu-latest
                    concurrency:
                      group: ${{{{ github.ref }}}}
                    steps:
                      - run: echo
            "#
        ),
        "concurrency-group",
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            ("workflow.yml", "missing-concurrency-group", "''"),
            ("workflow.yml", "concurrency-group-too-long", long.as_str()),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[1].message,
        expected: "concurrency group has 401 characters, the maximum is 400"
    );
    similar_asserts::assert_eq!(actual: findings[1].help, expected: None);
}

#[test]
fn a_concurrency_mapping_without_group_is_left_to_the_syntax_check() {
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            indoc! {r#"
                on: push
                concurrency:
                  cancel-in-progress: true
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#},
            "concurrency-group"
        ),
        expected: []
    );
}

#[test]
fn an_empty_runs_on_list_is_reported_as_a_job_without_a_runner() {
    let job = |runs_on: &str| {
        formatdoc!(
            r#"
            on: push
            jobs:
              test:
                runs-on: {runs_on}
                steps:
                  - run: echo
        "#
        )
    };
    let findings = workflow_findings(&job("[]"), "runner-label");
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [("workflow.yml", "empty-runner-label-list", "[]")]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "runs-on has no label, so the job never starts"
    );
    similar_asserts::assert_eq!(
        actual: workflow_findings(&job("[ubuntu-latest]"), "runner-label"),
        expected: []
    );
    similar_asserts::assert_eq!(
        actual: actionlint_linter::rules::EMPTY_RUNNER_LABEL_LIST.default_severity,
        expected: actionlint_diagnostics::Severity::Warning
    );
}

/// GitHub run 49587791770 reported `queue: max` with `cancel-in-progress: true` at the `queue`
/// value.
#[test]
fn queue_max_with_cancel_in_progress_is_rejected_at_the_queue_value() {
    let concurrency = |queue: &str, cancel: &str| {
        formatdoc!(
            r#"
                on: push
                concurrency:
                  group: g
                  queue: {queue}
                  cancel-in-progress: {cancel}
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#
        )
    };
    let findings = workflow_findings(&concurrency("max", "true"), "concurrency-group");
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [(
            "workflow.yml",
            "queue-maximum-with-cancel-in-progress",
            "max"
        )]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "queue: max and cancel-in-progress: true can't be used together"
    );
    for (queue, cancel) in [("max", "false"), ("single", "true")] {
        similar_asserts::assert_eq!(
            actual: workflow_findings(&concurrency(queue, cancel), "concurrency-group"),
            expected: [],
            "{queue} {cancel}"
        );
    }
    similar_asserts::assert_eq!(
        actual: workflow_findings(
            indoc! {r#"
                on: push
                concurrency:
                  group: g
                  queue: ${{ vars.QUEUE }}
                  cancel-in-progress: true
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#},
            "concurrency-group"
        ),
        expected: []
    );
}

#[test]
fn an_empty_service_image_and_an_empty_concurrency_are_each_reported_once_by_their_own_rule() {
    let service = |service: &str| {
        job(&format!(
            concat!(
                "    runs-on: ubuntu-latest\n",
                "    services: {{x: {service}}}\n",
            ),
            service = service
        ))
    };
    let cases = [
        (
            service("''"),
            vec![("container-image", "container-without-image")],
        ),
        (
            service("{image: ''}"),
            vec![("container-image", "container-without-image")],
        ),
        (
            indoc! {r#"
                on: push
                concurrency: ''
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#}
            .to_owned(),
            vec![("concurrency-group", "missing-concurrency-group")],
        ),
        (
            indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    concurrency: ''
                    steps:
                      - run: echo
            "#}
            .to_owned(),
            vec![("concurrency-group", "missing-concurrency-group")],
        ),
        (
            indoc! {r#"
                on: push
                concurrency:
                  group: ${{ '' }}
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#}
            .to_owned(),
            vec![("concurrency-group", "missing-concurrency-group")],
        ),
    ];
    similar_asserts::assert_eq!(
        actual: cases
            .iter()
            .map(|(workflow, _)| {
                let findings_at_the_empty_value =
                    crate::common::rule_code_and_text_of_every_workflow_finding(workflow)
                        .into_iter()
                        .filter(|(_, _, text)| text == "''" || text == "${{ '' }}")
                        .map(|(rule, code, _)| (rule, code))
                        .collect::<Vec<_>>();
                (workflow.as_str(), findings_at_the_empty_value)
            })
            .collect::<Vec<_>>(),
        expected: cases
            .iter()
            .map(|(workflow, findings)| {
                (
                    workflow.as_str(),
                    findings
                        .iter()
                        .map(|(rule, code)| ((*rule).to_owned(), (*code).to_owned()))
                        .collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>()
    );
}

fn workflow_with_snapshot_version(version: &str) -> String {
    formatdoc!(
        r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            snapshot:
              image-name: build-image
              version: {version}
            steps:
              - run: echo
    "#
    )
}

#[test]
fn snapshot_version_pattern_reports_pattern_syntax_defects_at_their_source_characters() {
    let cases: [(&str, &[(&str, &str)]); 13] = [
        ("'2.*'", &[]),
        ("'2.[0-9]'", &[]),
        ("'2.1'", &[]),
        ("${{ vars.IMAGE_VERSION }}", &[]),
        ("'v1..2'", &[]),
        ("'v[0-'", &[("invalid-snapshot-version-pattern", "-")]),
        ("'v[0-9'", &[("invalid-snapshot-version-pattern", "9")]),
        ("'v[]'", &[("invalid-snapshot-version-pattern", "]")]),
        ("'v[9-0]'", &[("invalid-snapshot-version-pattern", "0")]),
        ("'v[a-9]'", &[("invalid-snapshot-version-pattern", "9")]),
        ("'v[_1]'", &[("invalid-snapshot-version-pattern", "_")]),
        ("'2.*+'", &[("invalid-snapshot-version-pattern", "+")]),
        ("'2.*?'", &[("invalid-snapshot-version-pattern", "?")]),
    ];
    similar_asserts::assert_eq!(
        actual: cases
            .iter()
            .map(|(version, _)| {
                let findings = workflow_findings(
                    &workflow_with_snapshot_version(version),
                    "snapshot-version-pattern",
                );
                let codes_and_texts: Vec<(String, String)> = findings
                    .into_iter()
                    .map(|finding| (finding.code, finding.text))
                    .collect();
                (*version, codes_and_texts)
            })
            .collect::<Vec<_>>(),
        expected: cases
            .iter()
            .map(|(version, expected)| {
                let codes_and_texts: Vec<(String, String)> = expected
                    .iter()
                    .map(|(code, text)| ((*code).to_owned(), (*text).to_owned()))
                    .collect();
                (*version, codes_and_texts)
            })
            .collect::<Vec<_>>()
    );
}

#[test]
fn snapshot_version_pattern_states_that_github_rejects_the_file_and_names_the_valid_syntax() {
    let findings = workflow_findings(
        &workflow_with_snapshot_version("'v[9-0]'"),
        "snapshot-version-pattern",
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| (finding.message.as_str(), finding.help.as_deref()))
            .collect::<Vec<_>>(),
        expected: [(
            "snapshot.version has the range \"9\"-\"0\" the wrong way around",
            None,
        )]
    );
}
