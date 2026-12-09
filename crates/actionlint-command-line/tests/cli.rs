use indoc::indoc;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use actionlint_host_interfaces::{
    CommittedFileLocation, InMemoryRemoteRepositoryFiles, RemoteCommit, RemoteFileContent,
    RemoteFileLocation, RemoteRepository, RemoteRepositoryFiles, RemoteRepositoryHost,
    RemoteRevision, RevisionResolution, SystemClock,
};
use actionlint_reference_resolution::{
    CachedRemoteRepositoryFiles, DEFAULT_NAMED_REFERENCE_FRESHNESS, NetworkAccess,
    RemoteFileCachePolicy,
};

mod binary_under_test;

use binary_under_test::actionlint_command;

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn source_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

struct FixtureRepositories {
    directory: PathBuf,
}

impl FixtureRepositories {
    fn for_test(test_name: &str) -> Self {
        let directory = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("cli-{test_name}-{}", std::process::id()));
        match std::fs::remove_dir_all(&directory) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => panic!("{error}"),
            _ => {}
        }
        copy_tree(&source_fixtures(), &directory);
        for entry in std::fs::read_dir(&directory).unwrap() {
            let initialized = Command::new("git")
                .args(["init", "--quiet"])
                .current_dir(entry.unwrap().path())
                .status()
                .unwrap();
            assert!(initialized.success());
        }
        Self { directory }
    }
}

impl Drop for FixtureRepositories {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.directory).unwrap();
    }
}

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn invoke_in(directory: &Path, args: &[&str], source: &str) -> Output {
    let mut child = actionlint_command()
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

fn invoke(fixtures: &FixtureRepositories, args: &[&str], source: &str) -> Output {
    invoke_in(&fixtures.directory, args, source)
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

fn offline_check(fixtures: &FixtureRepositories, args: &[&str]) -> Output {
    offline_check_in(&fixtures.directory, args)
}

const CHECKOUT_V4_NOT_CACHED: &str = "note: the analysis is incomplete: \"actions/checkout@v4\" is not in the cache and the check runs offline, so its contract is unknown\n";

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

const FINDINGS_PRETTY_REPORT: &str = r#"findings-repository/.github/workflows/ci.yml:4:13: warning: cron expression "* * * * *" runs 1 minute apart at its closest, and GitHub runs scheduled workflows at most once every 5 minutes [cron-schedule/schedule-more-frequent-than-five-minutes]
  |
4 |     - cron: "* * * * *"
  |             ^^^^^^^^^^^

findings-repository/.github/workflows/ci.yml:12:11: warning: input "versoin" is not declared by action "./actions/setup" [unknown-input/input-not-declared-by-action]
   |
12 |           versoin: "1"
   |           ^^^^^^^
   = help: it accepts "version"

findings-repository/.github/workflows/ci.yml:14:16: error: shell "fish" is not a built-in shell on macOS or Linux [shell-name/unknown-shell-name]
   |
14 |         shell: fish
   |                ^^^^
   = help: use one of "bash", "pwsh", "python", "sh" or a command with {0} for the script path

note: the analysis is incomplete: "actions/checkout@v4" is not in the cache and the check runs offline, so its contract is unknown
note: the analysis is incomplete: rules invalid-output-file and shellcheck cannot check the run scripts under shell "fish", a shell other than bash and sh in findings-repository/.github/workflows/ci.yml
"#;

const FINDINGS_JSON_REPORT: &str = concat!(
    r#"{"column_unit":"unicode-scalar-values","complete":false,"reasons_for_incompleteness":[{"kind":"reason","reason":"\"actions/checkout@v4\" is not in the cache and the check runs offline, so its contract is unknown","locations":[{"file":"findings-repository/.github/workflows/ci.yml","byte_span":{"start":115,"end":134},"start":{"line":9,"column":15},"end":{"line":9,"column":34}}]},{"kind":"rules-skipped","rules":["invalid-output-file","shellcheck"],"reason":"cannot check the run scripts under shell \"fish\", a shell other than bash and sh in findings-repository/.github/workflows/ci.yml","locations":[{"file":"findings-repository/.github/workflows/ci.yml","byte_span":{"start":210,"end":244},"start":{"line":13,"column":9},"end":{"line":14,"column":20}}]}],"diagnostics":["#,
    r#"{"rule":"cron-schedule","code":"schedule-more-frequent-than-five-minutes","severity":"warning","message":"cron expression \"* * * * *\" runs 1 minute apart at its closest, and GitHub runs scheduled workflows at most once every 5 minutes","location":{"file":"findings-repository/.github/workflows/ci.yml","byte_span":{"start":36,"end":47},"start":{"line":4,"column":13},"end":{"line":4,"column":24}},"reported_through":[],"fixes":[]},"#,
    r#"{"rule":"unknown-input","code":"input-not-declared-by-action","severity":"warning","message":"input \"versoin\" is not declared by action \"./actions/setup\"","help":"it accepts \"version\"","location":{"file":"findings-repository/.github/workflows/ci.yml","byte_span":{"start":189,"end":196},"start":{"line":12,"column":11},"end":{"line":12,"column":18}},"reported_through":[],"fixes":[]},"#,
    r#"{"rule":"shell-name","code":"unknown-shell-name","severity":"error","message":"shell \"fish\" is not a built-in shell on macOS or Linux","help":"use one of \"bash\", \"pwsh\", \"python\", \"sh\" or a command with {0} for the script path","location":{"file":"findings-repository/.github/workflows/ci.yml","byte_span":{"start":240,"end":244},"start":{"line":14,"column":16},"end":{"line":14,"column":20}},"reported_through":[],"fixes":[]}],"#,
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
        "Checked 6 files: 0 errors, 0 warnings, 0 information\n"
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
    let fixtures =
        FixtureRepositories::for_test("error-diagnostics-exit-with-status-one-in-both-formats");
    let output = offline_check(&fixtures, &["findings-repository"]);
    assert_eq!(text(&output.stdout), FINDINGS_PRETTY_REPORT);
    assert_eq!(
        text(&output.stderr),
        "Checked 2 files: 1 error, 2 warnings, 0 information\n"
    );
    assert_eq!(output.status.code(), Some(1));
    let output = offline_check(&fixtures, &["--format", "json", "findings-repository"]);
    assert_eq!(text(&output.stdout), FINDINGS_JSON_REPORT);
    assert_eq!(output.status.code(), Some(1));
    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(parsed["diagnostics"][2]["severity"], "error");
}

#[test]
fn named_files_resolve_local_actions_against_the_current_directory() {
    let fixtures = FixtureRepositories::for_test(
        "named-files-resolve-local-actions-against-the-current-directory",
    );
    let cache_directory = empty_cache_directory();
    let output = invoke_in(
        &fixtures.directory.join("findings-repository"),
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
    let fixtures = FixtureRepositories::for_test("warnings-alone-exit-with-status-zero");
    let output = offline_check(&fixtures, &["warnings-repository"]);
    assert_eq!(
        text(&output.stdout),
        [
            "warnings-repository/.github/workflows/ci.yml:7:14: warning: step runs an empty script, so it does nothing [empty-run/empty-run-script]\n",
            "  |\n",
            "7 |       - run: \"\"\n",
            "  |              ^^\n",
            "  = help: add commands or remove the step\n",
            "\n",
            CHECKOUT_V4_NOT_CACHED,
        ]
        .concat()
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn a_clean_repository_prints_only_its_incompleteness_and_the_summary() {
    let fixtures = FixtureRepositories::for_test(
        "a-clean-repository-prints-only-its-incompleteness-and-the-summary",
    );
    let output = offline_check(&fixtures, &["clean-repository"]);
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
    let fixtures = FixtureRepositories::for_test("operational-failures-exit-with-status-two");
    let output = offline_check(&fixtures, &["missing-directory"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(text(&output.stdout), "");
    assert_eq!(
        text(&output.stderr),
        "missing-directory: no such file or directory\n"
    );
    let output = offline_check(&fixtures, &["--format", "xml", "clean-repository"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(text(&output.stdout), "");
    assert_eq!(
        text(&output.stderr),
        concat!(
            "--output \"xml\" is invalid: unknown report format \"xml\"\n",
            "Hint: choose pretty, text, oneline, gcc, json, jsonl, sarif, github\n",
        )
    );
}

#[test]
fn version_prints_the_package_version() {
    let fixtures = FixtureRepositories::for_test("version-prints-the-package-version");
    let output = invoke(&fixtures, &["--version"], "");
    assert_eq!(
        text(&output.stdout),
        format!("{}\n", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn help_prints_the_usage_of_the_default_command() {
    let fixtures = FixtureRepositories::for_test("help-prints-the-usage-of-the-default-command");
    let output = invoke(&fixtures, &["--help"], "");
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
        .map(|message| {
            format!(
                concat!("Content-Length: {length}\r\n", "\r\n", "{message}",),
                length = message.len(),
                message = message
            )
        })
        .collect()
}

fn read_framed_message(reader: &mut impl BufRead) -> String {
    let mut content_length = None;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).unwrap();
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
    String::from_utf8(body).unwrap()
}

const INITIALIZE_REQUEST: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"capabilities":{}}}"#;
const INITIALIZED_NOTIFICATION: &str = r#"{"jsonrpc":"2.0","method":"initialized","params":{}}"#;
const EXIT_NOTIFICATION: &str = r#"{"jsonrpc":"2.0","method":"exit"}"#;

fn initialize_response() -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":1,"result":{{"capabilities":{{"codeActionProvider":{{"codeActionKinds":["quickfix","quickfix.needs-review"]}},"hoverProvider":true,"positionEncoding":"utf-16","renameProvider":{{"prepareProvider":true}},"textDocumentSync":{{"change":2,"openClose":true}}}},"serverInfo":{{"name":"actionlint","version":"{}"}}}}}}"#,
        env!("CARGO_PKG_VERSION")
    )
}

#[test]
fn lsp_serves_the_protocol_on_standard_input_and_output() {
    let fixtures =
        FixtureRepositories::for_test("lsp-serves-the-protocol-on-standard-input-and-output");
    let output = invoke(
        &fixtures,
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
    let fixtures = FixtureRepositories::for_test(
        "lsp-applies-the-configuration-file-that-actionlint-config-names",
    );
    let repository = fixtures.directory.join("findings-repository");
    let workflow = repository.join(".github/workflows/ci.yml");
    let configuration = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("lsp-actionlint-config-{}.yaml", std::process::id()));
    std::fs::write(
        &configuration,
        indoc! {r#"
            network:
              offline: true
            lint:
              rules:
                disable: [shell-name]
        "#},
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
    let workflow_uri = format!("file://{}", workflow.display());
    let mut child = actionlint_command()
        .current_dir(&fixtures.directory)
        .arg("lsp")
        .env("ACTIONLINT_CONFIG", &configuration)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    stdin
        .write_all(framed(&[&initialize, INITIALIZED_NOTIFICATION, &open]).as_bytes())
        .unwrap();
    let diagnostics = loop {
        let message: serde_json::Value =
            serde_json::from_str(&read_framed_message(&mut stdout)).unwrap();
        if message["method"] == "textDocument/publishDiagnostics"
            && message["params"]["uri"] == workflow_uri.as_str()
        {
            break message["params"]["diagnostics"].clone();
        }
    };
    stdin
        .write_all(
            framed(&[
                r#"{"jsonrpc":"2.0","id":2,"method":"shutdown"}"#,
                EXIT_NOTIFICATION,
            ])
            .as_bytes(),
        )
        .unwrap();
    drop(stdin);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&read_framed_message(&mut stdout)).unwrap(),
        serde_json::json!({ "jsonrpc": "2.0", "id": 2, "result": null })
    );
    let status = child.wait().unwrap();
    std::fs::remove_file(&configuration).unwrap();
    let codes: Vec<&str> = diagnostics
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|diagnostic| diagnostic["code"].as_str())
        .collect();
    assert!(codes.contains(&"input-not-declared-by-action"), "{codes:?}");
    assert!(!codes.contains(&"unknown-shell-name"), "{codes:?}");
    assert_eq!(status.code(), Some(0));
}

#[test]
fn lsp_exits_with_status_1_without_a_shutdown_request_and_2_on_a_protocol_failure() {
    let fixtures = FixtureRepositories::for_test(
        "lsp-exits-with-status-1-without-a-shutdown-request-and-2-on-a-protocol-failure",
    );
    let output = invoke(
        &fixtures,
        &["lsp"],
        &framed(&[
            INITIALIZE_REQUEST,
            INITIALIZED_NOTIFICATION,
            EXIT_NOTIFICATION,
        ]),
    );
    assert_eq!(text(&output.stdout), framed(&[&initialize_response()]));
    assert_eq!(output.status.code(), Some(1));
    let output = invoke(&fixtures, &["lsp"], &framed(&[INITIALIZED_NOTIFICATION]));
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        text(&output.stderr),
        "the protocol failed: disconnected channel\n"
    );
}

#[test]
fn yaml_syntax_errors_reach_the_report_through_the_syntax_check_rule() {
    let fixtures = FixtureRepositories::for_test(
        "yaml-syntax-errors-reach-the-report-through-the-syntax-check-rule",
    );
    let output = offline_check(&fixtures, &["syntax-error-repository"]);
    assert_eq!(
        text(&output.stdout),
        concat!(
            "syntax-error-repository/.github/workflows/ci.yml:2:7: error: flow collection is never closed [syntax-check/unterminated-flow-collection]\n",
            "  |\n",
            "2 | jobs: [\n",
            "  |       ^\n",
            "\n",
            "syntax-error-repository/.github/workflows/ci.yml:2:7: error: value is a sequence, and a mapping is expected here [syntax-check/wrong-value-shape]\n",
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
    let fixtures = FixtureRepositories::for_test(
        "check-reads-remote-contracts-offline-from-a-warm-cache-directory",
    );
    let cache_directory = fixtures.directory.join("warm-cache");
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
        ),
        SystemClock,
        &cache_directory,
        RemoteFileCachePolicy {
            network_access: NetworkAccess::Online,
            named_reference_freshness: DEFAULT_NAMED_REFERENCE_FRESHNESS,
        },
    );
    let Ok(RevisionResolution::Commit(commit)) = warming.resolve_revision(&checkout.revision)
    else {
        panic!("actions/checkout@v4 resolves to a commit");
    };
    assert!(matches!(
        warming.fetch_file(&CommittedFileLocation {
            commit: RemoteCommit {
                repository: checkout.revision.repository.clone(),
                commit,
            },
            path: checkout.path.clone(),
        }),
        Ok(RemoteFileContent::Found(_))
    ));
    let output = invoke(
        &fixtures,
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
            "warnings-repository/.github/workflows/ci.yml:6:15: warning: action \"actions/checkout@v4\" requires input \"repository\", which has no default [required-input/required-input-not-supplied]\n",
            "  |\n",
            "6 |       - uses: actions/checkout@v4\n",
            "  |               ^^^^^^^^^^^^^^^^^^^\n",
            "  = help: supply it under \"with\"\n",
            "\n",
            "warnings-repository/.github/workflows/ci.yml:7:14: warning: step runs an empty script, so it does nothing [empty-run/empty-run-script]\n",
            "  |\n",
            "7 |       - run: \"\"\n",
            "  |              ^^\n",
            "  = help: add commands or remove the step\n",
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

fn check_with_plugins(
    fixtures: &FixtureRepositories,
    repository: &str,
    components: &[&str],
    extra: &[&str],
) -> Output {
    let cache_directory = fixtures
        .directory
        .join("plugin-cache")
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
    invoke(fixtures, &arguments, "")
}

const STEP_NAME_REQUIRED_PLUGIN: &str = "actionlint_example_step_name_required_plugin.wasm";
const MISBEHAVING_PLUGIN: &str = "actionlint_example_misbehaving_plugin.wasm";

#[test]
fn the_example_plugin_reports_through_check_and_an_inline_directive_suppresses_it() {
    let fixtures = FixtureRepositories::for_test(
        "the-example-plugin-reports-through-check-and-an-inline-directive-suppresses-it",
    );
    let output = check_with_plugins(
        &fixtures,
        "plugin-repository",
        &[STEP_NAME_REQUIRED_PLUGIN],
        &[],
    );
    assert_eq!(
        text(&output.stdout),
        concat!(
            "plugin-repository/.github/workflows/ci.yml:9:9: warning: step has no name [example:step-name-required/missing-step-name]\n",
            "  |\n",
            "9 |       - run: echo unnamed\n",
            "  |         ^^^^^^^^^^^^^^^^^\n",
            "  = help: add a \"name\" key that says what the step does\n",
            "\n",
        )
    );
    assert_eq!(
        text(&output.stderr),
        "Checked 1 file: 0 errors, 1 warning, 0 information\n"
    );
    assert_eq!(output.status.code(), Some(0));
    let output = check_with_plugins(
        &fixtures,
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
fn a_cache_directory_inside_the_repository_never_supplies_compiled_plugin_code() {
    let fixtures = FixtureRepositories::for_test(
        "a-cache-directory-inside-the-repository-never-supplies-compiled-plugin-code",
    );
    let repository = fixtures.directory.join("repository-with-plugin-cache");
    std::fs::create_dir_all(repository.join(".github/workflows")).unwrap();
    std::fs::write(repository.join(".git"), "").unwrap();
    std::fs::copy(
        source_fixtures().join("plugin-repository/.github/workflows/ci.yml"),
        repository.join(".github/workflows/ci.yml"),
    )
    .unwrap();
    std::fs::write(
        repository.join(".github/actionlint.yaml"),
        indoc! {r#"
            network:
              offline: true
              cache-directory: .cache/actionlint
        "#},
    )
    .unwrap();
    let configured_cache = repository.join(".cache/actionlint");
    let step_name_required = example_plugin_component(STEP_NAME_REQUIRED_PLUGIN);
    let misbehaving = example_plugin_component(MISBEHAVING_PLUGIN);
    let check_with = |component: &str| {
        invoke_in(
            &repository,
            &[
                "check",
                "--plugin",
                component,
                "--format",
                "json",
                ".github/workflows/ci.yml",
            ],
            "",
        )
    };
    let reported_rules = |output: &Output| -> Vec<String> {
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .map(|diagnostic| diagnostic["rule"].as_str().unwrap().to_owned())
            .collect()
    };
    let output = check_with(&step_name_required);
    assert_eq!(reported_rules(&output), ["example:step-name-required"]);
    let output = check_with(&misbehaving);
    assert_eq!(
        reported_rules(&output),
        ["misbehaving:misbehave", "inline-suppression"]
    );
    assert_eq!(files_below(&configured_cache), Vec::<PathBuf>::new());
    let output = check_with(&step_name_required);
    assert_eq!(reported_rules(&output), ["example:step-name-required"]);
    assert_eq!(output.status.code(), Some(0));
    std::fs::remove_dir_all(&repository).unwrap();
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
fn compiled_plugin_code_lands_in_the_user_cache_directory_and_the_next_run_reads_it() {
    let fixtures = FixtureRepositories::for_test(
        "compiled-plugin-code-lands-in-the-user-cache-directory-and-the-next-run-reads-it",
    );
    let user_cache = fixtures.directory.join("user-cache");
    let compiled_components = user_cache.join("actionlint/compiled-plugin-components");
    let remote_cache = fixtures
        .directory
        .join("plugin-cache")
        .to_string_lossy()
        .into_owned();
    let plugin = example_plugin_component(STEP_NAME_REQUIRED_PLUGIN);
    let check = || {
        let output = actionlint_command()
            .current_dir(&fixtures.directory)
            .args([
                "check",
                "--offline",
                "--cache-directory",
                &remote_cache,
                "--plugin",
                &plugin,
                "--format",
                "json",
                "plugin-repository",
            ])
            .env("HOME", fixtures.directory.join("home"))
            .env("XDG_CACHE_HOME", &user_cache)
            .output()
            .unwrap();
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            report["diagnostics"][0]["rule"],
            "example:step-name-required"
        );
        assert_eq!(output.status.code(), Some(0));
    };
    check();
    let written = compiled_code_files(&compiled_components);
    assert_eq!(written.len(), 1, "{written:?}");
    assert!(
        written[0]
            .0
            .starts_with(compiled_components.join("modules"))
    );
    check();
    assert_eq!(compiled_code_files(&compiled_components), written);
}

fn rust_sources_below(directory: &Path) -> Vec<PathBuf> {
    files_below(directory)
        .into_iter()
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .collect()
}

#[test]
fn every_run_of_the_binary_under_test_gets_a_user_cache_home_in_the_target_directory() {
    let command = actionlint_command();
    let environment: Vec<(String, Option<PathBuf>)> = command
        .get_envs()
        .map(|(name, value)| {
            (
                name.to_string_lossy().into_owned(),
                value.map(PathBuf::from),
            )
        })
        .collect();
    let target_directory = Path::new(env!("CARGO_TARGET_TMPDIR"));
    for variable in ["HOME", "XDG_CACHE_HOME"] {
        let value = environment
            .iter()
            .find(|(name, _)| name == variable)
            .and_then(|(_, value)| value.clone());
        assert!(
            value
                .as_deref()
                .is_some_and(|path| path.starts_with(target_directory)),
            "{variable} = {value:?}"
        );
    }
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let helper = tests.join("binary_under_test/mod.rs");
    let binary_variable = concat!("CARGO_BIN_EXE", "_actionlint");
    let cache_home_removals = [
        concat!("env_remove(\"", "HOME\")"),
        concat!("env_remove(\"", "XDG_CACHE_HOME\")"),
        concat!("env_", "clear()"),
    ];
    for source in rust_sources_below(&tests) {
        if source == helper {
            continue;
        }
        let text = std::fs::read_to_string(&source).unwrap();
        assert!(
            !text.contains(binary_variable),
            "{} starts the binary without actionlint_command()",
            source.display()
        );
        for removal in cache_home_removals {
            assert!(
                !text.contains(removal),
                "{} calls {removal} on the binary under test",
                source.display()
            );
        }
    }
}

#[test]
fn a_trapping_plugin_is_reported_as_a_plugin_failure_with_status_two() {
    let fixtures = FixtureRepositories::for_test(
        "a-trapping-plugin-is-reported-as-a-plugin-failure-with-status-two",
    );
    let output = check_with_plugins(
        &fixtures,
        "trapping-plugin-repository",
        &[MISBEHAVING_PLUGIN],
        &[],
    );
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
    let fixtures = FixtureRepositories::for_test("every-repeated-plugin-flag-runs-its-plugin");
    let output = check_with_plugins(
        &fixtures,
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
    let fixtures =
        FixtureRepositories::for_test("plugins-that-cannot-load-are-operational-failures");
    let missing = fixtures
        .directory
        .join("plugin-repository/missing-plugin.wasm");
    let output = invoke(
        &fixtures,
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
        &fixtures,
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

#[test]
fn a_plugin_built_for_an_unsupported_plugin_interface_version_is_an_operational_failure() {
    let fixtures = FixtureRepositories::for_test(
        "a-plugin-built-for-an-unsupported-plugin-interface-version-is-an-operational-failure",
    );
    let mut component = std::fs::read(example_plugin_component(STEP_NAME_REQUIRED_PLUGIN)).unwrap();
    for interface in ["rules", "types"] {
        let working = format!("actionlint:plugin/{interface}@0.0.0");
        let unsupported = format!("actionlint:plugin/{interface}@0.9.0");
        while let Some(position) = component
            .windows(working.len())
            .position(|window| window == working.as_bytes())
        {
            component[position..position + working.len()].copy_from_slice(unsupported.as_bytes());
        }
    }
    let plugin = fixtures.directory.join("step-name-required-0.9.0.wasm");
    std::fs::write(&plugin, component).unwrap();
    let output = invoke(
        &fixtures,
        &[
            "check",
            "--offline",
            "--cache-directory",
            &empty_cache_directory(),
            "--plugin",
            plugin.to_str().unwrap(),
            "plugin-repository",
        ],
        "",
    );
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(text(&output.stdout), "");
    assert_eq!(
        text(&output.stderr),
        format!(
            "plugin component {} was built for the plugin interface actionlint:plugin@0.9.0. This \
             actionlint supports actionlint:plugin@0.0.0. Rebuild the plugin with \
             actionlint-plugin-sdk {}.\n",
            plugin.display(),
            env!("CARGO_PKG_VERSION")
        )
    );
}
