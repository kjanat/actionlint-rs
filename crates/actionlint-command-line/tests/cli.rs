use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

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

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

const FINDINGS_PRETTY_REPORT: &str = r#"findings-repository/.github/workflows/ci.yml:4:13: warning: cron expression "* * * * *" runs 1 minute apart at its closest; GitHub runs scheduled workflows at most once every 5 minutes [cron-schedule/schedule-more-frequent-than-five-minutes]
  |
4 |     - cron: "* * * * *"
  |             ^^^^^^^^^^^

findings-repository/.github/workflows/ci.yml:9:15: warning: action "actions/checkout@v4" uses ref "v4"; pin it to a full commit SHA of 40 or 64 hexadecimal digits [unpinned-reference/action-not-pinned-to-commit]
  |
9 |       - uses: actions/checkout@v4
  |               ^^^^^^^^^^^^^^^^^^^

findings-repository/.github/workflows/ci.yml:12:11: warning: input "versoin" is not declared by action "./actions/setup"; it accepts "version" [unknown-input/input-not-declared-by-action]
   |
12 |           versoin: "1"
   |           ^^^^^^^

findings-repository/.github/workflows/ci.yml:14:16: error: shell "fish" is not a built-in shell on macOS or Linux; use one of "bash", "pwsh", "python", "sh" or a command with {0} for the script path [shell-name/unknown-shell-name]
   |
14 |         shell: fish
   |                ^^^^

"#;

const FINDINGS_JSON_REPORT: &str = concat!(
    r#"{"column_unit":"unicode-scalar-values","complete":true,"reasons_for_incompleteness":[],"diagnostics":["#,
    r#"{"rule":"cron-schedule","code":"schedule-more-frequent-than-five-minutes","severity":"warning","message":"cron expression \"* * * * *\" runs 1 minute apart at its closest; GitHub runs scheduled workflows at most once every 5 minutes","location":{"file":"findings-repository/.github/workflows/ci.yml","byte_span":{"start":36,"end":47},"start":{"line":4,"column":13},"end":{"line":4,"column":24}},"reported_through":[]},"#,
    r#"{"rule":"unpinned-reference","code":"action-not-pinned-to-commit","severity":"warning","message":"action \"actions/checkout@v4\" uses ref \"v4\"; pin it to a full commit SHA of 40 or 64 hexadecimal digits","location":{"file":"findings-repository/.github/workflows/ci.yml","byte_span":{"start":115,"end":134},"start":{"line":9,"column":15},"end":{"line":9,"column":34}},"reported_through":[]},"#,
    r#"{"rule":"unknown-input","code":"input-not-declared-by-action","severity":"warning","message":"input \"versoin\" is not declared by action \"./actions/setup\"; it accepts \"version\"","location":{"file":"findings-repository/.github/workflows/ci.yml","byte_span":{"start":189,"end":196},"start":{"line":12,"column":11},"end":{"line":12,"column":18}},"reported_through":[]},"#,
    r#"{"rule":"shell-name","code":"unknown-shell-name","severity":"error","message":"shell \"fish\" is not a built-in shell on macOS or Linux; use one of \"bash\", \"pwsh\", \"python\", \"sh\" or a command with {0} for the script path","location":{"file":"findings-repository/.github/workflows/ci.yml","byte_span":{"start":240,"end":244},"start":{"line":14,"column":16},"end":{"line":14,"column":20}},"reported_through":[]}],"#,
    r#""rule_defects":[]}"#,
    "\n",
);

#[test]
fn check_lints_this_repository_through_discovery_resolution_and_analysis() {
    let output = invoke_in(&repository_root(), &["check"], "");
    assert_eq!(text(&output.stdout), "");
    assert_eq!(
        text(&output.stderr),
        "Checked 4 files: 0 errors, 0 warnings, 0 information\n"
    );
    assert_eq!(output.status.code(), Some(0));
    let output = invoke_in(&repository_root(), &["check", "--format", "json"], "");
    assert_eq!(
        text(&output.stdout),
        "{\"column_unit\":\"unicode-scalar-values\",\"complete\":true,\"reasons_for_incompleteness\":[],\"diagnostics\":[],\"rule_defects\":[]}\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn error_diagnostics_exit_with_status_one_in_both_formats() {
    let output = invoke(&["check", "findings-repository"], "");
    assert_eq!(text(&output.stdout), FINDINGS_PRETTY_REPORT);
    assert_eq!(
        text(&output.stderr),
        "Checked 2 files: 1 error, 3 warnings, 0 information\n"
    );
    assert_eq!(output.status.code(), Some(1));
    let output = invoke(&["check", "--format", "json", "findings-repository"], "");
    assert_eq!(text(&output.stdout), FINDINGS_JSON_REPORT);
    assert_eq!(output.status.code(), Some(1));
    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(parsed["diagnostics"][3]["severity"], "error");
}

#[test]
fn named_files_resolve_local_actions_against_the_current_directory() {
    let output = invoke_in(
        &fixtures().join("findings-repository"),
        &[".github/workflows/ci.yml"],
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
    let output = invoke(&["check", "warnings-repository"], "");
    assert_eq!(
        text(&output.stdout),
        concat!(
            "warnings-repository/.github/workflows/ci.yml:6:15: warning: action \"actions/checkout@v4\" uses ref \"v4\"; pin it to a full commit SHA of 40 or 64 hexadecimal digits [unpinned-reference/action-not-pinned-to-commit]\n",
            "  |\n",
            "6 |       - uses: actions/checkout@v4\n",
            "  |               ^^^^^^^^^^^^^^^^^^^\n",
            "\n",
        )
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn a_clean_repository_prints_only_the_summary() {
    let output = invoke(&["check", "clean-repository"], "");
    assert_eq!(text(&output.stdout), "");
    assert_eq!(
        text(&output.stderr),
        "Checked 2 files: 0 errors, 0 warnings, 0 information\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn operational_failures_exit_with_status_two() {
    let output = invoke(&["check", "missing-directory"], "");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(text(&output.stdout), "");
    assert_eq!(
        text(&output.stderr),
        "missing-directory: no such file or directory\n"
    );
    let output = invoke(&["check", "--format", "xml", "clean-repository"], "");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(text(&output.stdout), "");
    assert!(
        text(&output.stderr).contains("unknown report format \"xml\"; choose pretty or json"),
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
fn first_slice_stdin_preserves_filename_and_returns_findings_with_partial_coverage() {
    let output = invoke(
        &[
            "first-slice-lint-text",
            "--format",
            "json",
            "--stdin-filename",
            "工作 flow.yaml",
            "-",
        ],
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ${{ imaginary.ref }}\n",
    );
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.is_empty());
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["coverage"]["complete"], false);
    assert_eq!(value["diagnostics"][0]["filepath"], "工作 flow.yaml");
    assert_eq!(value["diagnostics"][0]["kind"], "expression");
}

#[test]
fn first_slice_unknown_configuration_option_is_an_operational_error() {
    let output = invoke(
        &["first-slice-lint-text", "--config-file", "config.yaml", "-"],
        "",
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(
        text(&output.stderr).contains("config-file"),
        "{}",
        text(&output.stderr)
    );
}

#[test]
fn first_slice_clean_file_and_malformed_stdin_have_distinct_exit_statuses() {
    let clean = repository_root().join("tests/fixtures/clean.yml");
    let output = invoke(&["first-slice-lint-text", clean.to_str().unwrap()], "");
    assert_eq!(output.status.code(), Some(0));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["diagnostics"], serde_json::json!([]));
    let output = invoke(&["first-slice-lint-text", "-"], "jobs: [");
    assert_eq!(output.status.code(), Some(1));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(!value["diagnostics"].as_array().unwrap().is_empty());
    assert_eq!(value["diagnostics"][0]["filepath"], "workflow.yaml");
}

#[test]
fn first_slice_input_failures_are_operational_errors() {
    let output = invoke(
        &[
            "first-slice-lint-text",
            "--stdin-filename",
            "name.yml",
            "clean-repository/.github/workflows/ci.yml",
        ],
        "",
    );
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        text(&output.stderr),
        "--stdin-filename only applies to standard input (-)\n"
    );
    let output = invoke(&["first-slice-lint-text", "missing.yml"], "");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(
        text(&output.stderr).starts_with("missing.yml: "),
        "{}",
        text(&output.stderr)
    );
}

#[test]
fn the_first_slice_command_is_hidden_from_help() {
    let output = invoke(&["--help"], "");
    assert_eq!(output.status.code(), Some(0));
    assert!(
        text(&output.stdout).contains("Usage: actionlint [paths...] [options]"),
        "{}",
        text(&output.stdout)
    );
    assert!(!text(&output.stdout).contains("first-slice-lint-text"));
}

#[test]
fn yaml_syntax_errors_reach_the_report_through_the_syntax_check_rule() {
    let output = invoke(&["check", "syntax-error-repository"], "");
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
