use indoc::indoc;
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;
use std::process::{Command, Output, Stdio};

use actionlint::configuration::editing::starter_configuration;
use actionlint::configuration::{ConfigurationFormat, default_configuration_file_path};
use actionlint::report_rendering::{ReportFormat, ReportOptions, TerminalColors, render_report};
use actionlint::{
    CheckSettings, builtin_rule_listings, check_configuration_file, effective_settings,
    render_rules_listing, rule_explanation,
};
use actionlint_builtin_rules::builtin_rule_set;
use actionlint_command_line::terminal_output::unified_diff;
use actionlint_compiled_plugin_components_for_tests::{
    host_protocol_probe_plugin_component, step_name_required_plugin_component,
};
use actionlint_project_model::hosts_without_effects::InMemoryFileSystem;
use serde_json::{Value, json};

use crate::command_line_test_support::{
    Finding, JsonCheckReport, ScratchTree, actionlint_in, finding, findings_of_json_report,
    json_check_report_of, offline_json_check_report, parsed_json, run_in, text,
};

const WORKFLOW: &str = ".github/workflows/ci.yml";

const DEPRECATED_COMMAND: &str = "deprecated-commands/deprecated-workflow-command";

const WORKFLOW_WITH_A_DEPRECATED_COMMAND: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo "::set-output name=a::b"
"#};

const DEPRECATED_COMMANDS_AS_WARNING: &str = indoc! {r#"
    [lint.rules.correctness]
    deprecated-commands = "warn"
"#};

const CLEAN_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo build
"#};

fn repository_with_a_deprecated_command(name: &str) -> ScratchTree {
    let tree = ScratchTree::git_repository_in_target_directory(name);
    tree.write(WORKFLOW, WORKFLOW_WITH_A_DEPRECATED_COMMAND);
    tree
}

fn check(tree: &ScratchTree, arguments: &[&str]) -> JsonCheckReport {
    offline_json_check_report(tree.root(), &tree.cache_directory(), arguments)
}

fn findings_and_exit_code(report: JsonCheckReport) -> (Vec<Finding>, Option<i32>) {
    (report.findings, report.exit_code)
}

fn deprecated_command(severity: &str, exit_code: i32) -> (Vec<Finding>, Option<i32>) {
    (
        vec![finding(WORKFLOW, DEPRECATED_COMMAND, severity)],
        Some(exit_code),
    )
}

fn streams_and_exit_code(output: &Output) -> (&str, &str, Option<i32>) {
    (
        text(&output.stdout),
        text(&output.stderr),
        output.status.code(),
    )
}

fn empty_standard_output_some_standard_error_and_exit_code(
    output: &Output,
) -> (&str, bool, Option<i32>) {
    (
        text(&output.stdout),
        output.stderr.is_empty(),
        output.status.code(),
    )
}

const OPERATIONAL_FAILURE: (&str, bool, Option<i32>) = ("", false, Some(2));

#[test]
fn the_configuration_file_of_the_project_root_lowers_a_severity_and_the_exit_code() {
    let tree = repository_with_a_deprecated_command("commands-configuration-of-the-project-root");
    similar_asserts::assert_eq!(
        actual: findings_and_exit_code(check(&tree, &[])),
        expected: deprecated_command("error", 1),
    );
    tree.write(".github/actionlint.toml", DEPRECATED_COMMANDS_AS_WARNING);
    similar_asserts::assert_eq!(
        actual: findings_and_exit_code(check(&tree, &[])),
        expected: deprecated_command("warning", 0),
    );
}

#[cfg(unix)]
#[test]
fn a_configuration_file_reached_through_a_symbolic_link_applies() {
    let tree = repository_with_a_deprecated_command("commands-configuration-symbolic-link");
    tree.write("dotfiles/actionlint.toml", DEPRECATED_COMMANDS_AS_WARNING);
    std::os::unix::fs::symlink(
        tree.path("dotfiles/actionlint.toml"),
        tree.path(".github/actionlint.toml"),
    )
    .unwrap();
    similar_asserts::assert_eq!(
        actual: findings_and_exit_code(check(&tree, &[])),
        expected: deprecated_command("warning", 0),
    );
}

#[test]
fn no_config_applies_no_configuration_file() {
    let tree = repository_with_a_deprecated_command("commands-no-config");
    tree.write(".github/actionlint.toml", DEPRECATED_COMMANDS_AS_WARNING);
    similar_asserts::assert_eq!(
        actual: findings_and_exit_code(check(&tree, &["--no-config"])),
        expected: deprecated_command("error", 1),
    );
}

#[test]
fn the_config_flag_names_the_configuration_file_to_apply() {
    let tree = repository_with_a_deprecated_command("commands-config-flag");
    tree.write("settings/lenient.toml", DEPRECATED_COMMANDS_AS_WARNING);
    similar_asserts::assert_eq!(
        actual: findings_and_exit_code(check(&tree, &["--config", "settings/lenient.toml"])),
        expected: deprecated_command("warning", 0),
    );
}

fn check_with_configuration_variable(
    tree: &ScratchTree,
    configuration: &str,
    arguments: &[&str],
) -> JsonCheckReport {
    let output = actionlint_in(tree.root())
        .args(["check", "--json", "--offline", "--cache-directory"])
        .arg(tree.cache_directory())
        .args(arguments)
        .env("ACTIONLINT_CONFIG", configuration)
        .output()
        .unwrap();
    json_check_report_of(&output)
}

#[test]
fn the_configuration_variable_names_the_configuration_file_like_the_config_flag() {
    let tree = repository_with_a_deprecated_command("commands-configuration-variable");
    tree.write("settings/lenient.toml", DEPRECATED_COMMANDS_AS_WARNING);
    similar_asserts::assert_eq!(
        actual: check_with_configuration_variable(&tree, "settings/lenient.toml", &[]),
        expected: check(&tree, &["--config", "settings/lenient.toml"]),
    );
    similar_asserts::assert_eq!(
        actual: findings_and_exit_code(check_with_configuration_variable(
            &tree,
            "settings/lenient.toml",
            &[],
        )),
        expected: deprecated_command("warning", 0),
    );
}

#[test]
fn a_configuration_flag_wins_over_the_configuration_variable() {
    let tree = repository_with_a_deprecated_command("commands-flag-wins-over-variable");
    tree.write("settings/lenient.toml", DEPRECATED_COMMANDS_AS_WARNING);
    similar_asserts::assert_eq!(
        actual: findings_and_exit_code(check_with_configuration_variable(
            &tree,
            "settings/lenient.toml",
            &["--no-config"],
        )),
        expected: deprecated_command("error", 1),
    );
}

#[test]
fn conflicting_flags_and_a_missing_configuration_file_are_operational_failures() {
    let tree = repository_with_a_deprecated_command("commands-conflicting-flags");
    for arguments in [
        &["check", "--config", "x.toml", "--no-config"][..],
        &["check", "--offline", "--online"][..],
        &["check", "--offline", "--config", "missing.toml"][..],
    ] {
        similar_asserts::assert_eq!(
            actual: empty_standard_output_some_standard_error_and_exit_code(&run_in(
                tree.root(),
                arguments,
            )),
            expected: OPERATIONAL_FAILURE,
            "{arguments:?}"
        );
    }
}

fn offline_check_with_outputs(tree: &ScratchTree, arguments: &[&str]) -> Output {
    actionlint_in(tree.root())
        .args(["check", "--offline", "--cache-directory"])
        .arg(tree.cache_directory())
        .args(arguments)
        .output()
        .unwrap()
}

#[test]
fn each_output_flag_writes_its_report_to_its_file_and_standard_output_stays_empty() {
    let tree = repository_with_a_deprecated_command("commands-report-files");
    let output = offline_check_with_outputs(
        &tree,
        &["-o", "sarif=report.sarif", "--output", "json=report.json"],
    );
    similar_asserts::assert_eq!(
        actual: (text(&output.stdout), output.status.code()),
        expected: ("", Some(1)),
    );
    let sarif: Value = serde_json::from_str(&tree.read("report.sarif")).unwrap();
    similar_asserts::assert_eq!(
        actual: sarif["runs"][0]["tool"]["driver"]["version"].as_str(),
        expected: Some(env!("CARGO_PKG_VERSION")),
    );
    let json: Value = serde_json::from_str(&tree.read("report.json")).unwrap();
    similar_asserts::assert_eq!(
        actual: findings_of_json_report(&json),
        expected: vec![finding(WORKFLOW, DEPRECATED_COMMAND, "error")],
    );
}

#[derive(Debug, PartialEq)]
struct SummaryCounts {
    errors: usize,
    warnings: usize,
    information: usize,
}

fn summary_counts_on_standard_error(output: &Output) -> SummaryCounts {
    let summary = text(&output.stderr)
        .lines()
        .find(|line| line.starts_with("Checked "))
        .unwrap();
    let words: Vec<&str> = summary
        .split([' ', ',', ':'])
        .filter(|word| !word.is_empty())
        .collect();
    let count_before = |names: &[&str]| {
        words
            .windows(2)
            .find(|pair| names.contains(&pair[1]))
            .map_or(0, |pair| pair[0].parse().unwrap())
    };
    SummaryCounts {
        errors: count_before(&["error", "errors"]),
        warnings: count_before(&["warning", "warnings"]),
        information: count_before(&["information"]),
    }
}

#[test]
fn the_summary_of_check_counts_the_findings_of_the_selected_report() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-summary-counts");
    tree.write(
        WORKFLOW,
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo "::set-output name=a::b"
                  - run: echo "::set-output name=a::b"
                  - run: &unused echo build
        "#},
    );
    let counts_for = |format: &str| {
        summary_counts_on_standard_error(&offline_check_with_outputs(&tree, &["-o", format]))
    };
    similar_asserts::assert_eq!(
        actual: ["text", "gcc", "json"].map(counts_for),
        expected: [
            SummaryCounts { errors: 1, warnings: 0, information: 0 },
            SummaryCounts { errors: 2, warnings: 0, information: 0 },
            SummaryCounts { errors: 2, warnings: 0, information: 1 },
        ],
    );
}

#[test]
fn an_existing_report_file_is_replaced_only_with_force() {
    let tree = repository_with_a_deprecated_command("commands-existing-report-file");
    tree.write("report.json", "earlier report\n");
    let refused = offline_check_with_outputs(&tree, &["-o", "json=report.json"]);
    similar_asserts::assert_eq!(
        actual: streams_and_exit_code(&refused),
        expected: (
            "",
            indoc! {r#"
                report report.json already exists
                Hint: choose another file or pass --force
            "#},
            Some(2),
        ),
    );
    similar_asserts::assert_eq!(actual: tree.read("report.json"), expected: "earlier report\n");
    let forced = offline_check_with_outputs(&tree, &["--force", "-o", "json=report.json"]);
    similar_asserts::assert_eq!(
        actual: (text(&forced.stdout), forced.status.code()),
        expected: ("", Some(1)),
    );
    let json: Value = serde_json::from_str(&tree.read("report.json")).unwrap();
    similar_asserts::assert_eq!(
        actual: findings_of_json_report(&json),
        expected: vec![finding(WORKFLOW, DEPRECATED_COMMAND, "error")],
    );
}

#[test]
fn a_report_whose_file_is_a_dash_goes_to_standard_output() {
    let tree = repository_with_a_deprecated_command("commands-report-to-standard-output");
    let output = offline_check_with_outputs(&tree, &["-o", "json=-"]);
    similar_asserts::assert_eq!(
        actual: findings_and_exit_code(json_check_report_of(&output)),
        expected: deprecated_command("error", 1),
    );
    similar_asserts::assert_eq!(actual: tree.path("-").exists(), expected: false);
}

#[test]
fn two_reports_on_one_file_are_an_operational_failure() {
    let tree = repository_with_a_deprecated_command("commands-two-reports-on-one-file");
    let output = offline_check_with_outputs(&tree, &["-o", "json=report", "-o", "sarif=report"]);
    similar_asserts::assert_eq!(
        actual: streams_and_exit_code(&output),
        expected: (
            "",
            indoc! {r#"
                two reports target report
                Hint: choose a file for each
            "#},
            Some(2),
        ),
    );
    similar_asserts::assert_eq!(actual: tree.path("report").exists(), expected: false);
}

#[test]
fn a_report_that_cannot_be_written_is_an_operational_failure() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-unwritable-report");
    tree.write(WORKFLOW, CLEAN_WORKFLOW);
    let output = offline_check_with_outputs(&tree, &["-o", "json=missing/report.json"]);
    similar_asserts::assert_eq!(
        actual: (
            text(&output.stdout),
            text(&output.stderr)
                .split_once(": ")
                .map(|(path, _)| path),
            output.status.code(),
        ),
        expected: ("", Some("missing/report.json"), Some(2)),
    );
}

#[test]
fn a_closed_standard_output_fails_the_check_after_the_report_files_and_the_summary_are_written() {
    let tree = repository_with_a_deprecated_command("commands-closed-standard-output");
    let check_writing_standard_output_to = |standard_output: io::PipeWriter, report_file: &str| {
        actionlint_in(tree.root())
            .args(["check", "--offline", "--cache-directory"])
            .arg(tree.cache_directory())
            .args(["-o", "github,oneline", "-o", &format!("json={report_file}")])
            .stdout(standard_output)
            .output()
            .unwrap()
    };
    let (open_reader, open_writer) = io::pipe().unwrap();
    let with_a_reader = check_writing_standard_output_to(open_writer, "with-a-reader.json");
    drop(open_reader);
    let (closed_reader, closed_writer) = io::pipe().unwrap();
    drop(closed_reader);
    let without_a_reader = check_writing_standard_output_to(closed_writer, "without-a-reader.json");
    let failure = text(&without_a_reader.stderr).strip_prefix(text(&with_a_reader.stderr));
    similar_asserts::assert_eq!(
        actual: (
            failure.map(str::is_empty),
            without_a_reader.status.code(),
            tree.read("without-a-reader.json"),
        ),
        expected: (Some(false), Some(1), tree.read("with-a-reader.json")),
    );
}

#[test]
fn the_json_flag_selects_the_json_report_and_conflicts_with_output_flags() {
    let tree = repository_with_a_deprecated_command("commands-json-flag");
    similar_asserts::assert_eq!(
        actual: findings_and_exit_code(check(&tree, &[])),
        expected: deprecated_command("error", 1),
    );
    let conflict = run_in(tree.root(), &["check", "--json", "-o", "pretty"]);
    similar_asserts::assert_eq!(
        actual: (parsed_json(&conflict), text(&conflict.stderr), conflict.status.code()),
        expected: (
            json!({
                "name": "CLIError",
                "code": "JSON_WITH_OUTPUT",
                "message": "--json selects the json report and cannot be combined with -o",
                "exitCode": 2,
                "suggest": "write -o json instead of combining --json with -o",
            }),
            "",
            Some(2),
        ),
    );
}

const WORKFLOW_WITH_A_SAFE_FIX_AND_A_FIX_THAT_NEEDS_REVIEW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - uses: https://github.com/actions/checkout@v4
          - run: echo ${{ startsWith('refs/tags/', github.ref) }}
"#};

const WORKFLOW_AFTER_THE_SAFE_FIX: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/checkout@v4
          - run: echo ${{ startsWith('refs/tags/', github.ref) }}
"#};

const WORKFLOW_AFTER_BOTH_FIXES: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/checkout@v4
          - run: echo ${{ startsWith(github.ref, 'refs/tags/') }}
"#};

const REPOSITORY_URL_IN_USES: &str = "vendor-lock-in/repository-url-in-uses";

fn fixable_repository(name: &str) -> ScratchTree {
    let tree = ScratchTree::git_repository_in_target_directory(name);
    tree.write(
        WORKFLOW,
        WORKFLOW_WITH_A_SAFE_FIX_AND_A_FIX_THAT_NEEDS_REVIEW,
    );
    tree
}

fn fix(tree: &ScratchTree, arguments: &[&str]) -> Output {
    actionlint_in(tree.root())
        .args(["fix", "--offline", "--cache-directory"])
        .arg(tree.cache_directory())
        .args(arguments)
        .output()
        .unwrap()
}

#[test]
fn fix_diff_prints_the_unified_diff_of_the_safe_fix_and_leaves_the_file() {
    let tree = fixable_repository("commands-fix-diff");
    let output = fix(&tree, &["--diff"]);
    similar_asserts::assert_eq!(
        actual: (text(&output.stdout), output.status.code()),
        expected: (
            unified_diff(
                WORKFLOW,
                WORKFLOW_WITH_A_SAFE_FIX_AND_A_FIX_THAT_NEEDS_REVIEW,
                WORKFLOW_AFTER_THE_SAFE_FIX,
            )
            .as_str(),
            Some(0),
        ),
    );
    similar_asserts::assert_eq!(
        actual: tree.read(WORKFLOW),
        expected: WORKFLOW_WITH_A_SAFE_FIX_AND_A_FIX_THAT_NEEDS_REVIEW,
    );
}

#[test]
fn fix_writes_the_safe_fix_and_leaves_the_fix_that_needs_review() {
    let tree = fixable_repository("commands-fix-safe");
    let output = fix(&tree, &[]);
    similar_asserts::assert_eq!(
        actual: (tree.read(WORKFLOW).as_str(), output.status.code()),
        expected: (WORKFLOW_AFTER_THE_SAFE_FIX, Some(0)),
    );
}

#[test]
fn fix_with_include_suggested_also_writes_the_fix_that_needs_review() {
    let tree = fixable_repository("commands-fix-include-suggested");
    let output = fix(&tree, &["--include-suggested"]);
    similar_asserts::assert_eq!(
        actual: (tree.read(WORKFLOW).as_str(), output.status.code()),
        expected: (WORKFLOW_AFTER_BOTH_FIXES, Some(0)),
    );
}

#[test]
fn fix_without_a_fix_to_apply_says_so_and_writes_nothing() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-fix-nothing");
    tree.write(WORKFLOW, WORKFLOW_AFTER_BOTH_FIXES);
    let output = fix(&tree, &["--include-suggested"]);
    similar_asserts::assert_eq!(
        actual: (text(&output.stderr).lines().next(), output.status.code()),
        expected: (Some("No fixes written."), Some(0)),
    );
    let preview = fix(&tree, &["--include-suggested", "--diff"]);
    similar_asserts::assert_eq!(
        actual: streams_and_exit_code(&preview),
        expected: ("", "No fixes to preview.\n", Some(0)),
    );
    similar_asserts::assert_eq!(actual: tree.read(WORKFLOW), expected: WORKFLOW_AFTER_BOTH_FIXES);
}

#[test]
fn fix_writes_the_file_and_a_following_check_reports_no_finding_of_the_fixed_code() {
    let tree = fixable_repository("commands-fix-then-check");
    let codes_and_exit_code = |report: JsonCheckReport| {
        let codes: Vec<String> = report
            .findings
            .into_iter()
            .map(|(_, rule_and_code, _)| rule_and_code)
            .filter(|rule_and_code| rule_and_code == REPOSITORY_URL_IN_USES)
            .collect();
        (codes, report.exit_code)
    };
    similar_asserts::assert_eq!(
        actual: codes_and_exit_code(check(&tree, &[])),
        expected: (vec![REPOSITORY_URL_IN_USES.to_owned()], Some(1)),
    );
    fix(&tree, &[]);
    similar_asserts::assert_eq!(
        actual: codes_and_exit_code(check(&tree, &[])),
        expected: (Vec::new(), Some(0)),
    );
}

#[test]
fn the_diff_of_fix_applied_with_git_apply_equals_the_file_fix_writes() {
    let patched = fixable_repository("commands-fix-diff-applied");
    let fixed = fixable_repository("commands-fix-diff-reference");
    let diff = fix(&patched, &["--diff"]);
    patched.write("fix.patch", text(&diff.stdout));
    let applied = Command::new("git")
        .args(["apply", "fix.patch"])
        .current_dir(patched.root())
        .output()
        .unwrap();
    similar_asserts::assert_eq!(
        actual: (text(&applied.stderr), applied.status.code()),
        expected: ("", Some(0)),
    );
    fix(&fixed, &[]);
    similar_asserts::assert_eq!(actual: patched.read(WORKFLOW), expected: fixed.read(WORKFLOW));
    similar_asserts::assert_eq!(
        actual: fixed.read(WORKFLOW),
        expected: WORKFLOW_AFTER_THE_SAFE_FIX,
    );
}

#[test]
fn fix_exits_with_status_one_when_an_error_remains() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-fix-error-remains");
    let before = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - uses: https://github.com/actions/checkout@v4
              - run: echo "::set-output name=a::b"
    "#};
    tree.write(WORKFLOW, before);
    let output = fix(&tree, &[]);
    similar_asserts::assert_eq!(
        actual: (tree.read(WORKFLOW), output.status.code()),
        expected: (before.replace("https://github.com/", ""), Some(1)),
    );
}

#[test]
fn fix_shows_the_information_findings_and_notes_of_its_recheck_under_verbose_and_debug() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-fix-report-detail");
    tree.write(
        WORKFLOW,
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: windows-latest
                steps:
                  - uses: https://github.com/actions/checkout@v4
                  - run: Write-Output build
                    shell: pwsh
        "#},
    );
    tree.write(
        ".github/actions/setup/action.yml",
        indoc! {r#"
            name: Setup
            description: Set up the build
            inputs:
              version:
                description: Version to set up
                choices: [one, two]
            runs:
              using: composite
              steps:
                - run: echo setup
                  shell: bash
        "#},
    );
    let information_findings_and_notes_on_the_script = |arguments: &[&str]| {
        let output = fix(&tree, arguments);
        let findings = text(&output.stdout)
            .lines()
            .filter(|line| line.ends_with("[syntax-check/extra-key]"))
            .count();
        let notes = text(&output.stderr)
            .lines()
            .filter(|line| line.starts_with("note: ") && line.contains("pwsh"))
            .count();
        (findings, notes)
    };
    similar_asserts::assert_eq!(
        actual: [&[][..], &["--verbose"], &["--debug"]]
            .map(information_findings_and_notes_on_the_script),
        expected: [(0, 0), (1, 0), (1, 1)],
    );
}

#[cfg(unix)]
#[test]
fn fix_names_the_file_it_wrote_when_the_check_after_it_fails() {
    let tree = fixable_repository("commands-fix-recheck-fails");
    let mut started = actionlint_in(tree.root())
        .args(["fix", "--offline", "--cache-directory"])
        .arg(tree.cache_directory())
        .args(["--runner-provider", "snapshot"])
        .args(["--runner-scope", "octo-org/example"])
        .args(["--runner-snapshot", "/dev/stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    started
        .stdin
        .take()
        .unwrap()
        .write_all(indoc! {br#"
                {
                  "content": { "runners": [] },
                  "scope": "octo-org/example",
                  "freshness": "fresh",
                  "complete": true
                }
            "#})
        .unwrap();
    let output = started.wait_with_output().unwrap();
    similar_asserts::assert_eq!(
        actual: (
            tree.read(WORKFLOW).as_str(),
            text(&output.stderr).lines().next(),
            output.status.code(),
        ),
        expected: (
            WORKFLOW_AFTER_THE_SAFE_FIX,
            Some("Fixed .github/workflows/ci.yml"),
            Some(2),
        ),
    );
}

#[cfg(unix)]
#[test]
fn fix_writes_through_a_symbolic_link_once_and_skips_the_file_it_changed() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-fix-symbolic-link");
    let original = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - uses: https://github.com/actions/checkout@v4
    "#};
    tree.write(WORKFLOW, original);
    let workflows = tree.path(".github/workflows");
    std::os::unix::fs::symlink("ci.yml", workflows.join("alias.yml")).unwrap();
    let output = fix(&tree, &[]);
    similar_asserts::assert_eq!(
        actual: tree.read(WORKFLOW),
        expected: original.replace("https://github.com/", ""),
    );
    similar_asserts::assert_eq!(
        actual: fs::symlink_metadata(workflows.join("alias.yml"))
            .unwrap()
            .file_type()
            .is_symlink(),
        expected: true,
    );
    let first_three_lines: Vec<&str> = text(&output.stderr).lines().take(3).collect();
    similar_asserts::assert_eq!(
        actual: (first_three_lines, output.status.code()),
        expected: (
            vec![
                "Fixed .github/workflows/alias.yml",
                "Skipped .github/workflows/ci.yml: the file changed after the check read it",
                "    help: run actionlint fix again",
            ],
            Some(0),
        ),
    );
    let mut entries: Vec<_> = fs::read_dir(&workflows)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    entries.sort();
    similar_asserts::assert_eq!(actual: entries, expected: ["alias.yml", "ci.yml"]);
}

#[test]
fn config_init_writes_the_starter_configuration_of_each_format() {
    for (name, format) in [
        ("toml", ConfigurationFormat::Toml),
        ("yaml", ConfigurationFormat::Yaml),
        ("json", ConfigurationFormat::Json),
        ("jsonc", ConfigurationFormat::JsonWithComments),
    ] {
        let tree = ScratchTree::git_repository_in_target_directory(&format!(
            "commands-config-init-{name}"
        ));
        let file = default_configuration_file_path(format);
        let output = run_in(tree.root(), &["config", "init", "--format", name]);
        similar_asserts::assert_eq!(
            actual: streams_and_exit_code(&output),
            expected: (format!("wrote {file}\n").as_str(), "", Some(0)),
        );
        similar_asserts::assert_eq!(
            actual: tree.read(file),
            expected: starter_configuration(format),
        );
    }
}

#[test]
fn config_init_without_a_format_writes_toml_and_answers_json_as_an_object() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-config-init-json");
    let output = run_in(tree.root(), &["config", "init", "--json"]);
    similar_asserts::assert_eq!(
        actual: (parsed_json(&output), output.status.code()),
        expected: (
            json!({ "configuration_file": ".github/actionlint.toml" }),
            Some(0),
        ),
    );
    similar_asserts::assert_eq!(
        actual: tree.read(".github/actionlint.toml"),
        expected: starter_configuration(ConfigurationFormat::Toml),
    );
}

#[test]
fn config_init_refuses_to_write_beside_a_configuration_file_and_rejects_an_unknown_format() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-config-init-refusals");
    let unknown_format = run_in(tree.root(), &["config", "init", "--format", "ini"]);
    similar_asserts::assert_eq!(
        actual: streams_and_exit_code(&unknown_format),
        expected: (
            "",
            indoc! {r#"
                --format "ini" is invalid: unknown configuration format "ini"
                Hint: choose toml, yaml, json or jsonc
            "#},
            Some(2),
        ),
    );
    tree.write(".github/actionlint.toml", "plugins = []\n");
    let existing = run_in(tree.root(), &["config", "init", "--format", "yaml"]);
    similar_asserts::assert_eq!(
        actual: streams_and_exit_code(&existing),
        expected: (
            "",
            indoc! {r#"
                .github/actionlint.toml already exists
                Hint: edit it, or remove it first
            "#},
            Some(2),
        ),
    );
    similar_asserts::assert_eq!(
        actual: tree.path(".github/actionlint.yaml").exists(),
        expected: false,
    );
}

#[test]
fn a_check_after_config_init_gives_the_report_of_no_config() {
    let tree = repository_with_a_deprecated_command("commands-config-init-then-check");
    let without_configuration = check(&tree, &["--no-config"]);
    run_in(tree.root(), &["config", "init"]);
    let validated = run_in(tree.root(), &["config", "validate"]);
    similar_asserts::assert_eq!(
        actual: streams_and_exit_code(&validated),
        expected: (".github/actionlint.toml is valid\n", "", Some(0)),
    );
    similar_asserts::assert_eq!(actual: check(&tree, &[]), expected: without_configuration);
}

fn shown_settings(output: &Output) -> (Value, Vec<(String, String, String)>) {
    let listing = parsed_json(output);
    let settings = listing["settings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|setting| {
            let origin = setting["origin"].as_str().unwrap();
            (
                setting["setting"].as_str().unwrap().to_owned(),
                setting["value"].as_str().unwrap().to_owned(),
                origin.split(':').next().unwrap_or(origin).to_owned(),
            )
        })
        .collect();
    (listing["configuration_file"].clone(), settings)
}

fn shown(settings: &[(String, String, String)], names: &[&str]) -> Vec<(String, String, String)> {
    settings
        .iter()
        .filter(|(setting, _, _)| names.contains(&setting.as_str()))
        .cloned()
        .collect()
}

fn setting(name: &str, value: &str, origin: &str) -> (String, String, String) {
    (name.to_owned(), value.to_owned(), origin.to_owned())
}

#[test]
fn config_show_names_the_origin_of_each_value() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-config-show");
    tree.write(".github/actionlint.toml", DEPRECATED_COMMANDS_AS_WARNING);
    let (file, settings) = shown_settings(&run_in(
        tree.root(),
        &["config", "show", "--json", "--offline"],
    ));
    similar_asserts::assert_eq!(
        actual: (
            file,
            shown(
                &settings,
                &[
                    "network.offline",
                    "lint.remote-findings",
                    "lint.rules.deprecated-commands",
                    "lint.rules.join-literal",
                ],
            ),
        ),
        expected: (
            json!(".github/actionlint.toml"),
            vec![
                setting("network.offline", "true", "command line"),
                setting("lint.remote-findings", "failing", "default"),
                setting(
                    "lint.rules.deprecated-commands",
                    "warn",
                    ".github/actionlint.toml",
                ),
                setting("lint.rules.join-literal", "off", "default"),
            ],
        ),
    );
    let as_text = run_in(tree.root(), &["config", "show", "--offline"]);
    let first_two_lines: Vec<&str> = text(&as_text.stdout).lines().take(2).collect();
    similar_asserts::assert_eq!(
        actual: first_two_lines,
        expected: vec![
            "configuration file: .github/actionlint.toml",
            "network.offline = true (command line)",
        ],
    );
    let without_configuration = run_in(tree.root(), &["config", "show", "--no-config"]);
    similar_asserts::assert_eq!(
        actual: text(&without_configuration.stdout).lines().next(),
        expected: Some("configuration file: none"),
    );
}

#[test]
fn config_show_in_a_subdirectory_resolves_configured_paths_against_the_project_root() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-config-show-subdirectory");
    tree.write(
        ".github/actionlint.toml",
        include_str!("fixtures/cache-directory-configuration.toml"),
    );
    tree.write("src/README.md", "");
    let (file, settings) = shown_settings(&run_in(
        &tree.path("src"),
        &["config", "show", "--json", "--offline"],
    ));
    similar_asserts::assert_eq!(
        actual: (file, shown(&settings, &["network.cache-directory"])),
        expected: (
            json!("../.github/actionlint.toml"),
            vec![setting("network.cache-directory", "../cache", "../.github/actionlint.toml")],
        ),
    );
}

#[test]
fn config_show_names_the_level_of_one_code_and_its_origin() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-config-show-code");
    tree.write(
        ".github/actionlint.toml",
        indoc! {r#"
            [lint.rules.correctness]
            "job-id/invalid-job-id" = "error"
        "#},
    );
    let (_, settings) = shown_settings(&run_in(
        tree.root(),
        &["config", "show", "--json", "--offline"],
    ));
    similar_asserts::assert_eq!(
        actual: shown(
            &settings,
            &["lint.rules.job-id", "lint.rules.job-id/invalid-job-id"]
        ),
        expected: vec![
            setting("lint.rules.job-id", "on", "default"),
            setting(
                "lint.rules.job-id/invalid-job-id",
                "error",
                ".github/actionlint.toml"
            ),
        ],
    );
}

#[test]
fn config_show_with_the_config_flag_shows_the_named_file() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-config-show-file");
    tree.write("settings/lenient.toml", DEPRECATED_COMMANDS_AS_WARNING);
    let (file, settings) = shown_settings(&run_in(
        tree.root(),
        &[
            "config",
            "show",
            "--json",
            "--config",
            "settings/lenient.toml",
        ],
    ));
    similar_asserts::assert_eq!(
        actual: (file, shown(&settings, &["lint.rules.deprecated-commands"])),
        expected: (
            json!("settings/lenient.toml"),
            vec![setting(
                "lint.rules.deprecated-commands",
                "warn",
                "settings/lenient.toml",
            )],
        ),
    );
}

const CONFIGURATION_WITH_A_REPEATED_KEY: &str = indoc! {r#"
    files: {}
    files: {}
"#};

fn validate_as_json(tree: &ScratchTree) -> (Vec<Finding>, bool, Option<i32>) {
    let output = run_in(tree.root(), &["config", "validate", "--json"]);
    let report = parsed_json(&output);
    (
        findings_of_json_report(&report),
        report["complete"].as_bool().unwrap(),
        output.status.code(),
    )
}

#[test]
fn config_validate_prints_the_text_report_of_the_configuration_problems() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-config-validate-text");
    tree.write(".github/actionlint.yaml", CONFIGURATION_WITH_A_REPEATED_KEY);
    let file_system = InMemoryFileSystem::new()
        .with_file(".github/actionlint.yaml", CONFIGURATION_WITH_A_REPEATED_KEY);
    let settings = effective_settings(
        &file_system,
        Path::new("."),
        &CheckSettings::default(),
        None,
    )
    .unwrap();
    let checked = check_configuration_file(&settings, &builtin_rule_set().unwrap().declarations())
        .unwrap()
        .unwrap();
    let text_report = render_report(
        ReportFormat::Text,
        &[checked.view()],
        ReportOptions {
            colors: TerminalColors::Disabled,
            tool_version: env!("CARGO_PKG_VERSION"),
            hidden_remote_findings: 0,
        },
    )
    .unwrap();
    let output = run_in(tree.root(), &["config", "validate"]);
    similar_asserts::assert_eq!(
        actual: streams_and_exit_code(&output),
        expected: (text_report.as_str(), "", Some(1)),
    );
    similar_asserts::assert_eq!(
        actual: validate_as_json(&tree),
        expected: (
            vec![finding(
                ".github/actionlint.yaml",
                "configuration/invalid-configuration-syntax",
                "error",
            )],
            true,
            Some(1),
        ),
    );
}

#[test]
fn config_validate_exits_with_status_zero_on_a_warning_and_one_on_an_error() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-config-validate-codes");
    tree.write(
        ".github/actionlint.yaml",
        indoc! {r#"
            lint:
              rules:
                correctness:
                  mystery-rule: warn
        "#},
    );
    similar_asserts::assert_eq!(
        actual: validate_as_json(&tree),
        expected: (
            vec![finding(
                ".github/actionlint.yaml",
                "configuration/unknown-configured-rule",
                "warning",
            )],
            true,
            Some(0),
        ),
    );
    tree.write(
        ".github/actionlint.yaml",
        indoc! {r#"
            lint:
              rules:
                preset: most
        "#},
    );
    similar_asserts::assert_eq!(
        actual: validate_as_json(&tree),
        expected: (
            vec![finding(
                ".github/actionlint.yaml",
                "configuration/invalid-configuration-value",
                "error",
            )],
            true,
            Some(1),
        ),
    );
}

#[test]
fn config_validate_names_a_valid_file_and_notes_a_setting_it_does_not_support() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-config-validate-valid");
    tree.write(".github/actionlint.toml", DEPRECATED_COMMANDS_AS_WARNING);
    similar_asserts::assert_eq!(
        actual: streams_and_exit_code(&run_in(tree.root(), &["config", "validate"])),
        expected: (".github/actionlint.toml is valid\n", "", Some(0)),
    );
    similar_asserts::assert_eq!(
        actual: validate_as_json(&tree),
        expected: (Vec::new(), true, Some(0)),
    );
    tree.write(
        ".github/actionlint.toml",
        indoc! {r#"
            [lint.rules.correctness]
            level = "warn"
        "#},
    );
    let output = run_in(tree.root(), &["config", "validate"]);
    let labels: Vec<Option<&str>> = text(&output.stdout)
        .lines()
        .map(|line| line.split_once(": ").map(|(label, _)| label))
        .collect();
    similar_asserts::assert_eq!(
        actual: (labels, output.status.code()),
        expected: (vec![Some("note")], Some(0)),
    );
    similar_asserts::assert_eq!(
        actual: validate_as_json(&tree),
        expected: (Vec::new(), false, Some(0)),
    );
}

#[test]
fn config_validate_without_a_configuration_file_says_so() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-config-validate-none");
    similar_asserts::assert_eq!(
        actual: streams_and_exit_code(&run_in(tree.root(), &["config", "validate"])),
        expected: ("no configuration file\n", "", Some(0)),
    );
    let output = run_in(tree.root(), &["config", "validate", "--json"]);
    similar_asserts::assert_eq!(
        actual: (parsed_json(&output), output.status.code()),
        expected: (json!({ "configuration_file": null }), Some(0)),
    );
}

fn manifest_directory() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn rules_explain_prints_the_explanation_of_the_rule_and_rejects_an_unknown_rule() {
    let listing = builtin_rule_listings().unwrap();
    let output = run_in(
        manifest_directory(),
        &["rules", "explain", "vendor-lock-in"],
    );
    similar_asserts::assert_eq!(
        actual: (Some(text(&output.stdout)), output.status.code()),
        expected: (
            rule_explanation(&listing, "vendor-lock-in").as_deref(),
            Some(0),
        ),
    );
    let as_json = run_in(
        manifest_directory(),
        &["rules", "explain", "--json", "join-literal"],
    );
    similar_asserts::assert_eq!(
        actual: parsed_json(&as_json)["rule"].as_str(),
        expected: Some("join-literal"),
    );
    let unknown = run_in(manifest_directory(), &["rules", "explain", "vendor-lockin"]);
    similar_asserts::assert_eq!(
        actual: streams_and_exit_code(&unknown),
        expected: (
            "",
            indoc! {r#"
                there is no rule "vendor-lockin"
                Hint: run actionlint rules list to see every rule
            "#},
            Some(2),
        ),
    );
}

#[test]
fn rules_list_prints_the_listing_of_the_builtin_rules() {
    let listing = builtin_rule_listings().unwrap();
    let output = run_in(manifest_directory(), &["rules", "list"]);
    similar_asserts::assert_eq!(
        actual: text(&output.stdout),
        expected: render_rules_listing(&listing),
    );
    let as_json = parsed_json(&run_in(manifest_directory(), &["rules", "list", "--json"]));
    let listed: Vec<&str> = as_json["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|rule| rule["rule"].as_str().unwrap())
        .collect();
    let mut builtin: Vec<String> = builtin_rule_set()
        .unwrap()
        .declarations()
        .iter()
        .map(|declaration| declaration.id().to_string())
        .collect();
    builtin.sort();
    similar_asserts::assert_eq!(actual: listed, expected: builtin);
}

#[test]
fn rules_list_adds_the_rules_of_the_configured_plugins_with_their_script_languages() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-rules-list-plugin-rules");
    fs::copy(
        host_protocol_probe_plugin_component().path(),
        tree.path("misbehaving.wasm"),
    )
    .unwrap();
    tree.write(
        ".github/actionlint.yaml",
        include_str!("fixtures/rules-list-plugin-configuration.yaml"),
    );
    let as_json = parsed_json(&run_in(tree.root(), &["rules", "list", "--json"]));
    let script_rules: Vec<(&str, Vec<&str>)> = as_json["rules"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|rule| !rule["script_languages"].as_array().unwrap().is_empty())
        .map(|rule| {
            (
                rule["rule"].as_str().unwrap(),
                rule["script_languages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|language| language.as_str().unwrap())
                    .collect(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: script_rules,
        expected: [
            ("misbehaving:report-python-scripts", vec!["python"]),
            ("misbehaving:report-shell-scripts", vec!["bash", "sh"]),
        ],
    );
    tree.write(
        ".github/actionlint.yaml",
        include_str!("fixtures/missing-plugin-configuration.yaml"),
    );
    similar_asserts::assert_eq!(
        actual: empty_standard_output_some_standard_error_and_exit_code(&run_in(
            tree.root(),
            &["rules", "list"],
        )),
        expected: OPERATIONAL_FAILURE,
    );
}

#[test]
fn rules_list_and_rules_explain_in_a_subdirectory_load_the_plugins_of_the_project_root() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-rules-in-a-subdirectory");
    fs::copy(
        host_protocol_probe_plugin_component().path(),
        tree.path("misbehaving.wasm"),
    )
    .unwrap();
    tree.write(
        ".github/actionlint.yaml",
        include_str!("fixtures/rules-in-a-subdirectory-plugin-configuration.yaml"),
    );
    tree.write("src/README.md", "");
    let subdirectory = tree.path("src");
    let listed = parsed_json(&run_in(&subdirectory, &["rules", "list", "--json"]));
    let explained = parsed_json(&run_in(
        &subdirectory,
        &[
            "rules",
            "explain",
            "--json",
            "misbehaving:report-python-scripts",
        ],
    ));
    let plugin_rule_listed = listed["rules"]
        .as_array()
        .unwrap()
        .iter()
        .any(|rule| rule["rule"] == "misbehaving:report-python-scripts");
    similar_asserts::assert_eq!(
        actual: (plugin_rule_listed, explained["rule"].clone()),
        expected: (true, json!("misbehaving:report-python-scripts")),
    );
}

#[test]
fn rules_list_and_rules_explain_load_the_plugins_of_the_configuration_variable() {
    let tree =
        ScratchTree::git_repository_in_target_directory("commands-rules-configuration-variable");
    fs::copy(
        host_protocol_probe_plugin_component().path(),
        tree.path("misbehaving.wasm"),
    )
    .unwrap();
    tree.write(
        "settings/plugins.yaml",
        include_str!("fixtures/configuration-variable-plugin-configuration.yaml"),
    );
    let with_the_variable = |arguments: &[&str]| {
        parsed_json(
            &actionlint_in(tree.root())
                .args(arguments)
                .env("ACTIONLINT_CONFIG", "settings/plugins.yaml")
                .output()
                .unwrap(),
        )
    };
    let listed = with_the_variable(&["rules", "list", "--json"]);
    let explained = with_the_variable(&[
        "rules",
        "explain",
        "--json",
        "misbehaving:report-python-scripts",
    ]);
    let plugin_rule_listed = listed["rules"]
        .as_array()
        .unwrap()
        .iter()
        .any(|rule| rule["rule"] == "misbehaving:report-python-scripts");
    similar_asserts::assert_eq!(
        actual: (plugin_rule_listed, explained["rule"].clone()),
        expected: (true, json!("misbehaving:report-python-scripts")),
    );
}

#[test]
fn plugin_inspect_lists_the_rules_of_a_component_with_their_script_languages() {
    let component = host_protocol_probe_plugin_component().path();
    let component = component.to_str().unwrap();
    let inspected = parsed_json(&run_in(
        manifest_directory(),
        &["plugin", "inspect", "--json", component],
    ));
    let rules: Vec<(&str, &str, usize)> = inspected["rules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|rule| {
            (
                rule["rule"].as_str().unwrap(),
                rule["subject"].as_str().unwrap(),
                rule["script_languages"].as_array().unwrap().len(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: (inspected["plugin"].as_str(), rules),
        expected: (
            Some("misbehaving"),
            vec![
                ("misbehaving:misbehave", "DocumentFile", 0),
                ("misbehaving:report-marked-job", "Job", 0),
                ("misbehaving:report-options", "DocumentFile", 0),
                ("misbehaving:report-python-scripts", "RunScript", 1),
                ("misbehaving:report-shell-scripts", "RunScript", 2),
                ("misbehaving:report-wrapped-tool-findings", "DocumentFile", 0),
            ],
        ),
    );
    let as_text = run_in(manifest_directory(), &["plugin", "inspect", component]);
    similar_asserts::assert_eq!(
        actual: (text(&as_text.stdout).lines().next(), as_text.status.code()),
        expected: (Some("plugin misbehaving"), Some(0)),
    );
    similar_asserts::assert_eq!(
        actual: empty_standard_output_some_standard_error_and_exit_code(&run_in(
            manifest_directory(),
            &["plugin", "inspect", "missing.wasm"],
        )),
        expected: OPERATIONAL_FAILURE,
    );
}

const CONFIGURATION_WITH_COMMENTS: &str = indoc! {r#"
    # shared settings
    [files]
    excludes = ["generated/**"] # build output
"#};

const WORKFLOW_WITH_AN_UNNAMED_STEP: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo unnamed
"#};

const MISSING_STEP_NAME: &str = "example:step-name-required/missing-step-name";

fn repository_with_the_example_plugin_file(name: &str) -> ScratchTree {
    let tree = ScratchTree::git_repository_in_target_directory(name);
    fs::copy(
        step_name_required_plugin_component().path(),
        tree.path("example.wasm"),
    )
    .unwrap();
    tree
}

#[test]
fn plugin_install_declares_the_plugin_after_the_text_of_the_configuration_file() {
    let tree = repository_with_the_example_plugin_file("commands-plugin-install");
    tree.write(".github/actionlint.toml", CONFIGURATION_WITH_COMMENTS);
    let installed = run_in(tree.root(), &["plugin", "install", "example.wasm"]);
    similar_asserts::assert_eq!(
        actual: streams_and_exit_code(&installed),
        expected: (
            "declared plugin example in .github/actionlint.toml\n",
            "",
            Some(0),
        ),
    );
    let written = tree.read(".github/actionlint.toml");
    similar_asserts::assert_eq!(
        actual: written.get(..CONFIGURATION_WITH_COMMENTS.len()),
        expected: Some(CONFIGURATION_WITH_COMMENTS),
    );
    let listed = run_in(tree.root(), &["plugin", "list"]);
    similar_asserts::assert_eq!(actual: text(&listed.stdout), expected: "example example.wasm\n");
    let listed_as_json = run_in(tree.root(), &["plugin", "list", "--json"]);
    similar_asserts::assert_eq!(
        actual: parsed_json(&listed_as_json),
        expected: json!([{ "name": "example", "component": "example.wasm" }]),
    );
    let again = run_in(tree.root(), &["plugin", "install", "example.wasm"]);
    similar_asserts::assert_eq!(
        actual: empty_standard_output_some_standard_error_and_exit_code(&again),
        expected: OPERATIONAL_FAILURE,
    );
    similar_asserts::assert_eq!(actual: tree.read(".github/actionlint.toml"), expected: written);
}

#[test]
fn plugin_install_without_a_configuration_file_writes_one_and_answers_json_as_an_object() {
    let tree = repository_with_the_example_plugin_file("commands-plugin-install-new-file");
    similar_asserts::assert_eq!(
        actual: text(&run_in(tree.root(), &["plugin", "list"]).stdout),
        expected: "no plugins\n",
    );
    similar_asserts::assert_eq!(
        actual: parsed_json(&run_in(tree.root(), &["plugin", "list", "--json"])),
        expected: json!([]),
    );
    let installed = run_in(
        tree.root(),
        &["plugin", "install", "--json", "example.wasm"],
    );
    similar_asserts::assert_eq!(
        actual: (parsed_json(&installed), installed.status.code()),
        expected: (
            json!({ "plugin": "example", "configuration_file": ".github/actionlint.toml" }),
            Some(0),
        ),
    );
    similar_asserts::assert_eq!(
        actual: parsed_json(&run_in(tree.root(), &["plugin", "list", "--json"])),
        expected: json!([{ "name": "example", "component": "example.wasm" }]),
    );
    let removed = run_in(tree.root(), &["plugin", "remove", "--json", "example"]);
    similar_asserts::assert_eq!(
        actual: (parsed_json(&removed), removed.status.code()),
        expected: (
            json!({ "plugin": "example", "configuration_file": ".github/actionlint.toml" }),
            Some(0),
        ),
    );
}

#[test]
fn plugin_install_in_a_subdirectory_writes_the_component_path_from_the_project_root() {
    let tree = repository_with_the_example_plugin_file("commands-plugin-install-subdirectory");
    tree.write("src/README.md", "");
    let installed = run_in(&tree.path("src"), &["plugin", "install", "../example.wasm"]);
    similar_asserts::assert_eq!(
        actual: streams_and_exit_code(&installed),
        expected: (
            "declared plugin example in .github/actionlint.toml\n",
            "",
            Some(0),
        ),
    );
    similar_asserts::assert_eq!(
        actual: (
            text(&run_in(tree.root(), &["plugin", "list"]).stdout),
            tree.path("src/.github").exists(),
        ),
        expected: ("example example.wasm\n", false),
    );
}

#[test]
fn plugin_install_with_the_config_flag_edits_the_named_file() {
    let tree = repository_with_the_example_plugin_file("commands-plugin-install-config-flag");
    tree.write("settings/shared.toml", CONFIGURATION_WITH_COMMENTS);
    let installed = run_in(
        tree.root(),
        &[
            "plugin",
            "install",
            "example.wasm",
            "--config",
            "settings/shared.toml",
        ],
    );
    similar_asserts::assert_eq!(
        actual: streams_and_exit_code(&installed),
        expected: (
            "declared plugin example in settings/shared.toml\n",
            "",
            Some(0),
        ),
    );
    similar_asserts::assert_eq!(
        actual: (
            text(
                &run_in(
                    tree.root(),
                    &["plugin", "list", "--config", "settings/shared.toml"],
                )
                .stdout,
            ),
            tree.path(".github/actionlint.toml").exists(),
        ),
        expected: ("example example.wasm\n", false),
    );
}

#[test]
fn plugin_remove_restores_the_text_of_the_configuration_file() {
    let tree = repository_with_the_example_plugin_file("commands-plugin-remove");
    tree.write(".github/actionlint.toml", CONFIGURATION_WITH_COMMENTS);
    run_in(tree.root(), &["plugin", "install", "example.wasm"]);
    let removed = run_in(tree.root(), &["plugin", "remove", "example"]);
    similar_asserts::assert_eq!(
        actual: streams_and_exit_code(&removed),
        expected: (
            "removed plugin example from .github/actionlint.toml\n",
            "",
            Some(0),
        ),
    );
    similar_asserts::assert_eq!(
        actual: tree.read(".github/actionlint.toml"),
        expected: CONFIGURATION_WITH_COMMENTS,
    );
}

#[test]
fn plugin_edits_that_cannot_be_made_are_operational_failures() {
    let tree = repository_with_the_example_plugin_file("commands-plugin-edit-failures");
    let without_configuration = run_in(tree.root(), &["plugin", "remove", "example"]);
    similar_asserts::assert_eq!(
        actual: streams_and_exit_code(&without_configuration),
        expected: (
            "",
            "there is no configuration file, so it declares no plugin named \"example\"\n",
            Some(2),
        ),
    );
    tree.write(".github/actionlint.toml", CONFIGURATION_WITH_COMMENTS);
    tree.write("invalid.wasm", "no component\n");
    for arguments in [
        &["plugin", "remove", "example"][..],
        &["plugin", "install", "missing.wasm"][..],
        &["plugin", "install", "invalid.wasm"][..],
    ] {
        similar_asserts::assert_eq!(
            actual: empty_standard_output_some_standard_error_and_exit_code(&run_in(
                tree.root(),
                arguments,
            )),
            expected: OPERATIONAL_FAILURE,
            "{arguments:?}"
        );
    }
    similar_asserts::assert_eq!(
        actual: tree.read(".github/actionlint.toml"),
        expected: CONFIGURATION_WITH_COMMENTS,
    );
    tree.write(".github/actionlint.toml", "plugins = [\n");
    similar_asserts::assert_eq!(
        actual: empty_standard_output_some_standard_error_and_exit_code(&run_in(
            tree.root(),
            &["plugin", "remove", "example"],
        )),
        expected: OPERATIONAL_FAILURE,
    );
}

#[test]
fn a_plugin_declared_in_the_configuration_file_reports_through_the_json_report_until_it_is_removed()
{
    let tree = repository_with_the_example_plugin_file("commands-plugin-declared");
    tree.write(WORKFLOW, WORKFLOW_WITH_AN_UNNAMED_STEP);
    similar_asserts::assert_eq!(
        actual: findings_and_exit_code(check(&tree, &[])),
        expected: (Vec::new(), Some(0)),
    );
    run_in(tree.root(), &["plugin", "install", "example.wasm"]);
    similar_asserts::assert_eq!(
        actual: findings_and_exit_code(check(&tree, &[])),
        expected: (vec![finding(WORKFLOW, MISSING_STEP_NAME, "warning")], Some(0)),
    );
    run_in(tree.root(), &["plugin", "remove", "example"]);
    similar_asserts::assert_eq!(
        actual: findings_and_exit_code(check(&tree, &[])),
        expected: (Vec::new(), Some(0)),
    );
}

#[test]
fn an_inline_directive_removes_its_finding_from_the_report_and_an_unused_one_is_reported() {
    let tree = ScratchTree::git_repository_in_target_directory("commands-inline-directive");
    tree.write(
        WORKFLOW,
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo "::set-output name=a::b" # actionlint:ignore deprecated-commands
                  - run: echo build # actionlint:ignore deprecated-commands
        "#},
    );
    similar_asserts::assert_eq!(
        actual: findings_and_exit_code(check(&tree, &[])),
        expected: (
            vec![finding(
                WORKFLOW,
                "unused-suppression/unused-suppression-selector",
                "information",
            )],
            Some(0),
        ),
    );
}
