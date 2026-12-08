use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use actionlint_host_interfaces::{
    InMemoryRemoteRepositoryFiles, RemoteFileContent, RemoteFileLocation, RemoteRepository,
    RemoteRepositoryFiles, RemoteRepositoryHost, RemoteRevision, SystemClock,
};
use actionlint_reference_resolution::{
    CachedRemoteRepositoryFiles, DEFAULT_NAMED_REFERENCE_FRESHNESS, NetworkAccess,
    RemoteFileCachePolicy,
};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn invoke_in(directory: &Path, args: &[&str], source: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_actionlint"))
        .current_dir(directory)
        .args(args)
        .env_remove("NO_COLOR")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start native CLI");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn invoke(args: &[&str], source: &str) -> Output {
    invoke_in(&fixtures(), args, source)
}

fn empty_cache_directory() -> String {
    Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-empty-cache")
        .to_string_lossy()
        .into_owned()
}

fn offline_check_in(directory: &Path, args: &[&str]) -> Output {
    let cache_directory = empty_cache_directory();
    let mut arguments = vec!["check", "--offline", "--cache-directory", &cache_directory];
    arguments.extend_from_slice(args);
    let output = invoke_in(directory, &arguments, "");
    assert!(!Path::new(&cache_directory).exists());
    output
}

fn offline_check(args: &[&str]) -> Output {
    offline_check_in(&fixtures(), args)
}

const CHECKOUT_V4_NOT_CACHED: &str = "note: the analysis is incomplete: \"actions/checkout@v4\" is not in the cache and the check runs offline, so its contract is unknown\n";

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

const FINDINGS_PRETTY_REPORT: &str = r#"findings-repository/.github/workflows/ci.yml:4:13: warning: cron expression "* * * * *" runs 1 minute apart at its closest; GitHub runs scheduled workflows at most once every 5 minutes [cron-schedule/schedule-more-frequent-than-five-minutes]
  |
4 |     - cron: "* * * * *"
  |             ^^^^^^^^^^^

findings-repository/.github/workflows/ci.yml:12:11: warning: input "versoin" is not declared by action "./actions/setup"; it accepts "version" [unknown-input/input-not-declared-by-action]
   |
12 |           versoin: "1"
   |           ^^^^^^^

findings-repository/.github/workflows/ci.yml:14:16: error: shell "fish" is not a built-in shell on macOS or Linux; use one of "bash", "pwsh", "python", "sh" or a command with {0} for the script path [shell-name/unknown-shell-name]
   |
14 |         shell: fish
   |                ^^^^

note: the analysis is incomplete: "actions/checkout@v4" is not in the cache and the check runs offline, so its contract is unknown
"#;

const FINDINGS_JSON_REPORT: &str = concat!(
    r#"{"column_unit":"unicode-scalar-values","complete":false,"reasons_for_incompleteness":["\"actions/checkout@v4\" is not in the cache and the check runs offline, so its contract is unknown"],"diagnostics":["#,
    r#"{"rule":"cron-schedule","code":"schedule-more-frequent-than-five-minutes","severity":"warning","message":"cron expression \"* * * * *\" runs 1 minute apart at its closest; GitHub runs scheduled workflows at most once every 5 minutes","location":{"file":"findings-repository/.github/workflows/ci.yml","byte_span":{"start":36,"end":47},"start":{"line":4,"column":13},"end":{"line":4,"column":24}},"reported_through":[],"fixes":[]},"#,
    r#"{"rule":"unknown-input","code":"input-not-declared-by-action","severity":"warning","message":"input \"versoin\" is not declared by action \"./actions/setup\"; it accepts \"version\"","location":{"file":"findings-repository/.github/workflows/ci.yml","byte_span":{"start":189,"end":196},"start":{"line":12,"column":11},"end":{"line":12,"column":18}},"reported_through":[],"fixes":[]},"#,
    r#"{"rule":"shell-name","code":"unknown-shell-name","severity":"error","message":"shell \"fish\" is not a built-in shell on macOS or Linux; use one of \"bash\", \"pwsh\", \"python\", \"sh\" or a command with {0} for the script path","location":{"file":"findings-repository/.github/workflows/ci.yml","byte_span":{"start":240,"end":244},"start":{"line":14,"column":16},"end":{"line":14,"column":20}},"reported_through":[],"fixes":[]}],"#,
    r#""rule_defects":[]}"#,
    "\n",
);

#[test]
fn check_lints_this_repository_offline_through_discovery_resolution_and_analysis() {
    let output = offline_check_in(&repository_root(), &[]);
    let notes = text(&output.stdout);
    assert!(!notes.is_empty());
    for note in notes.lines() {
        assert!(
            note.starts_with("note: the analysis is incomplete: \"")
                && note.ends_with(
                    "\" is not in the cache and the check runs offline, so its contract is unknown"
                ),
            "{note}"
        );
    }
    assert_eq!(
        text(&output.stderr),
        "Checked 5 files: 0 errors, 0 warnings, 0 information\n"
    );
    assert_eq!(output.status.code(), Some(0));
    let output = offline_check_in(&repository_root(), &["--format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["diagnostics"], serde_json::json!([]));
    assert_eq!(report["complete"], false);
    assert_eq!(
        report["reasons_for_incompleteness"]
            .as_array()
            .unwrap()
            .len(),
        notes.lines().count()
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn error_diagnostics_exit_with_status_one_in_both_formats() {
    let output = offline_check(&["findings-repository"]);
    assert_eq!(text(&output.stdout), FINDINGS_PRETTY_REPORT);
    assert_eq!(
        text(&output.stderr),
        "Checked 2 files: 1 error, 2 warnings, 0 information\n"
    );
    assert_eq!(output.status.code(), Some(1));
    let output = offline_check(&["--format", "json", "findings-repository"]);
    assert_eq!(text(&output.stdout), FINDINGS_JSON_REPORT);
    assert_eq!(output.status.code(), Some(1));
    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(parsed["diagnostics"][2]["severity"], "error");
}

#[test]
fn named_files_resolve_local_actions_against_the_current_directory() {
    let cache_directory = empty_cache_directory();
    let output = invoke_in(
        &fixtures().join("findings-repository"),
        &[
            "--offline",
            "--cache-directory",
            &cache_directory,
            ".github/workflows/ci.yml",
        ],
        "",
    );
    assert_eq!(
        text(&output.stdout),
        FINDINGS_PRETTY_REPORT.replace("findings-repository/", "")
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn warnings_alone_exit_with_status_zero() {
    let output = offline_check(&["warnings-repository"]);
    assert_eq!(
        text(&output.stdout),
        [
            "warnings-repository/.github/workflows/ci.yml:7:14: warning: step runs an empty script, so it does nothing; add commands or remove the step [empty-run/empty-run-script]\n",
            "  |\n",
            "7 |       - run: \"\"\n",
            "  |              ^^\n",
            "\n",
            CHECKOUT_V4_NOT_CACHED,
        ]
        .concat()
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn a_clean_repository_prints_only_its_incompleteness_and_the_summary() {
    let output = offline_check(&["clean-repository"]);
    assert_eq!(
        text(&output.stdout),
        "note: the analysis is incomplete: \"actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1\" is not in the cache and the check runs offline, so its contract is unknown\n"
    );
    assert_eq!(
        text(&output.stderr),
        "Checked 2 files: 0 errors, 0 warnings, 0 information\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn operational_failures_exit_with_status_two() {
    let output = offline_check(&["missing-directory"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(text(&output.stdout), "");
    assert_eq!(
        text(&output.stderr),
        "missing-directory: no such file or directory\n"
    );
    let output = offline_check(&["--format", "xml", "clean-repository"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(text(&output.stdout), "");
    assert!(
        text(&output.stderr).contains(
            "unknown report format \"xml\"; choose pretty, text, oneline, gcc, json, jsonl, sarif, github"
        ),
        "{}",
        text(&output.stderr)
    );
}

#[test]
fn version_prints_the_package_version() {
    let output = invoke(&["--version"], "");
    assert_eq!(
        text(&output.stdout),
        format!("{}\n", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn help_prints_the_usage_of_the_default_command() {
    let output = invoke(&["--help"], "");
    assert_eq!(output.status.code(), Some(0));
    assert!(
        text(&output.stdout).contains("Usage: actionlint [paths...] [options]"),
        "{}",
        text(&output.stdout)
    );
}

fn framed(messages: &[&str]) -> String {
    messages
        .iter()
        .map(|message| format!("Content-Length: {}\r\n\r\n{message}", message.len()))
        .collect()
}

const INITIALIZE_REQUEST: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"capabilities":{}}}"#;
const INITIALIZED_NOTIFICATION: &str = r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#;
const EXIT_NOTIFICATION: &str = r#"{"jsonrpc":"2.0","method":"exit"}"#;

fn initialize_response() -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":{{"capabilities":{{"codeActionProvider":{{"codeActionKinds":["quickfix","quickfix.needs-review"]}},"hoverProvider":true,"positionEncoding":"utf-16","textDocumentSync":{{"change":2,"openClose":true}}}},"serverInfo":{{"name":"actionlint","version":"{}"}}}}}}"#,
        env!("CARGO_PKG_VERSION")
    )
}

#[test]
fn lsp_serves_the_protocol_on_standard_input_and_output() {
    let output = invoke(
        &["lsp"],
        &framed(&[
            INITIALIZE_REQUEST,
            INITIALIZED_NOTIFICATION,
            r#"{"jsonrpc":"2.0","id":2,"method":"shutdown"}"#,
            EXIT_NOTIFICATION,
        ]),
    );
    assert_eq!(
        text(&output.stdout),
        framed(&[
            &initialize_response(),
            r#"{"jsonrpc":"2.0","id":2,"result":null}"#
        ])
    );
    assert_eq!(text(&output.stderr), "");
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn lsp_applies_the_configuration_file_that_actionlint_config_names() {
    let repository = fixtures().join("findings-repository");
    let workflow = repository.join(".github/workflows/ci.yml");
    let configuration = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lsp-actionlint-config.yaml");
    std::fs::write(
        &configuration,
        "network:\n  offline: true\nlint:\n  rules:\n    disable: [shell-name]\n",
    )
    .unwrap();
    let initialize = format!(
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"processId":null,"capabilities":{{}},"workspaceFolders":[{{"uri":"file://{}","name":"findings"}}]}}}}"#,
        repository.display()
    );
    let open = serde_json::json!({
        "jsonrpc": "2.0",
        "method": "textDocument/didOpen",
        "params": { "textDocument": {
            "uri": format!("file://{}", workflow.display()),
            "languageId": "yaml",
            "version": 1,
            "text": std::fs::read_to_string(&workflow).unwrap()
        } }
    })
    .to_string();
    let mut child = Command::new(env!("CARGO_BIN_EXE_actionlint"))
        .current_dir(fixtures())
        .arg("lsp")
        .env("ACTIONLINT_CONFIG", &configuration)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(
            framed(&[
                &initialize,
                INITIALIZED_NOTIFICATION,
                &open,
                r#"{"jsonrpc":"2.0","id":2,"method":"shutdown"}"#,
                EXIT_NOTIFICATION,
            ])
            .as_bytes(),
        )
        .unwrap();
    let output = child.wait_with_output().unwrap();
    std::fs::remove_file(&configuration).unwrap();
    let stdout = text(&output.stdout);
    assert!(
        stdout.contains(r#""code":"input-not-declared-by-action""#),
        "{stdout}"
    );
    assert!(
        !stdout.contains(r#""code":"unknown-shell-name""#),
        "{stdout}"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn lsp_exits_with_status_1_without_a_shutdown_request_and_2_on_a_protocol_failure() {
    let output = invoke(
        &["lsp"],
        &framed(&[
            INITIALIZE_REQUEST,
            INITIALIZED_NOTIFICATION,
            EXIT_NOTIFICATION,
        ]),
    );
    assert_eq!(text(&output.stdout), framed(&[&initialize_response()]));
    assert_eq!(output.status.code(), Some(1));
    let output = invoke(&["lsp"], &framed(&[INITIALIZED_NOTIFICATION]));
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        text(&output.stderr),
        "the protocol failed: disconnected channel\n"
    );
}

#[test]
fn yaml_syntax_errors_reach_the_report_through_the_syntax_check_rule() {
    let output = offline_check(&["syntax-error-repository"]);
    assert_eq!(
        text(&output.stdout),
        concat!(
            "syntax-error-repository/.github/workflows/ci.yml:2:7: error: flow collection is never closed [syntax-check/unterminated-flow-collection]\n",
            "  |\n",
            "2 | jobs: [\n",
            "  |       ^\n",
            "\n",
            "syntax-error-repository/.github/workflows/ci.yml:2:7: error: value is a sequence; expected a mapping [syntax-check/wrong-value-shape]\n",
            "  |\n",
            "2 | jobs: [\n",
            "  |       ^\n",
            "\n",
        )
    );
    assert_eq!(
        text(&output.stderr),
        "Checked 1 file: 2 errors, 0 warnings, 0 information\n"
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn check_reads_remote_contracts_offline_from_a_warm_cache_directory() {
    let cache_directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cli-warm-cache");
    match std::fs::remove_dir_all(&cache_directory) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => panic!("{error}"),
        _ => {}
    }
    let checkout = RemoteFileLocation {
        revision: RemoteRevision {
            repository: RemoteRepository {
                host: RemoteRepositoryHost::GitHubDotCom,
                owner: "actions".to_owned(),
                name: "checkout".to_owned(),
            },
            git_ref: "v4".to_owned(),
        },
        path: "action.yml".to_owned(),
    };
    let warming = CachedRemoteRepositoryFiles::new(
        InMemoryRemoteRepositoryFiles::new().with_file(
            &checkout,
            "name: Checkout\ndescription: d\ninputs:\n  repository:\n    required: true\nruns:\n  using: node24\n  main: dist/index.js\n",
        ),
        SystemClock,
        &cache_directory,
        RemoteFileCachePolicy {
            network_access: NetworkAccess::Online,
            named_reference_freshness: DEFAULT_NAMED_REFERENCE_FRESHNESS,
        },
    );
    assert!(matches!(
        warming.fetch_file(&checkout),
        Ok(RemoteFileContent::Found(_))
    ));
    let output = invoke(
        &[
            "check",
            "--offline",
            "--cache-directory",
            cache_directory.to_str().unwrap(),
            "warnings-repository",
        ],
        "",
    );
    assert_eq!(
        text(&output.stdout),
        concat!(
            "warnings-repository/.github/workflows/ci.yml:6:15: warning: action \"actions/checkout@v4\" requires input \"repository\", which has no default; supply it under \"with\" [required-input/required-input-not-supplied]\n",
            "  |\n",
            "6 |       - uses: actions/checkout@v4\n",
            "  |               ^^^^^^^^^^^^^^^^^^^\n",
            "\n",
            "warnings-repository/.github/workflows/ci.yml:7:14: warning: step runs an empty script, so it does nothing; add commands or remove the step [empty-run/empty-run-script]\n",
            "  |\n",
            "7 |       - run: \"\"\n",
            "  |              ^^\n",
            "\n",
        )
    );
    assert_eq!(output.status.code(), Some(0));
    std::fs::remove_dir_all(&cache_directory).unwrap();
}

fn example_plugin_component(file_name: &str) -> String {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("../wasm32-wasip2/release")
        .join(file_name);
    assert!(
        path.is_file(),
        "{}: `mise run plugins:examples` builds the example plugin components",
        path.display()
    );
    path.to_string_lossy().into_owned()
}

fn check_with_plugins(repository: &str, components: &[&str], extra: &[&str]) -> Output {
    let cache_directory = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-plugin-cache")
        .to_string_lossy()
        .into_owned();
    let mut arguments = vec!["check", "--offline", "--cache-directory", &cache_directory];
    let plugins: Vec<String> = components
        .iter()
        .map(|component| example_plugin_component(component))
        .collect();
    for plugin in &plugins {
        arguments.extend(["--plugin", plugin.as_str()]);
    }
    arguments.extend_from_slice(extra);
    arguments.push(repository);
    invoke(&arguments, "")
}

const STEP_NAME_REQUIRED_PLUGIN: &str = "actionlint_example_step_name_required_plugin.wasm";
const MISBEHAVING_PLUGIN: &str = "actionlint_example_misbehaving_plugin.wasm";

#[test]
fn the_example_plugin_reports_through_check_and_an_inline_directive_suppresses_it() {
    let output = check_with_plugins("plugin-repository", &[STEP_NAME_REQUIRED_PLUGIN], &[]);
    assert_eq!(
        text(&output.stdout),
        concat!(
            "plugin-repository/.github/workflows/ci.yml:9:9: warning: step has no name [example:step-name-required/missing-step-name]\n",
            "  |\n",
            "9 |       - run: echo unnamed\n",
            "  |         ^^^^^^^^^^^^^^^^^\n",
            "\n",
        )
    );
    assert_eq!(
        text(&output.stderr),
        "Checked 1 file: 0 errors, 1 warning, 0 information\n"
    );
    assert_eq!(output.status.code(), Some(0));
    let output = check_with_plugins(
        "plugin-repository",
        &[STEP_NAME_REQUIRED_PLUGIN],
        &["--format", "json"],
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["complete"], true);
    assert_eq!(
        report["diagnostics"][0]["rule"],
        "example:step-name-required"
    );
    assert_eq!(report["diagnostics"][0]["code"], "missing-step-name");
    assert_eq!(report["diagnostics"].as_array().unwrap().len(), 1);
}

#[test]
fn a_trapping_plugin_is_reported_as_a_plugin_failure_with_status_two() {
    let output = check_with_plugins("trapping-plugin-repository", &[MISBEHAVING_PLUGIN], &[]);
    assert_eq!(
        text(&output.stdout),
        "note: the analysis is incomplete: plugin misbehaving failed to check trapping-plugin-repository/.github/workflows/ci.yml with rule misbehaving:misbehave: it trapped: wasm trap: wasm `unreachable` instruction executed\n"
    );
    assert_eq!(
        text(&output.stderr),
        "Checked 1 file: 0 errors, 0 warnings, 0 information\n"
    );
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn every_repeated_plugin_flag_runs_its_plugin() {
    let output = check_with_plugins(
        "plugin-repository",
        &[STEP_NAME_REQUIRED_PLUGIN, MISBEHAVING_PLUGIN],
        &["--format", "json"],
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let rules: Vec<&str> = report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|diagnostic| diagnostic["rule"].as_str().unwrap())
        .collect();
    assert_eq!(
        rules,
        ["misbehaving:misbehave", "example:step-name-required"]
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn plugins_that_cannot_load_are_operational_failures() {
    let missing = fixtures().join("plugin-repository/missing-plugin.wasm");
    let output = invoke(
        &[
            "check",
            "--offline",
            "--cache-directory",
            &empty_cache_directory(),
            "--plugin",
            missing.to_str().unwrap(),
            "plugin-repository",
        ],
        "",
    );
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(text(&output.stdout), "");
    assert!(
        text(&output.stderr).starts_with(&format!(
            "plugin component {} cannot be read: ",
            missing.display()
        )),
        "{}",
        text(&output.stderr)
    );
    assert!(!Path::new(&empty_cache_directory()).exists());
    let output = check_with_plugins(
        "plugin-repository",
        &[STEP_NAME_REQUIRED_PLUGIN, STEP_NAME_REQUIRED_PLUGIN],
        &[],
    );
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        text(&output.stderr),
        "two plugin components are named example\n"
    );
}
