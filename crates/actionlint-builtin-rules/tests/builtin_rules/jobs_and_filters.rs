use crate::common::{texts, workflow_findings};
use indoc::{formatdoc, indoc};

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
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "invalid-filter-pattern", "a"),
            ("workflow.yml", "filter-pattern-that-matches-nothing", "/"),
            ("workflow.yml", "no-including-filter-pattern", "workflows"),
        ]
    );
    assert_eq!(
        findings[0].message,
        "branches pattern has the range U+007A-U+0061 with its start after its end"
    );
    assert_eq!(
        findings[1].message,
        "paths pattern starts with \"/\", so it matches no changed file path"
    );
    assert_eq!(findings[1].help, None);
    assert_eq!(
        findings[2].message,
        "every workflows pattern starts with \"!\", so workflows selects nothing"
    );
    assert_eq!(
        findings[2].help.as_deref(),
        Some("add a pattern without \"!\"")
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
    let messages: Vec<(&str, Option<&str>)> = findings
        .iter()
        .map(|finding| (finding.message.as_str(), finding.help.as_deref()))
        .collect();
    assert_eq!(
        messages,
        [
            (
                "branches pattern contains the line break U+000A, so it matches no branch",
                None
            ),
            (
                "tags pattern has U+002E, and Git reference names cannot contain \"..\", so it matches no tag",
                None
            ),
            ("tags pattern is only \"+\", so it matches no tag", None),
            (
                "tags pattern has nothing after \"!\", so it matches no tag",
                None
            ),
            (
                "paths-ignore pattern ends with \"/\", so it matches no changed file path",
                None
            ),
        ]
    );
    assert!(
        findings
            .iter()
            .all(|finding| finding.code == "filter-pattern-that-matches-nothing")
    );
}

#[test]
fn glob_accepts_negations_after_an_including_pattern() {
    assert_eq!(
        workflow_findings(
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
        []
    );
}

#[test]
fn matrix_empty_vector_from_the_language_service_fixture() {
    let findings = workflow_findings(
        include_str!("testdata/jobs_and_filters/errors-matrix-empty-vector.yml"),
        "matrix",
    );
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "empty-matrix-vector", "[]")]
    );
    assert_eq!(
        findings[0].message,
        "matrix vector \"os\" has no values, and GitHub Actions rejects an empty vector"
    );
}

#[test]
fn matrix_accepts_the_language_service_matrix_fixture() {
    assert_eq!(
        workflow_findings(
            include_str!("testdata/jobs_and_filters/matrix-basic.yml"),
            "matrix"
        ),
        []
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
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "duplicate-matrix-value", "linux"),
            ("workflow.yml", "empty-matrix-include-entry", "{}"),
            ("workflow.yml", "empty-matrix-exclude-entry", "{}"),
            ("workflow.yml", "unknown-matrix-exclude-key", "arch"),
            ("workflow.yml", "exclude-matches-no-combination", "16"),
        ]
    );
    assert_eq!(
        findings[3].message,
        "matrix exclude key \"arch\" names no matrix vector"
    );
    assert_eq!(
        findings[3].help.as_deref(),
        Some("the vectors are \"os\", \"node\"")
    );
    assert_eq!(
        findings[4].message,
        "matrix exclude value 16 matches no value of vector \"node\" and excludes nothing"
    );
}

#[test]
fn matrix_exclude_compares_each_filter_leaf_with_the_runner_equality() {
    let findings = workflow_findings(
        include_str!("testdata/jobs_and_filters/matrix-exclude-filter-leaves.yml"),
        "matrix",
    );
    let code = "exclude-matches-no-combination";
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", code, "\"ubuntu-latest\""),
            ("workflow.yml", code, "[\"ubuntu-latest\"]"),
            ("workflow.yml", code, "{ runner: { name: ubuntu-latest } }"),
            ("workflow.yml", code, "{ runner: windows-latest }"),
            ("workflow.yml", code, "[[ubuntu-latest]]"),
            ("workflow.yml", code, "[macos, latest]"),
            ("workflow.yml", code, "[ubuntu, \"22.04\"]"),
            ("workflow.yml", code, "[ubuntu, { version: \"22.04\" }]"),
            ("workflow.yml", code, "{ first: ubuntu }"),
            ("workflow.yml", code, "[windows]"),
        ]
    );
    assert_eq!(
        findings[2].message,
        "matrix exclude value {\"runner\": {\"name\": \"ubuntu-latest\"}} matches no value of vector \"os\" and excludes nothing"
    );
    assert_eq!(
        findings[7].message,
        "matrix exclude value [\"ubuntu\", {\"version\": \"22.04\"}] matches no value of vector \"pair\" and excludes nothing"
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
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "matrix-without-vector", "include: []")]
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
        assert_eq!(
            workflow_findings(
                &job(&formatdoc!(
                    r#"
                            runs-on: ubuntu-latest
                            strategy:
                        {accepted}"#
                )),
                "matrix"
            ),
            [],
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
    assert_eq!(
        texts(&findings),
        [
            (
                "workflow.yml",
                "job-container-mapping-without-image-key",
                "options: someoption"
            ),
            (
                "workflow.yml",
                "service-container-without-image",
                "options: someoption"
            ),
        ]
    );
    assert_eq!(
        findings[0].message,
        "job container has no key \"image\", and GitHub Actions rejects the workflow"
    );
    let empty_image = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            container:
              image: ''
            steps:
              - run: echo
    "#};
    assert_eq!(workflow_findings(empty_image, "container-image"), []);
    assert_eq!(
        texts(&workflow_findings(empty_image, "syntax-check")),
        [("workflow.yml", "empty-string", "''")]
    );
    assert_eq!(
        findings[1].message,
        "service container \"nginx\" has no image, and GitHub Actions rejects a service without one"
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
    assert_eq!(
        texts(&findings),
        [
            (
                "workflow.yml",
                "empty-image-after-docker-prefix",
                "docker://"
            ),
            ("workflow.yml", "service-container-without-image", "''"),
            (
                "workflow.yml",
                "empty-image-after-docker-prefix",
                "docker://"
            ),
        ]
    );
    assert_eq!(
        workflow_findings(
            include_str!("testdata/jobs_and_filters/job-services.yml"),
            "container-image"
        ),
        []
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
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "hardcoded-container-password", "plaintext"),
            ("workflow.yml", "hardcoded-container-password", "hunter2"),
        ]
    );
    assert_eq!(
        findings[1].message,
        "the registry password of service container \"cache\" is written in the workflow"
    );
    assert_eq!(
        findings[1].help.as_deref(),
        Some("pass it from a secret, such as ${{ secrets.REGISTRY_PASSWORD }}")
    );
    assert_eq!(
        workflow_findings(
            include_str!("testdata/jobs_and_filters/job-services.yml"),
            "credentials"
        ),
        []
    );
}

#[test]
fn credentials_warns_about_registry_credentials_with_only_a_username_or_only_a_password() {
    let findings = workflow_findings(
        include_str!("testdata/jobs_and_filters/registry-credentials-halves.yml"),
        "credentials",
    );
    assert_eq!(
        texts(&findings),
        [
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
    assert_eq!(
        findings[0].message,
        "the registry credentials of the job container give only a username, so GitHub pulls this image anonymously"
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("give both a username and a password")
    );
    assert_eq!(
        findings[1].message,
        "the registry credentials of service container \"password-only\" give only a password, so GitHub pulls this image anonymously"
    );
    assert_eq!(
        findings[1].help.as_deref(),
        Some("give both a username and a password")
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
    assert_eq!(
        texts(&windows),
        [
            (
                "workflow.yml",
                "container-on-runner-without-linux",
                "alpine:3"
            ),
            ("workflow.yml", "container-on-runner-without-linux", "cache"),
        ]
    );
    assert_eq!(
        windows[0].message,
        "job container needs a Linux runner, and runs-on selects a Windows runner"
    );
    assert_eq!(
        on("[self-hosted, macos]")[1].message,
        "service container \"cache\" needs a Linux runner, and runs-on selects a macOS runner"
    );
    let slim = on("ubuntu-slim");
    assert_eq!(slim[0].code, "container-on-runner-without-docker-daemon");
    assert_eq!(
        slim[0].message,
        "job container needs a Docker daemon, and the ubuntu-slim runner has no Docker daemon at /var/run/docker.sock"
    );
    for accepted in [
        "ubuntu-latest",
        "[self-hosted, linux]",
        "self-hosted",
        "${{ matrix.os }}",
        "[ubuntu-latest, windows-latest]",
    ] {
        assert_eq!(on(accepted), [], "{accepted}");
    }
}

#[test]
fn runner_group_names_from_the_language_service_fixture() {
    let findings = workflow_findings(
        include_str!("testdata/jobs_and_filters/errors-job-runs-on-group-invalid-prefix.yml"),
        "runner-label",
    );
    assert_eq!(
        texts(&findings),
        [
            (
                "workflow.yml",
                "invalid-runner-group-name",
                "ent/org/my-group"
            ),
            ("workflow.yml", "invalid-runner-group-name", "asdf/my-group"),
            ("workflow.yml", "invalid-runner-group-name", "ent/"),
        ]
    );
    assert_eq!(
        findings[2].message,
        "runner group \"ent/\" names no group after the prefix \"ent/\""
    );
    assert_eq!(
        workflow_findings(
            &job(concat!(
                "    runs-on:\n",
                "      group: organization/runners\n",
            )),
            "runner-label"
        ),
        []
    );
}

#[test]
fn runner_labels_of_different_images_conflict() {
    let findings = workflow_findings(
        &job("    runs-on: [ubuntu-latest, self-hosted, Windows-latest, linux]\n"),
        "runner-label",
    );
    assert_eq!(
        texts(&findings),
        [(
            "workflow.yml",
            "conflicting-runner-labels",
            "Windows-latest"
        )]
    );
    assert_eq!(
        findings[0].message,
        "runner label \"Windows-latest\" selects a different runner image than runner label \"ubuntu-latest\", and a runner needs every label of runs-on"
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("use a matrix to run the job on each")
    );
    for accepted in [
        "[self-hosted, linux, x64]",
        "[ubuntu-latest, ubuntu-24.04]",
        "{group: runners, labels: [macos, macos-15]}",
        "[macos, my-custom-label]",
    ] {
        assert_eq!(
            workflow_findings(&job(&format!("    runs-on: {accepted}\n")), "runner-label"),
            [],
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
    assert_eq!(
        texts(&findings),
        [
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
    assert_eq!(
        findings[0].message,
        "matrix value \"windows-latest\" reaches runs-on through ${{ matrix.os }} and selects a different runner image than runner label \"ubuntu-latest\", and a runner needs every label of runs-on"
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
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "missing-concurrency-group", "''"),
            ("workflow.yml", "concurrency-group-too-long", long.as_str()),
        ]
    );
    assert_eq!(
        findings[1].message,
        "concurrency group is 401 characters long, and GitHub Actions accepts at most 400"
    );
    assert_eq!(findings[1].help, None);
}

#[test]
fn a_concurrency_mapping_without_group_is_reported_once_by_syntax_check() {
    let workflow = indoc! {r#"
        on: push
        concurrency:
          cancel-in-progress: true
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#};
    assert_eq!(workflow_findings(workflow, "concurrency-group"), []);
    assert_eq!(
        texts(&workflow_findings(workflow, "syntax-check")),
        [(
            "workflow.yml",
            "missing-required-key",
            "cancel-in-progress: true"
        )]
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
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "empty-runner-label-list", "[]")]
    );
    assert_eq!(
        findings[0].message,
        "runs-on lists no label, and the job waits for a runner until it is cancelled"
    );
    assert_eq!(
        workflow_findings(&job("[ubuntu-latest]"), "runner-label"),
        []
    );
    assert_eq!(
        actionlint_builtin_rules::EMPTY_RUNNER_LABEL_LIST.default_severity,
        actionlint_diagnostic::Severity::Warning
    );
}

#[test]
fn queue_max_with_cancel_in_progress_is_rejected() {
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
    assert_eq!(
        texts(&findings),
        [(
            "workflow.yml",
            "queue-maximum-with-cancel-in-progress",
            "true"
        )]
    );
    assert_eq!(
        findings[0].message,
        "concurrency sets queue: max together with cancel-in-progress: true, and GitHub Actions rejects the two together"
    );
    for (queue, cancel) in [("max", "false"), ("single", "true")] {
        assert_eq!(
            workflow_findings(&concurrency(queue, cancel), "concurrency-group"),
            [],
            "{queue} {cancel}"
        );
    }
    assert_eq!(
        workflow_findings(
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
        []
    );
}
