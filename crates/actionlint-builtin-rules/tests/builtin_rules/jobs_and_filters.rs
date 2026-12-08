use crate::common::{texts, workflow_findings};

fn job(body: &str) -> String {
    format!("on: push\njobs:\n  test:\n{body}    steps:\n      - run: echo\n")
}

#[test]
fn glob_reports_pattern_problems_at_their_source_characters() {
    let findings = workflow_findings(
        "on:\n  push:\n    branches: ['feature/[z-a]', 'ok']\n    paths: ['/src']\n  workflow_run:\n    workflows: ['!Build']\n    types: [completed]\n  pull_request:\n    branches-ignore: ['!main']\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n",
        "glob",
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "invalid-filter-pattern", "a"),
            ("workflow.yml", "invalid-filter-pattern", "/"),
            ("workflow.yml", "no-including-filter-pattern", "workflows"),
        ]
    );
    assert_eq!(
        findings[0].message,
        "branches pattern has the range U+007A-U+0061 with its start after its end"
    );
    assert_eq!(
        findings[2].message,
        "every workflows pattern starts with \"!\", so workflows selects nothing; add a pattern without \"!\""
    );
}

#[test]
fn glob_accepts_negations_after_an_including_pattern() {
    assert_eq!(
        workflow_findings(
            "on:\n  push:\n    branches: ['releases/**', '!releases/**-alpha']\n    tags-ignore: ['!v1']\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n",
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
        &job(
            "    runs-on: ubuntu-latest\n    strategy:\n      matrix:\n        os: [linux, Linux, linux]\n        node: [18, 20]\n        include:\n          - {}\n          - os: windows\n        exclude:\n          - {}\n          - OS: LINUX\n          - arch: arm\n          - node: 16\n          - node: '18'\n",
        ),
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
        "matrix exclude key \"arch\" names no matrix vector; the vectors are \"os\", \"node\""
    );
    assert_eq!(
        findings[4].message,
        "matrix exclude value 16 matches no value of vector \"node\", so it excludes nothing"
    );
}

#[test]
fn matrix_needs_a_vector_or_an_include_entry() {
    let findings = workflow_findings(
        &job("    runs-on: ubuntu-latest\n    strategy:\n      matrix:\n        include: []\n"),
        "matrix",
    );
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "matrix-without-vector", "include: []")]
    );
    for accepted in [
        "      matrix:\n        include: [{os: linux}]\n",
        "      matrix:\n        ${{ inputs.key }}: [a]\n",
        "      matrix: ${{ fromJSON(inputs.matrix) }}\n",
        "      matrix:\n        os: ${{ fromJSON(inputs.list) }}\n        exclude: [{os: x}]\n",
    ] {
        assert_eq!(
            workflow_findings(
                &job(&format!(
                    "    runs-on: ubuntu-latest\n    strategy:\n{accepted}"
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
    let empty_image = "on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    container:\n      image: ''\n    steps:\n      - run: echo\n";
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
        &job(
            "    runs-on: ubuntu-latest\n    container: docker://\n    services:\n      empty: ''\n      prefixed:\n        image: docker://\n      named: redis\n      templated:\n        image: ${{ inputs.image }}\n",
        ),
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
        &job(
            "    runs-on: ubuntu-latest\n    container:\n      image: ghcr.io/owner/image\n      credentials:\n        username: user\n        password: plaintext\n    services:\n      cache:\n        image: redis\n        credentials:\n          username: user\n          password: hunter2\n      database:\n        image: postgres\n        credentials:\n          username: user\n          password: ${{ secrets.PASSWORD }}\n",
        ),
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
        "the registry password of service container \"cache\" is written in the workflow; pass it from a secret, such as ${{ secrets.REGISTRY_PASSWORD }}"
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
fn container_runner_requires_linux_with_a_docker_daemon() {
    let on = |runs_on: &str| {
        workflow_findings(
            &job(&format!(
                "    runs-on: {runs_on}\n    container: alpine:3\n    services:\n      cache: redis\n"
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
    assert_eq!(
        on("ubuntu-slim")[0].code,
        "container-on-runner-without-docker-daemon"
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
            &job("    runs-on:\n      group: organization/runners\n"),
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
        "runner label \"Windows-latest\" and runner label \"ubuntu-latest\" select different runner images, so no runner matches both; use a matrix to run the job on each"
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
fn concurrency_group_reports_workflow_and_job_blocks() {
    let long = "g".repeat(401);
    let findings = workflow_findings(
        &format!(
            "on: push\nconcurrency: ''\njobs:\n  test:\n    runs-on: ubuntu-latest\n    concurrency: {long}\n    steps:\n      - run: echo\n  other:\n    runs-on: ubuntu-latest\n    concurrency:\n      group: ${{{{ github.ref }}}}\n    steps:\n      - run: echo\n"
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
        "concurrency group is 401 characters long; GitHub Actions accepts at most 400"
    );
}

#[test]
fn a_concurrency_mapping_without_group_is_reported_once_by_syntax_check() {
    let workflow = "on: push\nconcurrency:\n  cancel-in-progress: true\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n";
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
        format!("on: push\njobs:\n  test:\n    runs-on: {runs_on}\n    steps:\n      - run: echo\n")
    };
    let findings = workflow_findings(&job("[]"), "runner-label");
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "empty-runner-label-list", "[]")]
    );
    assert_eq!(
        findings[0].message,
        "runs-on lists no label, so no runner picks up the job and it waits until it is cancelled"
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
        format!(
            "on: push\nconcurrency:\n  group: g\n  queue: {queue}\n  cancel-in-progress: {cancel}\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n"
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
            "on: push\nconcurrency:\n  group: g\n  queue: ${{ vars.QUEUE }}\n  cancel-in-progress: true\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n",
            "concurrency-group"
        ),
        []
    );
}
