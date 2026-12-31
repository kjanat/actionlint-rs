use indoc::formatdoc;
use indoc::indoc;
use std::io::BufRead;
use std::io::BufReader;
use std::io::Read;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::process::Child;
use std::process::ChildStdin;
use std::process::ChildStdout;
use std::process::Output;
use std::process::Stdio;

use actionlint_test_plugins::CompiledPluginComponent;
use actionlint_test_plugins::debug_plugin_component;
use actionlint_test_plugins::host_protocol_probe_plugin_component;
use actionlint_test_plugins::rshellcheck_plugin_component;
use actionlint_test_plugins::step_name_required_plugin_component;
use serde_json::Value;
use serde_json::json;

use crate::binary_under_test::actionlint_command;
use crate::support::Finding;
use crate::support::JsonCheckReport;
use crate::support::ScratchTree;
use crate::support::actionlint_in;
use crate::support::file_at_named_reference;
use crate::support::finding;
use crate::support::github_repository;
use crate::support::json_check_report_of;
use crate::support::offline_json_check_report;
use crate::support::parsed_json;
use crate::support::run_in;
use crate::support::text;

const WORKFLOW: &str = ".github/workflows/ci.yml";

const CLEAN_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo build
"#};

const WORKFLOW_WITH_A_FREQUENT_SCHEDULE_AND_AN_UNKNOWN_SHELL: &str = indoc! {r#"
    on:
      schedule:
        - cron: "* * * * *"
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo build
            shell: fish
"#};

fn check(tree: &ScratchTree, arguments: &[&str]) -> JsonCheckReport {
    offline_json_check_report(tree.root(), &tree.cache_directory(), arguments)
}

#[test]
fn check_lints_this_repository_offline_without_a_finding() {
    let tree = ScratchTree::in_target_directory("cli-this-repository");
    let report = offline_json_check_report(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        &tree.cache_directory(),
        &[],
    );
    similar_asserts::assert_eq!(
        actual: (report.findings, report.exit_code),
        expected: (Vec::<Finding>::new(), Some(0)),
    );
    similar_asserts::assert_eq!(actual: tree.cache_directory().exists(), expected: false);
}

#[test]
fn a_check_with_an_error_finding_exits_with_status_one() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-error-finding");
    tree.write(
        WORKFLOW,
        WORKFLOW_WITH_A_FREQUENT_SCHEDULE_AND_AN_UNKNOWN_SHELL,
    );
    let report = check(&tree, &[]);
    similar_asserts::assert_eq!(
        actual: (report.findings, report.checked_files, report.exit_code),
        expected: (
            vec![
                finding(
                    WORKFLOW,
                    "cron-schedule/schedule-more-frequent-than-five-minutes",
                    "warning",
                ),
                finding(WORKFLOW, "shell-name/unknown-shell-name", "error"),
            ],
            1,
            Some(1),
        ),
    );
}

const WORKFLOW_WITH_UNQUOTED_EXPANSIONS: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo $1 $(date)
"#};

#[test]
fn a_check_without_a_configured_plugin_reports_no_shellcheck_code() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-no-shellcheck-without-plugin");
    tree.write(WORKFLOW, WORKFLOW_WITH_UNQUOTED_EXPANSIONS);
    let report = check(&tree, &[]);
    similar_asserts::assert_eq!(
        actual: (report.findings, report.exit_code),
        expected: (Vec::<Finding>::new(), Some(0)),
    );
}

#[test]
fn installed_rshellcheck_plugin_reports_shellcheck_codes_and_configuration_disables_one() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-rshellcheck-plugin");
    tree.write(WORKFLOW, WORKFLOW_WITH_UNQUOTED_EXPANSIONS);
    let component = rshellcheck_plugin_component().path();
    let installed = run_in(
        tree.root(),
        &["plugin", "install", "--json", component.to_str().unwrap()],
    );
    similar_asserts::assert_eq!(
        actual: (parsed_json(&installed), installed.status.code()),
        expected: (
            json!({ "plugin": "rshellcheck", "configuration_file": ".github/actionlint.toml" }),
            Some(0),
        ),
    );
    let with_plugin = check(&tree, &[]).findings;
    let installed_configuration = tree.read(".github/actionlint.toml");
    tree.write(
        ".github/actionlint.toml",
        &formatdoc!(
            r#"
            [lint.rules]
            disable = ["rshellcheck/SC2086"]

            {installed_configuration}"#
        ),
    );
    let with_sc2086_disabled = check(&tree, &[]).findings;
    similar_asserts::assert_eq!(
        actual: (with_plugin, with_sc2086_disabled),
        expected: (
            vec![
                finding(WORKFLOW, "rshellcheck/SC2086", "information"),
                finding(WORKFLOW, "rshellcheck/SC2046", "warning"),
            ],
            vec![finding(WORKFLOW, "rshellcheck/SC2046", "warning")],
        ),
    );
}

#[test]
fn a_clean_check_prints_no_report_on_standard_output_and_its_summary_on_standard_error() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-clean-check");
    tree.write(WORKFLOW, CLEAN_WORKFLOW);
    let output = actionlint_in(tree.root())
        .args(["check", "--offline", "--cache-directory"])
        .arg(tree.cache_directory())
        .output()
        .unwrap();
    similar_asserts::assert_eq!(
        actual: (
            text(&output.stdout),
            output.stderr.is_empty(),
            output.status.code(),
        ),
        expected: ("", false, Some(0)),
    );
}

#[test]
fn operational_failures_exit_with_status_two() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-operational-failures");
    tree.write(WORKFLOW, CLEAN_WORKFLOW);
    for arguments in [
        &["check", "--offline", "missing-directory"][..],
        &["check", "--offline", "--format", "xml"][..],
    ] {
        let output = run_in(tree.root(), arguments);
        similar_asserts::assert_eq!(
            actual: (
                text(&output.stdout),
                output.stderr.is_empty(),
                output.status.code(),
            ),
            expected: ("", false, Some(2)),
            "{arguments:?}"
        );
    }
}

#[test]
fn version_prints_package_version() {
    let output = run_in(Path::new(env!("CARGO_MANIFEST_DIR")), &["--version"]);
    similar_asserts::assert_eq!(
        actual: (text(&output.stdout), output.status.code()),
        expected: (concat!(env!("CARGO_PKG_VERSION"), "\n"), Some(0)),
    );
}

fn framed(messages: &[Value]) -> String {
    messages
        .iter()
        .map(|message| {
            let message = message.to_string();
            format!(
                concat!("Content-Length: {length}\r\n", "\r\n", "{message}"),
                length = message.len(),
                message = message
            )
        })
        .collect()
}

fn read_framed_message(reader: &mut impl BufRead) -> Option<Value> {
    let mut content_length = None;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap() == 0 {
            return None;
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some(length) = header.strip_prefix("Content-Length: ") {
            content_length = Some(length.parse::<usize>().unwrap());
        }
    }
    let mut body = vec![0; content_length.unwrap()];
    reader.read_exact(&mut body).unwrap();
    Some(serde_json::from_slice(&body).unwrap())
}

fn framed_messages(bytes: &[u8]) -> Vec<Value> {
    let mut reader = BufReader::new(bytes);
    std::iter::from_fn(|| read_framed_message(&mut reader)).collect()
}

fn initialize_request(workspace_folder: Option<&Path>) -> Value {
    let workspace_folders: Vec<Value> = workspace_folder
        .iter()
        .map(|folder| json!({ "uri": file_uri(folder), "name": "workspace" }))
        .collect();
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "processId": null,
            "capabilities": {},
            "workspaceFolders": workspace_folders,
        },
    })
}

fn notification(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

fn initialized_notification() -> Value {
    notification("initialized", json!({}))
}

fn shutdown_request() -> Value {
    json!({ "jsonrpc": "2.0", "id": 2, "method": "shutdown" })
}

fn exit_notification() -> Value {
    json!({ "jsonrpc": "2.0", "method": "exit" })
}

fn file_uri(path: &Path) -> String {
    format!("file://{}", path.display())
}

fn language_server_fed_with(directory: &Path, messages: &[Value]) -> Output {
    language_server_with_flags_fed_with(directory, &[], messages)
}

fn language_server_with_flags_fed_with(
    directory: &Path,
    flags: &[&str],
    messages: &[Value],
) -> Output {
    let mut child = actionlint_in(directory)
        .arg("lsp")
        .args(flags)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(framed(messages).as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

struct LanguageServerProcess {
    child: Child,
    standard_input: ChildStdin,
    standard_output: BufReader<ChildStdout>,
}

impl LanguageServerProcess {
    fn start_in(workspace: &Path, configuration_variable: Option<&Path>) -> Self {
        Self::start_with_flags_in(workspace, &[], configuration_variable)
    }

    fn start_with_flags_in(
        workspace: &Path,
        flags: &[&str],
        configuration_variable: Option<&Path>,
    ) -> Self {
        let mut command = actionlint_in(workspace);
        command
            .arg("lsp")
            .args(flags)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(configuration) = configuration_variable {
            command.env("ACTIONLINT_CONFIG", configuration);
        }
        let mut child = command.spawn().unwrap();
        let mut server = Self {
            standard_input: child.stdin.take().unwrap(),
            standard_output: BufReader::new(child.stdout.take().unwrap()),
            child,
        };
        server.send(&[
            initialize_request(Some(workspace)),
            initialized_notification(),
        ]);
        server
    }

    fn send(&mut self, messages: &[Value]) {
        self.standard_input
            .write_all(framed(messages).as_bytes())
            .unwrap();
    }

    fn open(&mut self, file: &Path, text: &str) {
        self.send(&[notification(
            "textDocument/didOpen",
            json!({ "textDocument": {
                "uri": file_uri(file),
                "languageId": "yaml",
                "version": 1,
                "text": text,
            } }),
        )]);
    }

    fn next_message_that<T>(&mut self, mut selects: impl FnMut(&Value) -> Option<T>) -> T {
        loop {
            let message = read_framed_message(&mut self.standard_output)
                .expect("the language server closed its standard output");
            if let Some(selected) = selects(&message) {
                return selected;
            }
        }
    }

    fn next_published_diagnostics_of(&mut self, file: &Path) -> Vec<Value> {
        let uri = file_uri(file);
        self.next_message_that(|message| {
            (message["method"] == "textDocument/publishDiagnostics"
                && message["params"]["uri"] == uri.as_str())
            .then(|| message["params"]["diagnostics"].as_array().unwrap().clone())
        })
    }

    fn result_of_request(&mut self, id: u64, method: &str, params: Value) -> Value {
        self.send(&[json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })]);
        self.next_message_that(|message| (message["id"] == id).then(|| message["result"].clone()))
    }

    fn shut_down(mut self) -> (String, Option<i32>) {
        self.send(&[shutdown_request(), exit_notification()]);
        drop(self.standard_input);
        let mut remaining_output = Vec::new();
        self.standard_output
            .read_to_end(&mut remaining_output)
            .unwrap();
        let output = self.child.wait_with_output().unwrap();
        (text(&output.stderr).to_owned(), output.status.code())
    }
}

fn sorted_codes(diagnostics: &[Value]) -> Vec<String> {
    let mut codes: Vec<String> = diagnostics
        .iter()
        .filter_map(|diagnostic| diagnostic["code"].as_str().map(str::to_owned))
        .collect();
    codes.sort();
    codes
}

#[test]
fn lsp_answers_requests_on_standard_output_and_exits_with_status_zero_after_shutdown() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-lsp-protocol");
    let output = language_server_fed_with(
        tree.root(),
        &[
            initialize_request(None),
            initialized_notification(),
            shutdown_request(),
            exit_notification(),
        ],
    );
    let answered: Vec<Value> = framed_messages(&output.stdout)
        .iter()
        .map(|message| message["id"].clone())
        .collect();
    similar_asserts::assert_eq!(
        actual: (answered, text(&output.stderr), output.status.code()),
        expected: (vec![json!(1), json!(2)], "", Some(0)),
    );
}

#[test]
fn lsp_shows_flag_to_pass_under_stopped_check_message() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-lsp-help-of-a-stopped-check");
    let workflow = tree.path(".github/workflows/ci.yml");
    let mut server = LanguageServerProcess::start_with_flags_in(
        tree.root(),
        &["--runner-target", "custom"],
        None,
    );
    server.open(
        &workflow,
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo test
        "#},
    );
    let shown = server.next_message_that(|message| {
        (message["method"] == "window/showMessage")
            .then(|| message["params"]["message"].as_str().unwrap().to_owned())
    });
    similar_asserts::assert_eq!(
        actual: (shown.lines().last(), server.shut_down().1),
        expected: (Some("help: pass --runner-target github"), Some(0)),
    );
}

#[test]
fn lsp_exits_with_status_one_without_a_shutdown_request_and_two_on_a_protocol_failure() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-lsp-exit-statuses");
    let without_shutdown = language_server_fed_with(
        tree.root(),
        &[
            initialize_request(None),
            initialized_notification(),
            exit_notification(),
        ],
    );
    similar_asserts::assert_eq!(
        actual: (text(&without_shutdown.stderr), without_shutdown.status.code()),
        expected: ("", Some(1)),
    );
    let without_initialize = language_server_fed_with(tree.root(), &[initialized_notification()]);
    similar_asserts::assert_eq!(
        actual: (
            without_initialize.stderr.is_empty(),
            without_initialize.status.code(),
        ),
        expected: (false, Some(2)),
    );
}

#[test]
fn lsp_takes_runner_and_enforced_policy_flags_and_stops_on_invalid_service() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-lsp-flags");
    tree.write(
        "required-policy.yml",
        indoc! {r#"
            lint:
              lifecycle:
                policies:
                  - id: runtime-notice
                    description: Require a notice before support ends.
                    match: { subjects: [language-runtimes], events: [support-ends] }
                    notifications: [{ starts: { before: 600d }, severity: error }]
        "#},
    );
    let session = [
        initialize_request(None),
        initialized_notification(),
        exit_notification(),
    ];
    let accepted = language_server_with_flags_fed_with(
        tree.root(),
        &[
            "--enforce-policy",
            "required-policy.yml",
            "--runner-service",
            "github.com",
        ],
        &session,
    );
    let invalid_service =
        language_server_with_flags_fed_with(tree.root(), &["--runner-service", "gitlab"], &session);
    similar_asserts::assert_eq!(
        actual: (
            (text(&accepted.stderr), accepted.status.code()),
            (
                framed_messages(&invalid_service.stdout).is_empty(),
                invalid_service.status.code()
            ),
        ),
        expected: (("", Some(1)), (true, Some(2))),
    );
}

#[test]
fn lsp_applies_configuration_file_from_actionlint_config() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-lsp-configuration-variable");
    tree.write(
        WORKFLOW,
        WORKFLOW_WITH_A_FREQUENT_SCHEDULE_AND_AN_UNKNOWN_SHELL,
    );
    tree.write(
        "settings/without-shell-name.yaml",
        indoc! {r#"
            network:
              offline: true
            lint:
              rules:
                disable: [shell-name]
        "#},
    );
    let mut server = LanguageServerProcess::start_in(
        tree.root(),
        Some(&tree.path("settings/without-shell-name.yaml")),
    );
    server.open(
        &tree.path(WORKFLOW),
        WORKFLOW_WITH_A_FREQUENT_SCHEDULE_AND_AN_UNKNOWN_SHELL,
    );
    let codes = sorted_codes(&server.next_published_diagnostics_of(&tree.path(WORKFLOW)));
    similar_asserts::assert_eq!(
        actual: (codes, server.shut_down()),
        expected: (
            vec!["schedule-more-frequent-than-five-minutes".to_owned()],
            (String::new(), Some(0)),
        ),
    );
}

const OFFLINE_CONFIGURATION: &str = indoc! {r#"
    network:
      offline: true
"#};

#[test]
fn stdio_server_publishes_again_after_quick_fix_edit() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-lsp-quick-fix");
    let workflow = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - uses: https://github.com/actions/checkout@v4
    "#};
    tree.write(WORKFLOW, workflow);
    tree.write(".github/actionlint.yaml", OFFLINE_CONFIGURATION);
    let file = tree.path(WORKFLOW);
    let mut server = LanguageServerProcess::start_in(tree.root(), None);
    server.open(&file, workflow);
    let published = server.next_published_diagnostics_of(&file);
    let url_in_uses: Vec<Value> = published
        .iter()
        .filter(|diagnostic| diagnostic["code"] == "repository-url-in-uses")
        .cloned()
        .collect();
    similar_asserts::assert_eq!(actual: url_in_uses.len(), expected: 1);
    let actions = server.result_of_request(
        3,
        "textDocument/codeAction",
        json!({
            "textDocument": { "uri": file_uri(&file) },
            "range": url_in_uses[0]["range"],
            "context": { "diagnostics": url_in_uses },
        }),
    );
    let edits = actions[0]["edit"]["changes"][file_uri(&file).as_str()]
        .as_array()
        .unwrap_or_else(|| panic!("{actions}"))
        .clone();
    let content_changes: Vec<Value> = edits
        .iter()
        .map(|edit| json!({ "range": edit["range"], "text": edit["newText"] }))
        .collect();
    server.send(&[notification(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": file_uri(&file), "version": 2 },
            "contentChanges": content_changes,
        }),
    )]);
    let codes_after_fix = sorted_codes(&server.next_published_diagnostics_of(&file));
    similar_asserts::assert_eq!(
        actual: (
            codes_after_fix.contains(&"repository-url-in-uses".to_owned()),
            server.shut_down(),
        ),
        expected: (false, (String::new(), Some(0))),
    );
}

#[test]
fn stdio_server_checks_again_after_watched_file_changes_on_disk() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-lsp-watched-file");
    let workflow = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - uses: ./actions/setup
                with:
                  version: "1"
    "#};
    let action_without_inputs = indoc! {r#"
        name: Setup
        description: Set up the build
        runs:
          using: composite
          steps:
            - run: echo setup
              shell: bash
    "#};
    let action_with_version_input = indoc! {r#"
        name: Setup
        description: Set up the build
        inputs:
          version:
            description: Version to set up
        runs:
          using: composite
          steps:
            - run: echo setup
              shell: bash
    "#};
    tree.write(WORKFLOW, workflow);
    tree.write("actions/setup/action.yml", action_without_inputs);
    tree.write(".github/actionlint.yaml", OFFLINE_CONFIGURATION);
    let file = tree.path(WORKFLOW);
    let mut server = LanguageServerProcess::start_in(tree.root(), None);
    server.open(&file, workflow);
    let codes_before = sorted_codes(&server.next_published_diagnostics_of(&file));
    tree.write("actions/setup/action.yml", action_with_version_input);
    server.send(&[notification(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": [{
            "uri": file_uri(&tree.path("actions/setup/action.yml")),
            "type": 2,
        }] }),
    )]);
    let codes_after = sorted_codes(&server.next_published_diagnostics_of(&file));
    similar_asserts::assert_eq!(
        actual: (codes_before, codes_after, server.shut_down()),
        expected: (
            vec![
                "input-not-declared-by-action".to_owned(),
                "local-action-before-checkout".to_owned(),
            ],
            vec!["local-action-before-checkout".to_owned()],
            (String::new(), Some(0)),
        ),
    );
}

#[test]
fn check_reads_remote_action_manifests_offline_from_a_warm_cache_directory() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-warm-cache");
    tree.write(
        WORKFLOW,
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout@v4
        "#},
    );
    similar_asserts::assert_eq!(
        actual: check(&tree, &[]),
        expected: JsonCheckReport {
            findings: Vec::new(),
            checked_files: 1,
            hidden_remote_findings: 0,
            complete: false,
            exit_code: Some(0),
        },
    );
    tree.warm_cache_with_file_at_named_reference(
        &file_at_named_reference(github_repository("actions", "checkout"), "v4", "action.yml"),
        indoc! {r#"
            name: Checkout
            description: d
            inputs:
              repository:
                required: true
            runs:
              using: node24
              main: dist/index.js
        "#},
    );
    similar_asserts::assert_eq!(
        actual: check(&tree, &[]),
        expected: JsonCheckReport {
            findings: vec![finding(
                WORKFLOW,
                "required-input/required-input-not-supplied",
                "warning",
            )],
            checked_files: 2,
            hidden_remote_findings: 0,
            complete: true,
            exit_code: Some(0),
        },
    );
}

const WORKFLOW_WITH_UNNAMED_STEPS: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - name: Named step
            run: echo named
          - run: echo unnamed
          # actionlint-ignore-next-line example:step-name-required -- the example suppresses its own finding
          - run: echo suppressed
"#};

const MISSING_STEP_NAME: &str = "example:step-name-required/missing-step-name";

fn check_with_plugins(
    tree: &ScratchTree,
    components: &[CompiledPluginComponent],
    path: &str,
) -> Output {
    let mut command = actionlint_in(tree.root());
    command
        .args(["check", "--json", "--offline", "--cache-directory"])
        .arg(tree.cache_directory());
    for component in components {
        command.arg("--plugin").arg(component.path());
    }
    command.arg(path).output().unwrap()
}

fn repository_with_unnamed_steps(name: &str) -> ScratchTree {
    let tree = ScratchTree::git_repository_in_target_directory(name);
    tree.write(WORKFLOW, WORKFLOW_WITH_UNNAMED_STEPS);
    tree
}

fn reported_rules(output: &Output) -> Vec<String> {
    parsed_json(output)["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| diagnostic["rule"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn debug_plugin_prints_steps_and_script_inputs_to_stdout() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-debug-plugin");
    tree.write(WORKFLOW, include_str!("fixtures/debug-plugin.yml"));
    let component = debug_plugin_component().path();
    let check = |flags: &[&str]| {
        actionlint_in(tree.root())
            .args(["check", "--offline", "--debug", "--plugin"])
            .arg(&component)
            .args(flags)
            .arg(WORKFLOW)
            .output()
            .unwrap()
    };
    let output = check(&[]);
    let stdout = text(&output.stdout);
    let stderr = text(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert!(stderr.contains("0 errors, 0 warnings"), "{stderr}");
    let trace = parsed_json(&output);
    similar_asserts::assert_eq!(actual: trace["document"]["text"], expected: include_str!("fixtures/debug-plugin.yml"));
    similar_asserts::assert_eq!(actual: trace["options"], expected: json!({}));
    assert!(
        trace["runtime_names"]
            .as_array()
            .unwrap()
            .contains(&json!("GITHUB_ENV"))
    );
    let [write, read, action] = trace["steps"].as_array().unwrap().as_slice() else {
        panic!("expected exactly three steps");
    };
    similar_asserts::assert_eq!(actual: write["owner"]["job"]["text"], expected: "build");
    assert!(write["environment"].get("runtime_names").is_none());
    let implicit = &write["run"]["targets"][0]["possible_shells"][0]["command"];
    similar_asserts::assert_eq!(actual: implicit["origin"], expected: "runner_default");
    similar_asserts::assert_eq!(actual: implicit["invocation"], expected: "bash -e {0}");
    similar_asserts::assert_eq!(actual: read["name"]["text"], expected: "Show version");
    let target = &read["run"]["targets"][0];
    similar_asserts::assert_eq!(actual: target["runner"]["labels"], expected: json!(["ubuntu-latest"]));
    similar_asserts::assert_eq!(actual: target["runner"]["os"], expected: "linux");
    similar_asserts::assert_eq!(actual: target["runner"]["hosting"], expected: "github_hosted");
    let selected = &target["possible_shells"][0]["command"];
    similar_asserts::assert_eq!(actual: selected["origin"], expected: "step");
    similar_asserts::assert_eq!(actual: selected["invocation"], expected: "bash --noprofile --norc -e -o pipefail {0}");
    similar_asserts::assert_eq!(actual: target["templates"][0]["alternatives"], expected: json!(["node", "deno"]));
    let script = &read["run"]["script"];
    let segment = &script["segments"][0]["document"];
    let start = usize::try_from(segment["start"].as_u64().unwrap()).unwrap();
    let end = usize::try_from(segment["end"].as_u64().unwrap()).unwrap();
    similar_asserts::assert_eq!(actual: script["text"], expected: &include_str!("fixtures/debug-plugin.yml")[start..end]);
    let variable = &read["environment"]["variables"][0];
    similar_asserts::assert_eq!(actual: variable["name"], expected: "VERSION");
    similar_asserts::assert_eq!(actual: variable["values"], expected: json!(["42"]));
    similar_asserts::assert_eq!(actual: variable["origins"][0]["line"], expected: write["line"]);
    similar_asserts::assert_eq!(actual: action["uses"]["reference"]["text"], expected: "docker://alpine:3");
    let report_to_file = check(&["-o", "json=report.json"]);
    assert!(report_to_file.status.success());
    similar_asserts::assert_eq!(actual: text(&report_to_file.stdout), expected: stdout);
    let json = check(&["--json"]);
    assert!(json.status.success());
    assert!(reported_rules(&json).is_empty());
}

#[test]
fn debug_plugin_stdout_stays_json_when_the_pretty_report_has_findings() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-debug-plugin-with-findings");
    tree.write(WORKFLOW, &CLEAN_WORKFLOW.replace("permissions: {}\n", ""));
    let check = |trace: bool| {
        let mut command = actionlint_in(tree.root());
        command.args(["check", "--offline", "--debug"]);
        if trace {
            command.arg("--plugin").arg(debug_plugin_component().path());
        }
        command.arg(WORKFLOW).output().unwrap()
    };
    let ordinary = check(false);
    let traced = check(true);
    assert!(ordinary.status.success(), "{}", text(&ordinary.stderr));
    assert!(traced.status.success(), "{}", text(&traced.stderr));
    assert!(text(&ordinary.stdout).contains("missing-permissions"));
    assert!(text(&traced.stderr).contains(text(&ordinary.stdout)));
    similar_asserts::assert_eq!(
        actual: parsed_json(&traced)["steps"][0]["run"]["script"]["text"],
        expected: "echo build"
    );
}

#[test]
fn debug_plugin_preserves_large_documents_and_unknown_inputs() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-debug-plugin-large");
    let workflow = format!(
        "# {}\n{}",
        "x".repeat(70_000),
        indoc! {r#"
        on: push
        permissions: {}
        env: ${{ fromJSON(vars.CI) }}
        jobs:
          build:
            runs-on: ${{ vars.RUNNER }}
            steps:
              - id: show
                run: |
                  echo "first"
                  echo "second"
    "#}
    );
    tree.write(WORKFLOW, &workflow);
    let output = actionlint_in(tree.root())
        .args(["check", "--offline", "--debug", "--plugin"])
        .arg(debug_plugin_component().path())
        .arg(WORKFLOW)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", text(&output.stderr));
    let trace = parsed_json(&output);
    similar_asserts::assert_eq!(actual: trace["document"]["text"], expected: workflow);
    let step = &trace["steps"][0];
    similar_asserts::assert_eq!(actual: step["id"]["text"], expected: "show");
    similar_asserts::assert_eq!(actual: step["run"]["script"]["text"], expected: "echo \"first\"\necho \"second\"\n");
    similar_asserts::assert_eq!(actual: step["run"]["targets"][0]["possible_shells"], expected: json!(["unknown_runner"]));
    similar_asserts::assert_eq!(actual: step["environment"]["unknown_names"][0]["computed"]["line"], expected: 4);
}

#[test]
fn debug_plugin_preserves_unchecked_script_notes() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-debug-plugin-coverage");
    let debug = debug_plugin_component();
    let shellcheck = rshellcheck_plugin_component();
    let report = |components: &[CompiledPluginComponent]| {
        parsed_json(&check_with_plugins(&tree, components, WORKFLOW))
    };
    tree.write(
        WORKFLOW,
        &CLEAN_WORKFLOW.replace("run: echo build", "run: echo build\n        shell: pwsh"),
    );
    let expected = report(&[shellcheck]);
    assert!(
        expected["reasons_for_incompleteness"]
            .as_array()
            .unwrap()
            .iter()
            .any(|note| note["reason"] == r#""pwsh": not checked (no plugin)"#)
    );
    similar_asserts::assert_eq!(actual: report(&[shellcheck, debug]), expected: expected);
    let printed = actionlint_in(tree.root())
        .args(["check", "--offline", "--debug", "--plugin"])
        .arg(shellcheck.path())
        .arg("--plugin")
        .arg(debug.path())
        .arg(WORKFLOW)
        .output()
        .unwrap();
    assert!(printed.status.success(), "{}", text(&printed.stderr));
    similar_asserts::assert_eq!(
        actual: parsed_json(&printed)["steps"][0]["run"]["targets"][0]["possible_shells"][0]["command"]["language"],
        expected: "pwsh"
    );

    tree.write(
        WORKFLOW,
        WORKFLOW_WITH_A_FREQUENT_SCHEDULE_AND_AN_UNKNOWN_SHELL,
    );
    similar_asserts::assert_eq!(actual: report(&[debug]), expected: report(&[]));
}

#[test]
fn debug_plugin_stdout_requires_debug_and_an_explicit_component() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-debug-plugin-silent");
    tree.write(WORKFLOW, CLEAN_WORKFLOW);
    let component = debug_plugin_component().path();
    let explicit = run_in(
        tree.root(),
        &[
            "check",
            "--offline",
            "--plugin",
            component.to_str().unwrap(),
        ],
    );
    std::fs::copy(component, tree.path("debug.wasm")).unwrap();
    tree.write(
        ".github/actionlint.yaml",
        "plugins:\n  - name: debug\n    component: debug.wasm\n",
    );
    let configured = run_in(tree.root(), &["check", "--offline", "--debug"]);
    let mixed = actionlint_in(tree.root())
        .args(["check", "--offline", "--debug", "--plugin"])
        .arg(step_name_required_plugin_component().path())
        .output()
        .unwrap();
    assert!(mixed.status.success(), "{}", text(&mixed.stderr));
    assert!(text(&mixed.stdout).contains("step has no name"));
    assert!(!text(&mixed.stdout).contains(r#""steps":"#));
    for output in [explicit, configured] {
        assert!(output.status.success(), "{}", text(&output.stderr));
        assert!(output.stdout.is_empty(), "{}", text(&output.stdout));
    }
}

#[test]
fn example_plugin_reports_through_check_and_inline_directive_suppresses_it() {
    let tree = repository_with_unnamed_steps("cli-plugin-flag");
    let output = check_with_plugins(&tree, &[step_name_required_plugin_component()], ".");
    similar_asserts::assert_eq!(
        actual: json_check_report_of(&output),
        expected: JsonCheckReport {
            findings: vec![finding(WORKFLOW, MISSING_STEP_NAME, "warning")],
            checked_files: 1,
            hidden_remote_findings: 0,
            complete: true,
            exit_code: Some(0),
        },
    );
}

fn files_below(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files.extend(files_below(&path));
        } else {
            files.push(path);
        }
    }
    files.sort();
    files
}

#[test]
fn repository_cache_directory_never_supplies_compiled_plugin_code() {
    let tree = ScratchTree::in_target_directory("cli-plugin-cache-inside-the-repository");
    tree.write(".git", "");
    tree.write(WORKFLOW, WORKFLOW_WITH_UNNAMED_STEPS);
    tree.write(
        ".github/actionlint.yaml",
        indoc! {r#"
            network:
              offline: true
              cache-directory: .cache/actionlint
        "#},
    );
    let check_with = |component: CompiledPluginComponent| {
        actionlint_in(tree.root())
            .args(["check", "--json", "--plugin"])
            .arg(component.path())
            .arg(WORKFLOW)
            .output()
            .unwrap()
    };
    similar_asserts::assert_eq!(
        actual: reported_rules(&check_with(step_name_required_plugin_component())),
        expected: ["example:step-name-required"],
    );
    similar_asserts::assert_eq!(
        actual: reported_rules(&check_with(host_protocol_probe_plugin_component())),
        expected: ["misbehaving:misbehave", "inline-suppression"],
    );
    similar_asserts::assert_eq!(
        actual: files_below(&tree.path(".cache/actionlint")),
        expected: Vec::<PathBuf>::new(),
    );
    let output = check_with(step_name_required_plugin_component());
    similar_asserts::assert_eq!(
        actual: (reported_rules(&output), output.status.code()),
        expected: (vec!["example:step-name-required".to_owned()], Some(0)),
    );
}

fn compiled_code_files(directory: &Path) -> Vec<(PathBuf, std::time::SystemTime)> {
    files_below(directory)
        .into_iter()
        .filter(|path| path.extension().is_none())
        .map(|path| {
            let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
            (path, modified)
        })
        .collect()
}

#[test]
fn compiled_plugin_code_lands_in_user_cache_directory_and_next_run_reads_it() {
    let tree = repository_with_unnamed_steps("cli-compiled-plugin-code");
    let user_cache = tree.path("user-cache");
    let compiled_components = user_cache.join("actionlint/compiled-plugin-components");
    let check = || {
        let output = actionlint_command()
            .current_dir(tree.root())
            .args(["check", "--json", "--offline", "--cache-directory"])
            .arg(tree.cache_directory())
            .arg("--plugin")
            .arg(step_name_required_plugin_component().path())
            .env("HOME", tree.path("home"))
            .env("XDG_CACHE_HOME", &user_cache)
            .output()
            .unwrap();
        similar_asserts::assert_eq!(
            actual: (reported_rules(&output), output.status.code()),
            expected: (vec!["example:step-name-required".to_owned()], Some(0)),
        );
    };
    check();
    let written = compiled_code_files(&compiled_components);
    let written_file_directories: Vec<Option<&Path>> = written
        .iter()
        .map(|(path, _)| {
            path.strip_prefix(&compiled_components)
                .ok()
                .and_then(|below| below.iter().next())
                .map(Path::new)
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: written_file_directories,
        expected: vec![Some(Path::new("modules"))],
    );
    check();
    similar_asserts::assert_eq!(
        actual: compiled_code_files(&compiled_components),
        expected: written,
    );
}

#[test]
fn trapping_plugin_leaves_report_incomplete_and_exits_with_status_two() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-trapping-plugin");
    tree.write(
        WORKFLOW,
        indoc! {r#"
            # plugin-trap
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - name: Named step
                    run: echo named
        "#},
    );
    let report = json_check_report_of(&check_with_plugins(
        &tree,
        &[host_protocol_probe_plugin_component()],
        ".",
    ));
    similar_asserts::assert_eq!(
        actual: (report.findings, report.complete, report.exit_code),
        expected: (Vec::new(), false, Some(2)),
    );
}

#[test]
fn plugin_trap_on_one_file_keeps_findings_of_other_rules_plugins_and_files() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-trap-on-one-file");
    let workflow_with_an_unknown_key_and_an_unnamed_step = |marker: &str| {
        formatdoc! {r#"
            # {marker}
            on: push
            colour: red
            permissions: {{}}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo unnamed
        "#}
    };
    tree.write(
        ".github/workflows/trap.yml",
        &workflow_with_an_unknown_key_and_an_unnamed_step("plugin-trap"),
    );
    tree.write(
        WORKFLOW,
        &workflow_with_an_unknown_key_and_an_unnamed_step("ordinary"),
    );
    let output = check_with_plugins(
        &tree,
        &[
            host_protocol_probe_plugin_component(),
            step_name_required_plugin_component(),
        ],
        ".",
    );
    let report = json_check_report_of(&output);
    let unknown_key = |file: &str| finding(file, "syntax-check/unknown-key", "error");
    let missing_step_name = |file: &str| {
        finding(
            file,
            "example:step-name-required/missing-step-name",
            "warning",
        )
    };
    similar_asserts::assert_eq!(
        actual: (report.findings, report.complete, report.exit_code),
        expected: (
            vec![
                finding(WORKFLOW, "misbehaving:misbehave/declared-code", "error"),
                unknown_key(WORKFLOW),
                missing_step_name(WORKFLOW),
                unknown_key(".github/workflows/trap.yml"),
                missing_step_name(".github/workflows/trap.yml"),
            ],
            false,
            Some(2),
        ),
    );
}

#[test]
fn text_report_leaves_trapping_plugin_note_on_standard_error() {
    let tree = ScratchTree::git_repository_in_target_directory("cli-trapping-plugin-oneline");
    tree.write(
        WORKFLOW,
        indoc! {r#"
            # plugin-trap
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - name: Named step
                    run: echo named
        "#},
    );
    for format in ["pretty", "oneline", "text", "gcc", "github"] {
        let output = actionlint_in(tree.root())
            .args(["check", "-o", format, "--offline", "--cache-directory"])
            .arg(tree.cache_directory())
            .arg("--plugin")
            .arg(host_protocol_probe_plugin_component().path())
            .arg(".")
            .output()
            .unwrap();
        let standard_error = text(&output.stderr);
        let note_lines: Vec<Vec<&str>> = standard_error
            .lines()
            .filter(|line| line.split(": ").next() == Some("note"))
            .map(|line| line.split(": ").take(2).collect())
            .collect();
        similar_asserts::assert_eq!(
            actual: (text(&output.stdout), note_lines, output.status.code()),
            expected: (
                "",
                vec![vec![
                    "note",
                    "the analysis is incomplete",
                ]],
                Some(2),
            ),
            "{format}\n{standard_error}"
        );
    }
}

#[test]
fn every_repeated_plugin_flag_runs_its_plugin() {
    let tree = repository_with_unnamed_steps("cli-repeated-plugin-flag");
    let output = check_with_plugins(
        &tree,
        &[
            step_name_required_plugin_component(),
            host_protocol_probe_plugin_component(),
        ],
        ".",
    );
    similar_asserts::assert_eq!(
        actual: (reported_rules(&output), output.status.code()),
        expected: (
            vec![
                "misbehaving:misbehave".to_owned(),
                "example:step-name-required".to_owned(),
            ],
            Some(1),
        ),
    );
}

#[test]
fn unloadable_plugins_are_operational_failures() {
    let tree = repository_with_unnamed_steps("cli-plugins-that-cannot-load");
    let step_name_required = step_name_required_plugin_component().path();
    let check_with = |components: &[&Path]| {
        let mut command = actionlint_in(tree.root());
        command
            .args(["check", "--offline", "--cache-directory"])
            .arg(tree.cache_directory());
        for component in components {
            command.arg("--plugin").arg(component);
        }
        let output = command.output().unwrap();
        (
            text(&output.stdout).to_owned(),
            output.stderr.is_empty(),
            output.status.code(),
        )
    };
    for components in [
        &[Path::new("missing-plugin.wasm")][..],
        &[step_name_required.as_path(), step_name_required.as_path()][..],
    ] {
        similar_asserts::assert_eq!(
            actual: check_with(components),
            expected: (String::new(), false, Some(2)),
            "{components:?}"
        );
    }
    similar_asserts::assert_eq!(actual: tree.cache_directory().exists(), expected: false);
}
