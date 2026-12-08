use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use actionlint_host_interfaces::{
    CommitId, CommittedFileLocation, InMemoryRemoteRepositoryFiles, RemoteCommit,
    RemoteFileContent, RemoteRepository, RemoteRepositoryFiles, RemoteRepositoryHost, SystemClock,
};
use actionlint_reference_resolution::{
    CachedRemoteRepositoryFiles, DEFAULT_NAMED_REFERENCE_FRESHNESS, NetworkAccess,
    RemoteFileCachePolicy,
};
use serde_json::Value;

mod binary_under_test;

use binary_under_test::actionlint_command;

const DOCKER_STEP_ACTION: &str = "name: Docker step\ndescription: Run a container\nruns:\n  using: composite\n  steps:\n    - uses: docker://alpine:3\n";

const OUTER_ACTION: &str = "name: Outer\ndescription: Call the docker step\nruns:\n  using: composite\n  steps:\n    - uses: ./actions/docker-step\n";

const LINUX_JOB_THEN_WINDOWS_JOB: &str = "on: push\npermissions: {}\njobs:\n  linux:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: ./actions/docker-step\n  windows:\n    runs-on: windows-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: ./actions/docker-step\n";

const WINDOWS_JOB_THEN_LINUX_JOB: &str = "on: push\npermissions: {}\njobs:\n  windows:\n    runs-on: windows-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: ./actions/docker-step\n  linux:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: ./actions/docker-step\n";

const WINDOWS_JOB_ONLY: &str = "on: push\npermissions: {}\njobs:\n  windows:\n    runs-on: windows-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: ./actions/docker-step\n";

const WINDOWS_JOB_THROUGH_OUTER_ACTION: &str = "on: push\npermissions: {}\njobs:\n  windows:\n    runs-on: windows-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: ./actions/outer\n  linux:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: ./actions/outer\n";

const DOCKER_ON_WINDOWS: &str =
    "error container-action-runner/container-action-on-runner-without-linux";

const CALLED_WORKFLOW_WITH_NAME_INPUT: &str = "on:\n  workflow_call:\n    inputs:\n      name:\n        type: string\npermissions: {}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo build\n";

const STEP_AND_JOB_SHARE_AN_ANCHORED_USES: &str = "on: push\npermissions: {}\njobs:\n  step:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: &called ./.github/workflows/called.yml\n  call:\n    uses: *called\n    with:\n      undeclared: value\n";

const STEP_AND_JOB_COPY_THE_USES: &str = "on: push\npermissions: {}\njobs:\n  step:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: ./.github/workflows/called.yml\n  call:\n    uses: ./.github/workflows/called.yml\n    with:\n      undeclared: value\n";

const REMOTE_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

const PUSH_WORKFLOW: &str = "on: push\npermissions: {}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo build\n";

const DEPRECATED_COMMAND_ACTION: &str = "name: Deprecated command\ndescription: Print a deprecated command\nruns:\n  using: composite\n  steps:\n    - run: echo \"::set-output name=answer::42\"\n      shell: bash\n";

const DEPRECATED_COMMAND: &str = "error deprecated-commands/deprecated-workflow-command";

const NUMBER_BOOLEAN_AND_STRING_INPUTS: &str = "on:\n  workflow_call:\n    inputs:\n      qty:\n        type: number\n      flag:\n        type: boolean\n      label:\n        type: string\npermissions: {}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo build\n";

struct ScratchTree {
    directory: PathBuf,
}

impl ScratchTree {
    fn new(name: &str) -> Self {
        let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        match fs::remove_dir_all(&directory) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => panic!("{error}"),
            _ => {}
        }
        fs::create_dir_all(&directory).unwrap();
        let initialized = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(&directory)
            .status()
            .unwrap();
        assert!(initialized.success());
        Self { directory }
    }

    fn write(&self, relative: &str, text: &str) {
        let path = self.directory.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn warm_cache_with_remote_file(&self, repository: &str, path: &str, text: &str) {
        let location = CommittedFileLocation {
            commit: RemoteCommit {
                repository: RemoteRepository {
                    host: RemoteRepositoryHost::GitHubDotCom,
                    owner: "octo-org".to_owned(),
                    name: repository.to_owned(),
                },
                commit: CommitId::parse(REMOTE_COMMIT).unwrap(),
            },
            path: path.to_owned(),
        };
        let warming = CachedRemoteRepositoryFiles::new(
            InMemoryRemoteRepositoryFiles::new().with_file_at_commit(&location, text),
            SystemClock,
            &self.directory.join("cache"),
            RemoteFileCachePolicy {
                network_access: NetworkAccess::Online,
                named_reference_freshness: DEFAULT_NAMED_REFERENCE_FRESHNESS,
            },
        );
        assert_eq!(
            warming.fetch_file(&location),
            Ok(RemoteFileContent::Found(text.to_owned()))
        );
    }

    fn check(&self, paths: &[&str]) -> Output {
        self.check_with_report_format("json", paths)
    }

    fn check_with_report_format(&self, format: &str, paths: &[&str]) -> Output {
        actionlint_command()
            .current_dir(&self.directory)
            .args(["check", "--offline", "--no-config", "--cache-directory"])
            .arg(self.directory.join("cache"))
            .args(["-o", format])
            .args(paths)
            .env_remove("NO_COLOR")
            .env_remove("ACTIONLINT_CONFIG")
            .stdin(Stdio::null())
            .output()
            .expect("start native CLI")
    }
}

impl Drop for ScratchTree {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.directory).unwrap();
    }
}

struct Report {
    findings: Vec<String>,
    complete: bool,
    reasons_for_incompleteness: Vec<String>,
    status: Option<i32>,
}

fn position(location: &Value) -> String {
    format!(
        "{}:{}:{}",
        location["file"].as_str().unwrap(),
        location["start"]["line"],
        location["start"]["column"]
    )
}

fn report_of(output: &Output) -> Report {
    let stdout = std::str::from_utf8(&output.stdout).unwrap();
    let report: Value = serde_json::from_str(stdout).unwrap_or_else(|error| {
        panic!(
            "{error}: {stdout}{}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    let findings = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| {
            let through: Vec<String> = diagnostic["reported_through"]
                .as_array()
                .unwrap()
                .iter()
                .map(position)
                .collect();
            let blocking = match diagnostic["blocking"].as_str() {
                Some(blocking) => format!(" {blocking}"),
                None => String::new(),
            };
            let finding = format!(
                "{} {} {}/{}{blocking}",
                position(&diagnostic["location"]),
                diagnostic["severity"].as_str().unwrap(),
                diagnostic["rule"].as_str().unwrap(),
                diagnostic["code"].as_str().unwrap()
            );
            if through.is_empty() {
                finding
            } else {
                format!("{finding} through {}", through.join(", "))
            }
        })
        .collect();
    Report {
        findings,
        complete: report["complete"].as_bool().unwrap(),
        reasons_for_incompleteness: report["reasons_for_incompleteness"]
            .as_array()
            .unwrap()
            .iter()
            .map(|reason| reason.as_str().unwrap().to_owned())
            .collect(),
        status: output.status.code(),
    }
}

const EVERY_SELECTION: [&[&str]; 5] = [
    &[],
    &["."],
    &[".github/workflows"],
    &[".github/workflows/ci.yml"],
    &["actions/docker-step/action.yml", ".github/workflows/ci.yml"],
];

#[test]
fn a_shared_composite_action_reports_the_windows_call_in_every_selection_and_job_order() {
    for (workflow, windows_uses) in [
        (WINDOWS_JOB_ONLY, ".github/workflows/ci.yml:8:15"),
        (LINUX_JOB_THEN_WINDOWS_JOB, ".github/workflows/ci.yml:13:15"),
        (WINDOWS_JOB_THEN_LINUX_JOB, ".github/workflows/ci.yml:8:15"),
    ] {
        let tree = ScratchTree::new("cli-call-graph-shared-composite-action");
        tree.write(".github/workflows/ci.yml", workflow);
        tree.write("actions/docker-step/action.yml", DOCKER_STEP_ACTION);
        for paths in EVERY_SELECTION {
            let report = report_of(&tree.check(paths));
            assert_eq!(
                report.findings,
                [format!(
                    "actions/docker-step/action.yml:6:13 {DOCKER_ON_WINDOWS} through {windows_uses}"
                )],
                "{paths:?}\n{workflow}"
            );
            assert_eq!(report.status, Some(1));
        }
    }
}

#[test]
fn a_nested_composite_action_reports_every_call_of_the_windows_chain() {
    let tree = ScratchTree::new("cli-call-graph-nested-composite-action");
    tree.write(".github/workflows/ci.yml", WINDOWS_JOB_THROUGH_OUTER_ACTION);
    tree.write("actions/outer/action.yml", OUTER_ACTION);
    tree.write("actions/docker-step/action.yml", DOCKER_STEP_ACTION);
    for paths in [&[][..], &[".github/workflows/ci.yml"][..]] {
        let report = report_of(&tree.check(paths));
        assert_eq!(
            report.findings,
            [format!(
                "actions/docker-step/action.yml:6:13 {DOCKER_ON_WINDOWS} through .github/workflows/ci.yml:8:15, actions/outer/action.yml:6:13"
            )],
            "{paths:?}"
        );
    }
}

#[test]
fn steps_that_share_an_anchored_uses_are_separate_calls_of_the_composite_action() {
    for (workflow, windows_call) in [
        (
            "on: push\npermissions: {}\njobs:\n  linux:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: &docker-step ./actions/docker-step\n  windows:\n    runs-on: windows-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: *docker-step\n",
            ".github/workflows/ci.yml:13:15",
        ),
        (
            "on: push\npermissions: {}\njobs:\n  windows:\n    runs-on: windows-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: &docker-step ./actions/docker-step\n  linux:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: *docker-step\n",
            ".github/workflows/ci.yml:8:15",
        ),
    ] {
        let tree = ScratchTree::new("cli-call-graph-anchored-composite-uses");
        tree.write(".github/workflows/ci.yml", workflow);
        tree.write("actions/docker-step/action.yml", DOCKER_STEP_ACTION);
        let report = report_of(&tree.check(&[]));
        assert_eq!(
            report.findings,
            [format!(
                "actions/docker-step/action.yml:6:13 {DOCKER_ON_WINDOWS} through {windows_call}"
            )],
            "{workflow}"
        );
    }
}

#[test]
fn a_composite_action_without_callers_has_an_undetermined_runner() {
    let tree = ScratchTree::new("cli-call-graph-composite-action-without-callers");
    tree.write("actions/docker-step/action.yml", DOCKER_STEP_ACTION);
    let report = report_of(&tree.check(&[]));
    assert_eq!(report.findings, Vec::<String>::new());
    assert_eq!(report.status, Some(0));
}

#[test]
fn a_step_and_a_job_that_share_an_anchored_uses_resolve_separately() {
    for workflow in [
        STEP_AND_JOB_SHARE_AN_ANCHORED_USES,
        STEP_AND_JOB_COPY_THE_USES,
    ] {
        let tree = ScratchTree::new("cli-call-graph-anchored-uses");
        tree.write(".github/workflows/ci.yml", workflow);
        tree.write(
            ".github/workflows/called.yml",
            CALLED_WORKFLOW_WITH_NAME_INPUT,
        );
        let report = report_of(&tree.check(&[]));
        assert_eq!(
            report.findings,
            [
                ".github/workflows/ci.yml:8:15 error missing-local-action/local-action-not-found",
                ".github/workflows/ci.yml:12:7 error workflow-call/input-not-declared-by-workflow",
            ],
            "{workflow}"
        );
    }
}

#[test]
fn a_call_of_a_missing_local_workflow_is_an_error() {
    let tree = ScratchTree::new("cli-call-graph-missing-local-workflow");
    tree.write(
        ".github/workflows/ci.yml",
        "on: push\npermissions: {}\njobs:\n  call:\n    uses: ./.github/workflows/missing.yml\n",
    );
    let report = report_of(&tree.check(&[]));
    assert_eq!(
        report.findings,
        [".github/workflows/ci.yml:5:11 error workflow-call/reusable-workflow-file-not-found"]
    );
    assert!(report.complete);
    assert_eq!(report.status, Some(1));
}

#[test]
fn a_call_of_a_workflow_without_the_workflow_call_trigger_is_an_error() {
    let tree = ScratchTree::new("cli-call-graph-workflow-without-workflow-call");
    tree.write(
        ".github/workflows/ci.yml",
        "on: push\npermissions: {}\njobs:\n  call:\n    uses: ./.github/workflows/push.yml\n",
    );
    tree.write(".github/workflows/push.yml", PUSH_WORKFLOW);
    for paths in [&[][..], &[".github/workflows/ci.yml"][..]] {
        let report = report_of(&tree.check(paths));
        assert_eq!(
            report.findings,
            [
                ".github/workflows/ci.yml:5:11 error workflow-call/called-workflow-lacks-workflow-call-trigger"
            ],
            "{paths:?}"
        );
        assert!(report.complete);
    }
}

#[test]
fn a_call_of_an_uncached_remote_workflow_leaves_the_analysis_incomplete() {
    let tree = ScratchTree::new("cli-call-graph-uncached-remote-workflow");
    tree.write(
        ".github/workflows/ci.yml",
        "on: push\npermissions: {}\njobs:\n  call:\n    uses: octo-org/shared/.github/workflows/build.yml@0123456789abcdef0123456789abcdef01234567\n",
    );
    let report = report_of(&tree.check(&[]));
    assert_eq!(report.findings, Vec::<String>::new());
    assert!(!report.complete);
}

#[test]
fn two_workflows_that_call_each_other_form_a_cycle() {
    let tree = ScratchTree::new("cli-call-graph-cycle");
    tree.write(
        ".github/workflows/first.yml",
        "on: workflow_call\npermissions: {}\njobs:\n  call:\n    uses: ./.github/workflows/second.yml\n",
    );
    tree.write(
        ".github/workflows/second.yml",
        "on: workflow_call\npermissions: {}\njobs:\n  call:\n    uses: ./.github/workflows/first.yml\n",
    );
    tree.write(
        ".github/workflows/ci.yml",
        "on: push\npermissions: {}\njobs:\n  call:\n    uses: ./.github/workflows/first.yml\n",
    );
    for paths in [&[][..], &[".github/workflows/ci.yml"][..]] {
        let report = report_of(&tree.check(paths));
        assert_eq!(
            report.findings,
            [
                ".github/workflows/first.yml:5:11 error workflow-call/reusable-workflow-call-cycle",
                ".github/workflows/second.yml:5:11 error workflow-call/reusable-workflow-call-cycle",
            ],
            "{paths:?}"
        );
    }
}

#[test]
fn a_workflow_that_calls_itself_forms_a_cycle() {
    let tree = ScratchTree::new("cli-call-graph-self-call");
    tree.write(
        ".github/workflows/again.yml",
        "on: workflow_call\npermissions: {}\njobs:\n  call:\n    uses: ./.github/workflows/again.yml\n",
    );
    let report = report_of(&tree.check(&[]));
    assert_eq!(
        report.findings,
        [".github/workflows/again.yml:5:11 error workflow-call/reusable-workflow-call-cycle"]
    );
}

#[test]
fn permissions_pass_through_an_intermediate_workflow_that_sets_none() {
    let tree = ScratchTree::new("cli-call-graph-permissions-through-intermediate");
    tree.write(
        ".github/workflows/writer.yml",
        "on: workflow_call\npermissions:\n  contents: write\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo build\n",
    );
    tree.write(
        ".github/workflows/middle.yml",
        "on: workflow_call\njobs:\n  call:\n    uses: ./.github/workflows/writer.yml\n",
    );
    tree.write(
        ".github/workflows/ci.yml",
        "on: push\npermissions:\n  contents: read\njobs:\n  direct:\n    uses: ./.github/workflows/writer.yml\n  through:\n    uses: ./.github/workflows/middle.yml\n",
    );
    tree.write(
        ".github/workflows/granting.yml",
        "on: push\npermissions:\n  contents: write\njobs:\n  through:\n    uses: ./.github/workflows/middle.yml\n",
    );
    for paths in [&[][..], &[".github/workflows/ci.yml"][..]] {
        let report = report_of(&tree.check(paths));
        assert_eq!(
            report.findings,
            [
                ".github/workflows/ci.yml:6:11 error workflow-call/called-workflow-requests-more-permissions",
                ".github/workflows/middle.yml:4:11 error workflow-call/called-workflow-requests-more-permissions through .github/workflows/ci.yml:8:11",
            ],
            "{paths:?}"
        );
    }
}

#[test]
fn a_value_of_the_wrong_type_for_a_typed_input_is_an_error() {
    let tree = ScratchTree::new("cli-call-graph-input-types");
    tree.write(
        ".github/workflows/called.yml",
        "on:\n  workflow_call:\n    inputs:\n      timeout:\n        type: number\n        required: true\n      verbose:\n        type: boolean\n      label:\n        type: string\npermissions: {}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo build\n",
    );
    tree.write(
        ".github/workflows/ci.yml",
        "on: push\npermissions: {}\njobs:\n  wrong:\n    uses: ./.github/workflows/called.yml\n    with:\n      timeout: bananas\n      verbose: sometimes\n      label: 3\n  right:\n    uses: ./.github/workflows/called.yml\n    with:\n      timeout: 30\n      verbose: true\n      label: text\n  computed:\n    uses: ./.github/workflows/called.yml\n    with:\n      timeout: ${{ github.run_number }}\n",
    );
    let report = report_of(&tree.check(&[]));
    assert_eq!(
        report.findings,
        [
            ".github/workflows/ci.yml:7:16 error workflow-call/input-value-does-not-match-input-type",
            ".github/workflows/ci.yml:8:16 error workflow-call/input-value-does-not-match-input-type",
            ".github/workflows/ci.yml:19:16 error workflow-call/input-value-does-not-match-input-type",
        ]
    );
    assert_eq!(report.status, Some(1));
}

#[test]
fn an_expression_whose_type_cannot_become_the_input_type_is_an_error() {
    let cases = [
        ("qty", "${{ format('qty-{0}', github.run_id) }}", true),
        ("qty", "${{ true }}", true),
        ("qty", "${{ 'bananas' }}", true),
        ("qty", "${{ '5' }}", true),
        ("qty", "${{ null }}", true),
        ("qty", "${{ github.run_number }}", true),
        ("qty", "${{ 5 }}", false),
        ("qty", "${{ fromJSON('5') }}", false),
        ("qty", "${{ fromJSON(github.run_number) }}", false),
        ("flag", "${{ 1 }}", true),
        ("flag", "${{ 'true' }}", true),
        ("flag", "${{ github.ref_name }}", true),
        ("flag", "${{ false }}", false),
        ("label", "${{ 5 }}", false),
        ("label", "${{ true }}", false),
        ("label", "${{ null }}", false),
        ("label", "${{ github }}", true),
        ("label", "${{ github.event.commits }}", true),
    ];
    let mut workflow = String::from("on: push\npermissions: {}\njobs:\n");
    let mut expected = Vec::new();
    for (index, (input, value, reported)) in cases.iter().enumerate() {
        workflow.push_str(&format!(
            "  case{index}:\n    uses: ./.github/workflows/called.yml\n    with:\n      {input}: {value}\n"
        ));
        if *reported {
            expected.push(format!(
                ".github/workflows/ci.yml:{}:{} error workflow-call/input-value-does-not-match-input-type",
                7 + 4 * index,
                input.len() + 9
            ));
        }
    }
    let tree = ScratchTree::new("cli-call-graph-expression-input-types");
    tree.write(
        ".github/workflows/called.yml",
        NUMBER_BOOLEAN_AND_STRING_INPUTS,
    );
    tree.write(".github/workflows/ci.yml", &workflow);
    let report = report_of(&tree.check(&[]));
    assert_eq!(report.findings, expected, "{workflow}");
    assert_eq!(report.status, Some(1));
}

#[test]
fn a_text_value_for_a_number_or_boolean_input_suggests_from_json() {
    let tree = ScratchTree::new("cli-call-graph-from-json-suggestion");
    tree.write(
        ".github/workflows/called.yml",
        NUMBER_BOOLEAN_AND_STRING_INPUTS,
    );
    tree.write(
        ".github/workflows/ci.yml",
        "on: push\npermissions: {}\njobs:\n  text:\n    uses: ./.github/workflows/called.yml\n    with:\n      qty: ${{ github.run_number }}\n  boolean:\n    uses: ./.github/workflows/called.yml\n    with:\n      qty: ${{ false }}\n",
    );
    let output = tree.check(&[]);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let messages: Vec<bool> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| {
            diagnostic["message"]
                .as_str()
                .unwrap()
                .ends_with("; wrap the expression in fromJSON(...) to read the text as JSON")
        })
        .collect();
    assert_eq!(messages, [true, false]);
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn a_wrong_input_type_between_two_remote_workflows_blocks_the_check() {
    let tree = ScratchTree::new("cli-call-graph-remote-input-type");
    tree.write(
        ".github/workflows/ci.yml",
        &format!(
            "on: push\npermissions: {{}}\njobs:\n  call:\n    uses: octo-org/shared/.github/workflows/caller.yml@{REMOTE_COMMIT}\n"
        ),
    );
    tree.warm_cache_with_remote_file(
        "shared",
        ".github/workflows/caller.yml",
        "on:\n  workflow_call:\npermissions: {}\njobs:\n  call:\n    uses: ./.github/workflows/called.yml\n    with:\n      qty: bananas\n",
    );
    tree.warm_cache_with_remote_file(
        "shared",
        ".github/workflows/called.yml",
        NUMBER_BOOLEAN_AND_STRING_INPUTS,
    );
    let report = report_of(&tree.check(&[]));
    assert_eq!(
        report.findings,
        [format!(
            "github.com/octo-org/shared/.github/workflows/caller.yml@{REMOTE_COMMIT}:8:12 error workflow-call/input-value-does-not-match-input-type through .github/workflows/ci.yml:5:11"
        )]
    );
    assert!(report.complete, "{:?}", report.reasons_for_incompleteness);
    assert_eq!(report.status, Some(1));
}

#[test]
fn a_windows_only_finding_in_a_remote_composite_action_names_only_the_windows_call_and_blocks() {
    let tree = ScratchTree::new("cli-call-graph-remote-windows-only-finding");
    tree.write(
        ".github/workflows/ci.yml",
        &format!(
            "on: push\npermissions: {{}}\njobs:\n  ubuntu:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: octo-org/shared@{REMOTE_COMMIT}\n  windows:\n    runs-on: windows-latest\n    steps:\n      - uses: octo-org/shared@{REMOTE_COMMIT}\n"
        ),
    );
    tree.warm_cache_with_remote_file("shared", "action.yml", DOCKER_STEP_ACTION);
    let report = report_of(&tree.check(&[]));
    assert_eq!(
        report.findings,
        [format!(
            "github.com/octo-org/shared/action.yml@{REMOTE_COMMIT}:6:13 {DOCKER_ON_WINDOWS} through .github/workflows/ci.yml:11:15"
        )]
    );
    assert!(report.complete, "{:?}", report.reasons_for_incompleteness);
    assert_eq!(report.status, Some(1));
}

#[test]
fn a_caller_independent_finding_in_a_remote_composite_action_names_every_call() {
    let tree = ScratchTree::new("cli-call-graph-remote-caller-independent-finding");
    tree.write(
        ".github/workflows/ci.yml",
        &format!(
            "on: push\npermissions: {{}}\njobs:\n  ubuntu:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: octo-org/shared@{REMOTE_COMMIT}\n  windows:\n    runs-on: windows-latest\n    steps:\n      - uses: octo-org/shared@{REMOTE_COMMIT}\n"
        ),
    );
    tree.warm_cache_with_remote_file("shared", "action.yml", DEPRECATED_COMMAND_ACTION);
    let report = report_of(&tree.check(&[]));
    assert_eq!(
        report.findings,
        [format!(
            "github.com/octo-org/shared/action.yml@{REMOTE_COMMIT}:6:20 {DEPRECATED_COMMAND} reported-without-blocking through .github/workflows/ci.yml:7:15, .github/workflows/ci.yml:11:15"
        )]
    );
    assert_eq!(report.status, Some(0));
}

#[test]
fn an_input_expression_with_an_expression_error_gets_no_type_finding() {
    let tree = ScratchTree::new("cli-call-graph-input-expression-errors");
    tree.write(
        ".github/workflows/called.yml",
        NUMBER_BOOLEAN_AND_STRING_INPUTS,
    );
    tree.write(
        ".github/workflows/ci.yml",
        "on: push\npermissions: {}\njobs:\n  unknown-property:\n    uses: ./.github/workflows/called.yml\n    with:\n      qty: ${{ github.no_such_property }}\n  syntax-error:\n    uses: ./.github/workflows/called.yml\n    with:\n      qty: ${{ ( }}\n",
    );
    let report = report_of(&tree.check(&[]));
    assert_eq!(
        report.findings,
        [
            ".github/workflows/ci.yml:7:23 error expression-reference/unknown-property",
            ".github/workflows/ci.yml:11:18 error expression-syntax/invalid-syntax",
        ]
    );
}

fn write_workflow_chain(tree: &ScratchTree, levels: usize) {
    for level in 1..=levels {
        let trigger = if level == 1 { "push" } else { "workflow_call" };
        let call = format!(
            "  call:\n    uses: ./.github/workflows/level{:02}.yml\n",
            level + 1
        );
        let jobs = if level == levels {
            "  build:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo build\n".to_owned()
        } else if level == 1 {
            format!(
                "{call}  again:\n    uses: ./.github/workflows/level{:02}.yml\n",
                level + 1
            )
        } else {
            call
        };
        tree.write(
            &format!(".github/workflows/level{level:02}.yml"),
            &format!("on: {trigger}\npermissions: {{}}\njobs:\n{jobs}"),
        );
    }
}

#[test]
fn the_call_past_ten_nested_reusable_workflow_calls_is_an_error_through_its_chain() {
    let chain: Vec<String> = (1..=10)
        .map(|level| format!(".github/workflows/level{level:02}.yml:5:11"))
        .collect();
    let too_deep = format!(
        ".github/workflows/level11.yml:5:11 error workflow-call/reusable-workflow-nested-too-deeply through {}",
        chain.join(", ")
    );
    for (levels, expected, status) in [
        (11, Vec::<String>::new(), 0),
        (12, vec![too_deep.clone()], 1),
        (13, vec![too_deep.clone()], 1),
    ] {
        let tree = ScratchTree::new("cli-call-graph-nesting-depth");
        write_workflow_chain(&tree, levels);
        let report = report_of(&tree.check(&[]));
        assert_eq!(report.findings, expected, "{levels} workflows");
        assert_eq!(report.status, Some(status), "{levels} workflows");
    }
}

#[test]
fn a_finding_in_a_remote_composite_action_stays_visible_with_its_call_and_reports_without_blocking()
{
    let tree = ScratchTree::new("cli-call-graph-remote-finding");
    tree.write(
        ".github/workflows/ci.yml",
        &format!(
            "on: push\npermissions: {{}}\njobs:\n  windows:\n    runs-on: windows-latest\n    steps:\n      - uses: octo-org/shared@{REMOTE_COMMIT}\n"
        ),
    );
    tree.warm_cache_with_remote_file("shared", "action.yml", DEPRECATED_COMMAND_ACTION);
    let report = report_of(&tree.check(&[]));
    assert_eq!(
        report.findings,
        [format!(
            "github.com/octo-org/shared/action.yml@{REMOTE_COMMIT}:6:20 {DEPRECATED_COMMAND} reported-without-blocking through .github/workflows/ci.yml:7:15"
        )]
    );
    assert!(report.complete, "{:?}", report.reasons_for_incompleteness);
    assert_eq!(report.status, Some(0));
}

#[test]
fn the_pretty_report_and_the_summary_mark_a_remote_finding_as_non_blocking() {
    let tree = ScratchTree::new("cli-call-graph-remote-finding-pretty");
    tree.write(
        ".github/workflows/ci.yml",
        &format!(
            "on: push\npermissions: {{}}\njobs:\n  windows:\n    runs-on: windows-latest\n    steps:\n      - uses: octo-org/shared@{REMOTE_COMMIT}\n"
        ),
    );
    tree.warm_cache_with_remote_file("shared", "action.yml", DEPRECATED_COMMAND_ACTION);
    let output = tree.check_with_report_format("pretty", &[]);
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.starts_with(&format!(
            "github.com/octo-org/shared/action.yml@{REMOTE_COMMIT}:6:20: error (non-blocking): "
        )),
        "{stdout}"
    );
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "Checked 2 files: 0 errors, 0 warnings, 0 information; non-blocking: 1 error, 0 warnings, 0 information\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn a_remote_action_that_fails_to_parse_blocks_the_check_and_leaves_the_call_incomplete() {
    let tree = ScratchTree::new("cli-call-graph-remote-parse-failure");
    tree.write(
        ".github/workflows/ci.yml",
        &format!(
            "on: push\npermissions: {{}}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: octo-org/broken@{REMOTE_COMMIT}\n"
        ),
    );
    tree.warm_cache_with_remote_file("broken", "action.yml", "");
    let report = report_of(&tree.check(&[]));
    assert_eq!(
        report.findings,
        [format!(
            "github.com/octo-org/broken/action.yml@{REMOTE_COMMIT}:1:1 error syntax-check/no-yaml-document through .github/workflows/ci.yml:7:15"
        )]
    );
    assert_eq!(
        report.reasons_for_incompleteness,
        [format!(
            "\"octo-org/broken@{REMOTE_COMMIT}\" names a file that fails to parse, and its contract is unknown"
        )]
    );
    assert_eq!(report.status, Some(1));
}

#[test]
fn a_finding_in_a_remote_action_called_from_another_remote_action_names_the_call_in_the_project() {
    let tree = ScratchTree::new("cli-call-graph-remote-chain");
    tree.write(
        ".github/workflows/ci.yml",
        &format!(
            "on: push\npermissions: {{}}\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: octo-org/outer@{REMOTE_COMMIT}\n"
        ),
    );
    tree.warm_cache_with_remote_file(
        "outer",
        "action.yml",
        &format!(
            "name: Outer\ndescription: Call the broken action\nruns:\n  using: composite\n  steps:\n    - uses: octo-org/broken@{REMOTE_COMMIT}\n"
        ),
    );
    tree.warm_cache_with_remote_file("broken", "action.yml", "");
    let report = report_of(&tree.check(&[]));
    assert_eq!(
        report.findings,
        [format!(
            "github.com/octo-org/broken/action.yml@{REMOTE_COMMIT}:1:1 error syntax-check/no-yaml-document through .github/workflows/ci.yml:7:15"
        )]
    );
    assert_eq!(report.status, Some(1));
}
