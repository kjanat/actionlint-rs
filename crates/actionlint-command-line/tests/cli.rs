use std::{
    io::Write,
    process::{Command, Output, Stdio},
};

fn invoke(args: &[&str], source: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_actionlint"))
        .args(args)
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

#[test]
fn stdin_preserves_filename_and_returns_findings_with_partial_coverage() {
    let output = invoke(
        &[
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
fn unknown_configuration_option_is_an_operational_error() {
    let output = invoke(&["--config-file", "config.yaml", "-"], "");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("unsupported option: --config-file")
    );
}

#[test]
fn clean_file_and_malformed_stdin_have_distinct_exit_statuses() {
    let output = invoke(
        &[concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/clean.yml"
        )],
        "",
    );
    assert_eq!(output.status.code(), Some(0));
    let output = invoke(&["-"], "jobs: [");
    assert_eq!(output.status.code(), Some(1));
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(!value["diagnostics"].as_array().unwrap().is_empty());
}
