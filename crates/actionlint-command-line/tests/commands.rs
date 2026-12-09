use indoc::{formatdoc, indoc};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

mod binary_under_test;

use binary_under_test::actionlint_command;

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn invoke_in(directory: &Path, args: &[&str]) -> Output {
    actionlint_command()
        .current_dir(directory)
        .args(args)
        .env_remove("NO_COLOR")
        .stdin(Stdio::null())
        .output()
        .expect("start native CLI")
}

fn offline_check_with_configuration_variable(
    directory: &Path,
    configuration: &Path,
    extra: &[&str],
) -> Output {
    actionlint_command()
        .current_dir(directory)
        .args(["check"])
        .args(OFFLINE)
        .args(extra)
        .env_remove("NO_COLOR")
        .env("ACTIONLINT_CONFIG", configuration)
        .stdin(Stdio::null())
        .output()
        .expect("start native CLI")
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

fn scratch_directory(name: &str) -> PathBuf {
    let directory =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    match fs::remove_dir_all(&directory) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => panic!("{error}"),
        _ => {}
    }
    fs::create_dir_all(&directory).unwrap();
    git_init(&directory);
    directory
}

fn git_init(directory: &Path) {
    let initialized = Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(directory)
        .status()
        .unwrap();
    assert!(initialized.success());
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

struct ConfiguredRepositoryCopy {
    parent: PathBuf,
}

impl ConfiguredRepositoryCopy {
    fn new(name: &str) -> Self {
        let parent =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
        match fs::remove_dir_all(&parent) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => panic!("{error}"),
            _ => {}
        }
        let repository = parent.join("configured-repository");
        copy_tree(&fixtures().join("configured-repository"), &repository);
        git_init(&repository);
        Self { parent }
    }

    fn repository(&self) -> PathBuf {
        self.parent.join("configured-repository")
    }
}

impl Drop for ConfiguredRepositoryCopy {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.parent).unwrap();
    }
}

const OFFLINE: [&str; 3] = ["--offline", "--cache-directory", "unused-cache"];

fn offline_check_in(directory: &Path, extra: &[&str]) -> Output {
    let mut arguments = vec!["check"];
    arguments.extend(OFFLINE);
    arguments.extend_from_slice(extra);
    invoke_in(directory, &arguments)
}

const WORKFLOW_FINDINGS_ONELINE: &str = concat!(
    "configured-repository/.github/workflows/ci.yml:7:22: warning: workflow command \"set-output\" is disabled on GitHub Actions [deprecated-commands/deprecated-workflow-command]\n",
    "configured-repository/.github/workflows/ci.yml:8:15: error: uses names the repository by its github.com URL, and GitHub Actions reads only owner/repo[/path]@ref [vendor-lock-in/repository-url-in-uses]\n",
    "configured-repository/.github/workflows/ci.yml:9:23: warning: startsWith() tests whether the string literal \"refs/tags/\" starts with the second argument [swapped-startswith-endswith-arguments/literal-searched-for-computed-affix]\n",
);

const CONFIGURATION_WARNING_ONELINE: &str = "configured-repository/.github/actionlint.toml:11:1: warning: setting \"lint.rules.correctness.mystery-rule\" names the unknown rule \"mystery-rule\" [configuration/unknown-configured-rule]\n";

#[test]
fn check_reads_the_configuration_file_of_the_project_root() {
    let configured =
        ConfiguredRepositoryCopy::new("cli-check-reads-the-configuration-file-of-the-project-root");
    let output = offline_check_in(
        &configured.parent,
        &["-o", "oneline", "configured-repository"],
    );
    assert_eq!(
        text(&output.stdout),
        format!("{WORKFLOW_FINDINGS_ONELINE}{CONFIGURATION_WARNING_ONELINE}")
    );
    assert_eq!(
        text(&output.stderr),
        "Checked 1 file: 1 error, 3 warnings, 0 information\n"
    );
    assert_eq!(output.status.code(), Some(1));
}

#[cfg(unix)]
#[test]
fn a_configuration_file_reached_through_a_symbolic_link_applies() {
    let configured = ConfiguredRepositoryCopy::new(
        "cli-a-configuration-file-reached-through-a-symbolic-link-applies",
    );
    let configuration = configured.repository().join(".github/actionlint.toml");
    let dotfiles = configured.parent.join("dotfiles");
    fs::create_dir_all(&dotfiles).unwrap();
    fs::rename(&configuration, dotfiles.join("actionlint.toml")).unwrap();
    std::os::unix::fs::symlink(dotfiles.join("actionlint.toml"), &configuration).unwrap();
    let output = offline_check_in(
        &configured.parent,
        &["-o", "oneline", "configured-repository"],
    );
    assert_eq!(
        text(&output.stdout),
        format!("{WORKFLOW_FINDINGS_ONELINE}{CONFIGURATION_WARNING_ONELINE}")
    );
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn no_config_and_config_flags_choose_the_configuration_file() {
    let configured = ConfiguredRepositoryCopy::new(
        "cli-no-config-and-config-flags-choose-the-configuration-file",
    );
    let output = offline_check_in(
        &configured.parent,
        &["--no-config", "-o", "oneline", "configured-repository"],
    );
    assert_eq!(
        text(&output.stdout),
        WORKFLOW_FINDINGS_ONELINE.replacen(
            ": warning: workflow command",
            ": error: workflow command",
            1
        )
    );
    let scratch = scratch_directory("cli-explicit-configuration");
    let configuration = scratch.join("strict.yaml");
    fs::write(
        &configuration,
        indoc! {r#"
            lint:
              rules:
                preset: none
                security:
                  vendor-lock-in: warn
        "#},
    )
    .unwrap();
    let output = offline_check_in(
        &configured.parent,
        &[
            "--config",
            configuration.to_str().unwrap(),
            "-o",
            "oneline",
            "configured-repository",
        ],
    );
    assert_eq!(
        text(&output.stdout),
        "configured-repository/.github/workflows/ci.yml:8:15: warning: uses names the repository by its github.com URL, and GitHub Actions reads only owner/repo[/path]@ref [vendor-lock-in/repository-url-in-uses]\n"
    );
    assert_eq!(output.status.code(), Some(0));
    let from_variable = offline_check_with_configuration_variable(
        &configured.parent,
        &configuration,
        &["-o", "oneline", "configured-repository"],
    );
    assert_eq!(text(&from_variable.stdout), text(&output.stdout));
    let flag_wins = offline_check_with_configuration_variable(
        &configured.parent,
        &configuration,
        &["--no-config", "-o", "oneline", "configured-repository"],
    );
    assert_eq!(
        text(&flag_wins.stdout),
        WORKFLOW_FINDINGS_ONELINE.replacen(
            ": warning: workflow command",
            ": error: workflow command",
            1
        )
    );
    let output = offline_check_in(
        &configured.parent,
        &["--config", "x.toml", "--no-config", "configured-repository"],
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(
        text(&output.stderr).contains("--no-config"),
        "{}",
        text(&output.stderr)
    );
    let output = offline_check_in(&configured.parent, &["--online", "configured-repository"]);
    assert_eq!(output.status.code(), Some(2));
    fs::remove_dir_all(scratch).unwrap();
}

#[test]
fn repeated_output_flags_write_each_report_to_its_destination() {
    let configured = ConfiguredRepositoryCopy::new(
        "cli-repeated-output-flags-write-each-report-to-its-destination",
    );
    let scratch = scratch_directory("cli-report-targets");
    let sarif = scratch.join("report.sarif");
    let json = scratch.join("report.json");
    let sarif_target = format!("sarif={}", sarif.display());
    let json_target = format!("json={}", json.display());
    let output = offline_check_in(
        &configured.parent,
        &[
            "-o",
            "oneline",
            "-o",
            &sarif_target,
            "--output",
            &json_target,
            "configured-repository",
        ],
    );
    assert_eq!(
        text(&output.stdout),
        format!("{WORKFLOW_FINDINGS_ONELINE}{CONFIGURATION_WARNING_ONELINE}")
    );
    let sarif_report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&sarif).unwrap()).unwrap();
    assert_eq!(sarif_report["version"], "2.1.0");
    assert_eq!(
        sarif_report["runs"][0]["tool"]["driver"]["version"],
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(
        sarif_report["runs"][0]["results"][1]["fixes"][0]["artifactChanges"][0]["replacements"][0]
            ["insertedContent"]["text"],
        "actions/checkout@v4"
    );
    let json_report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&json).unwrap()).unwrap();
    assert_eq!(
        json_report["diagnostics"][1]["fixes"][0]["applicability"],
        "safe"
    );
    assert_eq!(
        json_report["diagnostics"][2]["fixes"][0]["applicability"],
        "needs-review"
    );
    let output = offline_check_in(
        &configured.parent,
        &["-o", &sarif_target, "configured-repository"],
    );
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        text(&output.stderr),
        formatdoc!(
            "
                report {} already exists
                Hint: choose another file or pass --force
            ",
            sarif.display()
        )
    );
    let output = offline_check_in(
        &configured.parent,
        &["--force", "-o", &sarif_target, "configured-repository"],
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(text(&output.stdout), "");
    let output = offline_check_in(
        &configured.parent,
        &["-o", "pretty,json", "configured-repository"],
    );
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        text(&output.stderr),
        concat!(
            "a json, jsonl or sarif report needs standard output to itself\n",
            "Hint: write the other reports to files with -o FORMAT=FILE\n",
        )
    );
    fs::remove_dir_all(scratch).unwrap();
}

#[test]
fn the_json_flag_selects_the_json_report_and_conflicts_with_output_flags() {
    let configured = ConfiguredRepositoryCopy::new(
        "cli-the-json-flag-selects-the-json-report-and-conflicts-with-output-flags",
    );
    let output = offline_check_in(&configured.parent, &["--json", "configured-repository"]);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["diagnostics"].as_array().unwrap().len(), 4);
    assert_eq!(output.status.code(), Some(1));
    let output = offline_check_in(
        &configured.parent,
        &["--json", "-o", "pretty", "configured-repository"],
    );
    assert_eq!(output.status.code(), Some(2));
    let error: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        error["message"],
        "--json selects the json report and cannot be combined with -o"
    );
    assert_eq!(
        error["suggest"],
        "write -o json instead of combining --json with -o"
    );
}

const FIXED_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - run: echo "::set-output name=a::b"
          - uses: actions/checkout@v4
          - run: echo ${{ startsWith('refs/tags/', github.ref) }}
"#};

#[test]
fn fix_writes_safe_fixes_and_lists_the_fixes_that_need_review() {
    let scratch = scratch_directory("cli-fix");
    copy_tree(&fixtures().join("configured-repository"), &scratch);
    let workflow = scratch.join(".github/workflows/ci.yml");
    let original = fs::read_to_string(&workflow).unwrap();
    let mut diff_arguments = vec!["fix", "--diff"];
    diff_arguments.extend(OFFLINE);
    let output = invoke_in(&scratch, &diff_arguments);
    assert_eq!(
        text(&output.stdout),
        concat!(
            "--- a/.github/workflows/ci.yml\n",
            "+++ b/.github/workflows/ci.yml\n",
            "@@ -5,5 +5,5 @@\n",
            "     runs-on: ubuntu-latest\n",
            "     steps:\n",
            "       - run: echo \"::set-output name=a::b\"\n",
            "-      - uses: https://github.com/actions/checkout@v4\n",
            "+      - uses: actions/checkout@v4\n",
            "       - run: echo ${{ startsWith('refs/tags/', github.ref) }}\n",
        )
    );
    assert_eq!(
        text(&output.stderr),
        concat!(
            "Skipped 1 fix:\n",
            "  .github/workflows/ci.yml:9:23 swapped-startswith-endswith-arguments/literal-searched-for-computed-affix: Swap the arguments of startsWith()\n",
            "    reason: the fix needs review\n",
            "    help: pass --include-suggested to apply it\n",
        )
    );
    assert_eq!(fs::read_to_string(&workflow).unwrap(), original);
    let mut arguments = vec!["fix"];
    arguments.extend(OFFLINE);
    let output = invoke_in(&scratch, &arguments);
    assert_eq!(fs::read_to_string(&workflow).unwrap(), FIXED_WORKFLOW);
    assert!(
        text(&output.stderr).starts_with(indoc! {r#"
            Fixed .github/workflows/ci.yml
            Skipped 1 fix:
        "#}),
        "{}",
        text(&output.stderr)
    );
    assert!(
        text(&output.stderr).ends_with("Checked 1 file: 0 errors, 3 warnings, 0 information\n"),
        "{}",
        text(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(0));
    let mut suggested = vec!["fix", "--include-suggested"];
    suggested.extend(OFFLINE);
    let output = invoke_in(&scratch, &suggested);
    assert_eq!(
        fs::read_to_string(&workflow).unwrap(),
        FIXED_WORKFLOW.replace(
            "startsWith('refs/tags/', github.ref)",
            "startsWith(github.ref, 'refs/tags/')"
        )
    );
    assert_eq!(output.status.code(), Some(0));
    let output = invoke_in(&scratch, &suggested);
    assert!(
        text(&output.stderr).starts_with("No fixes written.\n"),
        "{}",
        text(&output.stderr)
    );
    let output = invoke_in(&scratch, &diff_arguments);
    assert_eq!(text(&output.stdout), "");
    assert_eq!(text(&output.stderr), "No fixes to preview.\n");
    fs::remove_dir_all(scratch).unwrap();
}

const SUPPRESSED_UNKNOWN_INPUT_OF_AN_UNCACHED_ACTION: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - uses: actions/checkout@v4
            with: # actionlint:ignore shell-name
              fetch-depht: 1 # actionlint:ignore unknown-input
"#};

#[test]
fn fix_offline_keeps_a_suppression_whose_rule_lacked_the_contract_of_an_uncached_action() {
    let scratch = scratch_directory("cli-fix-offline-suppression");
    fs::create_dir_all(scratch.join(".github/workflows")).unwrap();
    let workflow = scratch.join(".github/workflows/ci.yml");
    fs::write(&workflow, SUPPRESSED_UNKNOWN_INPUT_OF_AN_UNCACHED_ACTION).unwrap();
    let mut arguments = vec!["fix"];
    arguments.extend(OFFLINE);
    let output = invoke_in(&scratch, &arguments);
    assert_eq!(
        fs::read_to_string(&workflow).unwrap(),
        SUPPRESSED_UNKNOWN_INPUT_OF_AN_UNCACHED_ACTION
            .replace("with: # actionlint:ignore shell-name", "with:")
    );
    assert_eq!(
        text(&output.stdout),
        "note: the analysis is incomplete: \"actions/checkout@v4\" is not in the cache and the check runs offline, so its contract is unknown\n"
    );
    assert_eq!(
        text(&output.stderr),
        indoc! {r#"
            Fixed .github/workflows/ci.yml
            Checked 1 file: 0 errors, 0 warnings, 0 information
        "#}
    );
    assert_eq!(output.status.code(), Some(0));
    fs::remove_dir_all(scratch).unwrap();
}

const SUPPRESSED_OUTPUT_OF_AN_UNCACHED_ACTION: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        steps:
          - id: checkout
            uses: actions/checkout@v4
          - name: ${{ steps.checkout.outputs.missing }} # actionlint:ignore expression-reference
            run: echo
          - name: ${{ github.sha }} # actionlint:ignore expression-reference
            run: echo
"#};

#[test]
fn fix_offline_keeps_a_suppression_whose_expression_reads_outputs_of_an_uncached_action() {
    let scratch = scratch_directory("cli-fix-offline-output-suppression");
    fs::create_dir_all(scratch.join(".github/workflows")).unwrap();
    let workflow = scratch.join(".github/workflows/ci.yml");
    fs::write(&workflow, SUPPRESSED_OUTPUT_OF_AN_UNCACHED_ACTION).unwrap();
    let mut arguments = vec!["fix"];
    arguments.extend(OFFLINE);
    let output = invoke_in(&scratch, &arguments);
    assert_eq!(
        fs::read_to_string(&workflow).unwrap(),
        SUPPRESSED_OUTPUT_OF_AN_UNCACHED_ACTION.replace(
            "${{ github.sha }} # actionlint:ignore expression-reference",
            "${{ github.sha }}"
        )
    );
    assert_eq!(
        text(&output.stderr),
        indoc! {r#"
            Fixed .github/workflows/ci.yml
            Checked 1 file: 0 errors, 0 warnings, 0 information
        "#}
    );
    assert_eq!(output.status.code(), Some(0));
    fs::remove_dir_all(scratch).unwrap();
}

#[cfg(unix)]
#[test]
fn fix_writes_through_a_symbolic_link_once_and_skips_the_file_it_changed() {
    let scratch = scratch_directory("cli-fix-changed-after-check");
    let workflows = scratch.join(".github/workflows");
    fs::create_dir_all(&workflows).unwrap();
    let workflow = workflows.join("ci.yml");
    let original = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - uses: https://github.com/actions/checkout@v4
    "#};
    fs::write(&workflow, original).unwrap();
    std::os::unix::fs::symlink("ci.yml", workflows.join("alias.yml")).unwrap();
    let mut arguments = vec!["fix"];
    arguments.extend(OFFLINE);
    let output = invoke_in(&scratch, &arguments);
    assert_eq!(
        fs::read_to_string(&workflow).unwrap(),
        original.replace("https://github.com/", "")
    );
    assert!(
        fs::symlink_metadata(workflows.join("alias.yml"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(
        text(&output.stderr).starts_with(concat!(
            "Fixed .github/workflows/alias.yml\n",
            "Skipped .github/workflows/ci.yml: the file changed after the check read it\n",
            "    help: run actionlint fix again\n",
        )),
        "{}",
        text(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(0));
    let mut entries: Vec<_> = fs::read_dir(&workflows)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    entries.sort();
    assert_eq!(entries, ["alias.yml", "ci.yml"]);
    fs::remove_dir_all(scratch).unwrap();
}

#[test]
fn config_init_writes_a_starter_file_once() {
    let scratch = scratch_directory("cli-config-init");
    let output = invoke_in(&scratch, &["config", "init"]);
    assert_eq!(text(&output.stdout), "wrote .github/actionlint.toml\n");
    assert_eq!(
        fs::read_to_string(scratch.join(".github/actionlint.toml")).unwrap(),
        indoc! {r#"
            plugins = []

            [lint.rules]
            preset  = "recommended"
            disable = []

            [files]
            excludes = []
        "#}
    );
    let output = invoke_in(&scratch, &["config", "init", "--format", "yaml"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        text(&output.stderr),
        concat!(
            ".github/actionlint.toml already exists\n",
            "Hint: edit it, or remove it first\n",
        )
    );
    let output = invoke_in(&scratch, &["config", "validate"]);
    assert_eq!(text(&output.stdout), ".github/actionlint.toml is valid\n");
    assert_eq!(output.status.code(), Some(0));
    let yaml = scratch_directory("cli-config-init-yaml");
    let output = invoke_in(&yaml, &["config", "init", "--format", "yaml"]);
    assert_eq!(text(&output.stdout), "wrote .github/actionlint.yaml\n");
    let output = invoke_in(&yaml, &["config", "init", "--format", "ini"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        text(&output.stderr),
        concat!(
            "--format \"ini\" is invalid: unknown configuration format \"ini\"\n",
            "Hint: choose toml, yaml, json or jsonc\n",
        )
    );
    fs::remove_dir_all(scratch).unwrap();
    fs::remove_dir_all(yaml).unwrap();
}

#[test]
fn config_show_names_the_origin_of_each_value() {
    let configured =
        ConfiguredRepositoryCopy::new("cli-config-show-names-the-origin-of-each-value");
    let directory = configured.repository();
    let output = invoke_in(&directory, &["config", "show", "--offline"]);
    let shown = text(&output.stdout);
    assert!(shown.starts_with(indoc! {r#"
            configuration file: .github/actionlint.toml
            network.offline = true (command line)
        "#}));
    for line in [
        "network.refetch-named-references-after = 1d (default)\n",
        "lint.rules.deprecated-commands = warn (.github/actionlint.toml:9:23)\n",
        "lint.rules.join-literal = off (default)\n",
        "ignores = deprecated-commands (.github/actionlint.toml:3:1)\n",
    ] {
        assert!(shown.contains(line), "{shown}");
    }
    let output = invoke_in(&directory, &["config", "show", "--json"]);
    let listing: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(listing["configuration_file"], ".github/actionlint.toml");
    assert_eq!(listing["settings"][0]["setting"], "network.offline");
    assert_eq!(listing["settings"][0]["value"], "false");
    assert_eq!(listing["settings"][0]["origin"], "default");
    let output = invoke_in(&directory, &["config", "show", "--no-config"]);
    assert!(text(&output.stdout).starts_with("configuration file: none\n"));
}

#[test]
fn config_validate_prints_each_problem_and_fails_on_errors() {
    let configured = ConfiguredRepositoryCopy::new(
        "cli-config-validate-prints-each-problem-and-fails-on-errors",
    );
    let output = invoke_in(&configured.repository(), &["config", "validate"]);
    assert_eq!(
        text(&output.stdout),
        ".github/actionlint.toml:11:1: warning: setting \"lint.rules.correctness.mystery-rule\" names the unknown rule \"mystery-rule\" [configuration/unknown-configured-rule]\n"
    );
    assert_eq!(output.status.code(), Some(0));
    let scratch = scratch_directory("cli-config-validate");
    fs::create_dir_all(scratch.join(".github")).unwrap();
    fs::write(
        scratch.join(".github/actionlint.yaml"),
        indoc! {r#"
            lint:
              rules:
                preset: most
            repository:
              runners: [x]
              secrets: [TOKEN]
        "#},
    )
    .unwrap();
    let output = invoke_in(&scratch, &["config", "validate"]);
    assert_eq!(
        text(&output.stdout),
        ".github/actionlint.yaml:3:13: error: setting \"lint.rules.preset\" is \"most\", and it must be one of \"recommended\", \"all\", \"none\" [configuration/invalid-configuration-value]\n"
    );
    assert_eq!(output.status.code(), Some(1));
    fs::write(
        scratch.join(".github/actionlint.yaml"),
        indoc! {r#"
            files: {}
            files: {}
        "#},
    )
    .unwrap();
    let output = invoke_in(&scratch, &["config", "validate"]);
    assert_eq!(
        text(&output.stdout),
        concat!(
            ".github/actionlint.yaml:2:1: error: key \"files\" appears twice in this mapping [configuration/invalid-configuration-syntax]\n",
            "    help: keep one\n",
        )
    );
    let empty = scratch_directory("cli-config-validate-none");
    let output = invoke_in(&empty, &["config", "validate"]);
    assert_eq!(text(&output.stdout), "no configuration file\n");
    fs::remove_dir_all(scratch).unwrap();
    fs::remove_dir_all(empty).unwrap();
}

#[test]
fn rules_list_and_explain_describe_subjects_codes_and_defaults() {
    let output = invoke_in(&fixtures(), &["rules", "explain", "vendor-lock-in"]);
    assert_eq!(
        text(&output.stdout),
        indoc! {r#"
            vendor-lock-in (enabled by default)
              Report uses references that name a repository by URL
              subject: UsesReference, which occurs in each uses: of a step, and of a job that calls a reusable workflow
              code: repository-url-in-uses (error)
                effect on the run: the step or job fails when reached
                evidence, the runner source:
                  https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManager.cs#L1698
        "#}
    );
    let output = invoke_in(&fixtures(), &["rules", "explain", "cron-schedule"]);
    assert_eq!(
        text(&output.stdout),
        indoc! {r#"
            cron-schedule (enabled by default)
              Validate the cron expression and the time zone of each schedule trigger
              subject: ScheduleTrigger, which occurs in each cron entry under on.schedule
              code: invalid-cron-expression (error)
                effect on the run: the run fails at load or startup
                evidence, measured on GitHub:
                  - GitHub rejected the workflow file at load
                    probe file: https://github.com/kjanat/action-ref-lab/blob/37da505e99ff57f612573a2c68340f8b2b46a661/.github/workflows/probe-cron-with-four-fields.yml
                    run: https://github.com/kjanat/action-ref-lab/actions/runs/48170461049
                  - GitHub rejected the workflow file at load
                    probe file: https://github.com/kjanat/action-ref-lab/blob/37da505e99ff57f612573a2c68340f8b2b46a661/.github/workflows/probe-cron-with-six-fields.yml
                    run: https://github.com/kjanat/action-ref-lab/actions/runs/48170426153
                  - GitHub rejected the workflow file at load
                    probe file: https://github.com/kjanat/action-ref-lab/blob/37da505e99ff57f612573a2c68340f8b2b46a661/.github/workflows/probe-cron-minute-out-of-range.yml
                    run: https://github.com/kjanat/action-ref-lab/actions/runs/48170432262
                  - GitHub rejected the workflow file at load
                    probe file: https://github.com/kjanat/action-ref-lab/blob/37da505e99ff57f612573a2c68340f8b2b46a661/.github/workflows/probe-cron-step-size-zero.yml
                    run: https://github.com/kjanat/action-ref-lab/actions/runs/48170413174
                  - GitHub rejected the workflow file at load
                    probe file: https://github.com/kjanat/action-ref-lab/blob/37da505e99ff57f612573a2c68340f8b2b46a661/.github/workflows/probe-cron-range-starts-after-end.yml
                    run: https://github.com/kjanat/action-ref-lab/actions/runs/48170458367
                  - GitHub rejected the workflow file at load
                    probe file: https://github.com/kjanat/action-ref-lab/blob/37da505e99ff57f612573a2c68340f8b2b46a661/.github/workflows/probe-cron-unknown-month-name.yml
                    run: https://github.com/kjanat/action-ref-lab/actions/runs/48170435222
              code: schedule-more-frequent-than-five-minutes (warning)
                effect on the run: the run is unaffected
              code: unknown-time-zone (error)
                effect on the run: the run fails at load or startup
                evidence, measured on GitHub:
                  - GitHub rejected the workflow file at load
                    probe file: https://github.com/kjanat/actionlint-rs/blob/2a070a00d9f72aa65865364c451cd61f2761bbf2/.github/workflows/probe-schedule-with-unknown-timezone.yml
                    run: https://github.com/kjanat/actionlint-rs/actions/runs/48074538802
              a suppression or ignore that names the Go rule id "events" also selects this rule
        "#}
    );
    let code_lines = |rule: &str| -> Vec<String> {
        text(&invoke_in(&fixtures(), &["rules", "explain", rule]).stdout)
            .lines()
            .filter(|line| {
                line.starts_with("  code: ") || line.starts_with("    effect on the run: ")
            })
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(
        code_lines("glob"),
        [
            "  code: invalid-filter-pattern (error)",
            "    effect on the run: the run fails at load or startup",
            "  code: filter-pattern-that-matches-nothing (warning)",
            "    effect on the run: the run is unaffected",
            "  code: no-including-filter-pattern (error)",
            "    effect on the run: the run is unaffected",
        ]
    );
    assert_eq!(
        code_lines("reusable-workflow-path"),
        [
            "  code: reusable-workflow-not-a-yaml-file (error)",
            "    effect on the run: the run fails at load or startup",
            "  code: reusable-workflow-outside-workflows-directory (error)",
            "    effect on the run: the run fails at load or startup",
            "  code: job-uses-names-no-workflow (error)",
            "    effect on the run: the run fails at load or startup",
        ]
    );
    let output = invoke_in(&fixtures(), &["rules", "explain", "step-id"]);
    assert!(
        text(&output.stdout).ends_with(
            "  a suppression or ignore that names the Go rule id \"id\" also selects this rule\n"
        ),
        "{}",
        text(&output.stdout)
    );
    let output = invoke_in(&fixtures(), &["rules", "explain", "id"]);
    assert_eq!(
        text(&output.stdout),
        concat!(
            "id (a rule id of the Go implementation)\n",
            "  a suppression or ignore that names \"id\" also selects what the Go rule reported there: action-input-id, action-output-id, job-id, step-id\n",
        )
    );
    let output = invoke_in(&fixtures(), &["rules", "explain", "events"]);
    assert!(
        text(&output.stdout).contains(
            "  a suppression or ignore that names \"events\" also selects what the Go rule reported there: cron-schedule, workflow-call-interface, workflow-dispatch-input, syntax-check/unknown-event\n"
        ),
        "{}",
        text(&output.stdout)
    );
    let output = invoke_in(&fixtures(), &["rules", "explain", "vendor-lockin"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        text(&output.stderr),
        concat!(
            "there is no rule \"vendor-lockin\"\n",
            "Hint: run actionlint rules list to see every rule\n",
        )
    );
    let output = invoke_in(&fixtures(), &["rules", "list", "--json"]);
    let listing: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let rules = listing["rules"].as_array().unwrap();
    let mut builtin: Vec<String> = actionlint::builtin_rule_set()
        .unwrap()
        .declarations()
        .iter()
        .map(|declaration| declaration.id().to_string())
        .collect();
    builtin.sort();
    let listed: Vec<&str> = rules
        .iter()
        .map(|rule| rule["rule"].as_str().unwrap())
        .collect();
    assert_eq!(listed, builtin);
    assert_eq!(rules[0]["rule"], "action-branding");
    let join = rules
        .iter()
        .find(|rule| rule["rule"] == "join-literal")
        .unwrap();
    assert_eq!(join["enabled_by_default"], false);
    assert_eq!(join["subject"], "Expression");
    assert_eq!(join["codes"][0]["default_severity"], "information");
    assert_eq!(
        join["codes"][0]["effect_on_github_run"],
        "the run is unaffected"
    );
    assert_eq!(join["codes"][0]["evidence"], serde_json::json!([]));
    let job_id = rules.iter().find(|rule| rule["rule"] == "job-id").unwrap();
    assert_eq!(
        job_id["codes"][0]["evidence"],
        serde_json::json!([{
            "measured_on_github": {
                "file": "https://github.com/kjanat/actionlint-rs/blob/6ad04fd3029d3a201316d75bcc1b29c97090be86/.github/workflows/probe-job-id-of-100-characters.yml",
                "run": "https://github.com/kjanat/actionlint-rs/actions/runs/48044193334",
                "outcome": "GitHub rejected the workflow file at load",
                "github_message": null
            }
        }])
    );
    let output = invoke_in(&fixtures(), &["rules", "list"]);
    let listed = text(&output.stdout);
    assert!(listed.starts_with("action-branding (enabled by default)\n"));
    assert!(listed.contains(concat!("\n", "  code: invalid-job-id (error)\n",)));
    assert!(listed.contains(indoc! {r#"


            join-literal (disabled by default)
              Report join() calls whose first argument is a string literal
        "#}));
    let output = invoke_in(&fixtures(), &["rules", "explain", "--json", "join-literal"]);
    let explained: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(explained["rule"], "join-literal");
}

fn example_plugin_component() -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("../wasm32-wasip2/release/actionlint_example_step_name_required_plugin.wasm");
    assert!(
        path.is_file(),
        "{}: `mise run plugins:examples` builds the example plugin components",
        path.display()
    );
    path
}

#[test]
fn plugin_install_and_remove_edit_the_configuration_and_keep_its_comments() {
    let scratch = scratch_directory("cli-plugin-edits");
    fs::create_dir_all(scratch.join(".github")).unwrap();
    let configuration = scratch.join(".github/actionlint.toml");
    let original = indoc! {r#"
        # shared settings
        [files]
        excludes = ["generated/**"] # build output
    "#};
    fs::write(&configuration, original).unwrap();
    fs::copy(example_plugin_component(), scratch.join("example.wasm")).unwrap();
    let output = invoke_in(&scratch, &["plugin", "install", "example.wasm"]);
    assert_eq!(
        text(&output.stdout),
        "declared plugin example in .github/actionlint.toml\n"
    );
    assert_eq!(
        fs::read_to_string(&configuration).unwrap(),
        formatdoc!(
            r#"
            {original}
            [[plugins]]
            name      = "example"
            component = "example.wasm"
        "#
        )
    );
    let output = invoke_in(&scratch, &["plugin", "list"]);
    assert_eq!(text(&output.stdout), "example example.wasm\n");
    let output = invoke_in(&scratch, &["plugin", "install", "example.wasm"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        text(&output.stderr),
        "the configuration already declares plugin \"example\"\n"
    );
    fs::create_dir_all(scratch.join(".github/workflows")).unwrap();
    fs::write(
        scratch.join(".github/workflows/ci.yml"),
        indoc! {r#"
            on: push
            permissions: {}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo unnamed
        "#},
    )
    .unwrap();
    let mut arguments = vec!["check", "-o", "oneline"];
    arguments.extend(OFFLINE);
    let output = invoke_in(&scratch, &arguments);
    assert_eq!(
        text(&output.stdout),
        ".github/workflows/ci.yml:7:9: warning: step has no name [example:step-name-required/missing-step-name]\n"
    );
    let output = invoke_in(&scratch, &["plugin", "remove", "example"]);
    assert_eq!(
        text(&output.stdout),
        "removed plugin example from .github/actionlint.toml\n"
    );
    assert_eq!(fs::read_to_string(&configuration).unwrap(), original);
    let output = invoke_in(&scratch, &["plugin", "remove", "example"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        text(&output.stderr),
        "the configuration declares no plugin named \"example\"\n"
    );
    let output = invoke_in(&scratch, &["plugin", "list", "--json"]);
    assert_eq!(text(&output.stdout), "[]\n");
    fs::write(&configuration, "plugins = [\n").unwrap();
    let output = invoke_in(&scratch, &["plugin", "remove", "example"]);
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        text(&output.stderr),
        concat!(
            "the configuration file has syntax errors\n",
            "Hint: fix them before editing it\n",
        )
    );
    fs::remove_file(&configuration).unwrap();
    let output = invoke_in(&scratch, &["plugin", "remove", "example"]);
    assert_eq!(output.status.code(), Some(2));
    let output = invoke_in(&scratch, &["plugin", "install", "example.wasm"]);
    assert_eq!(
        text(&output.stdout),
        "declared plugin example in .github/actionlint.toml\n"
    );
    assert_eq!(
        fs::read_to_string(&configuration).unwrap(),
        indoc! {r#"
            [[plugins]]
            name      = "example"
            component = "example.wasm"
        "#}
    );
    let output = invoke_in(&scratch, &["plugin", "list"]);
    assert_eq!(text(&output.stdout), "example example.wasm\n");
    fs::remove_file(&configuration).unwrap();
    let output = invoke_in(&scratch, &["plugin", "list"]);
    assert_eq!(text(&output.stdout), "no plugins\n");
    fs::remove_dir_all(scratch).unwrap();
}

#[test]
fn group_help_lists_the_commands_of_the_group() {
    let output = invoke_in(&fixtures(), &["config", "--help"]);
    assert_eq!(
        text(&output.stdout),
        concat!(
            "actionlint config\n",
            "\n",
            "Create, show and validate the configuration file\n",
            "\n",
            "Usage: actionlint config <command>\n",
            "\n",
            "Commands:\n",
            "  init      Write a starter configuration to .github/actionlint.<format>\n",
            "  show      Show the effective configuration of the current directory and the\n",
            "            origin of each value\n",
            "  validate  Validate the configuration file of the current directory\n",
            "\n",
            "Global options:\n",
            "  -h, --help     Show help\n",
            "  -V, --version  Show version\n",
            "  --json         Write structured JSON\n",
        )
    );
}

#[test]
fn the_default_check_command_and_fix_print_their_help() {
    let output = invoke_in(&fixtures(), &["--help"]);
    assert_eq!(
        text(&output.stdout),
        concat!(
            "actionlint\n",
            "\n",
            "Lint the workflows and action manifests of a repository\n",
            "\n",
            "Usage: actionlint [paths...] [options]\n",
            "\n",
            "Arguments:\n",
            "  paths  Directories to discover workflows and action manifests in, or files to\n",
            "         lint. Without a path, the check reads the current directory\n",
            "\n",
            "Options:\n",
            "  -o, --format, --output <format[=file]>  Report format pretty, text, oneline,\n",
            "                                          gcc, json, jsonl, sarif or github,\n",
            "                                          written to standard output, or\n",
            "                                          FORMAT=FILE to write a file. Repeat\n",
            "                                          the flag or pass a comma list for\n",
            "                                          several reports [default: pretty]\n",
            "  --cache-directory <path>                Directory for cached remote action\n",
            "                                          manifests and reusable workflows. The\n",
            "                                          flag overrides network.cache-directory\n",
            "  --config <path>                         Configuration file to apply to every\n",
            "                                          input instead of\n",
            "                                          .github/actionlint.{yaml,yml,json,jsonc,toml}\n",
            "                                          in each project root\n",
            "  --force                                 Replace existing report files\n",
            "                                          [default: false]\n",
            "  --no-config                             Apply no configuration file [conflicts\n",
            "                                          with: --config; default: false]\n",
            "  --offline                               Resolve remote actions and reusable\n",
            "                                          workflows only from the cache, without\n",
            "                                          network access. The flag overrides\n",
            "                                          network.offline [default: false]\n",
            "  --online                                Allow network access for remote\n",
            "                                          actions and reusable workflows. The\n",
            "                                          flag overrides network.offline\n",
            "                                          [conflicts with: --offline; default:\n",
            "                                          false]\n",
            "  --plugin <path>                         WebAssembly component file of a plugin\n",
            "                                          to run in addition to the configured\n",
            "                                          plugins. Repeat the flag for each\n",
            "                                          plugin [default: []]\n",
            "  --remote-findings <value>               Report findings in remote actions and\n",
            "                                          reusable workflows: failing reports\n",
            "                                          only the codes that fail the GitHub\n",
            "                                          run, all reports every finding. The\n",
            "                                          flag overrides lint.remote-findings\n",
            "                                          [choices: failing, all]\n",
            "\n",
            "Global options:\n",
            "  -h, --help     Show help\n",
            "  -V, --version  Show version\n",
            "  --json         Write structured JSON\n",
        )
    );
    let output = invoke_in(&fixtures(), &["fix", "--help"]);
    assert_eq!(
        text(&output.stdout),
        concat!(
            "actionlint fix\n",
            "\n",
            "Apply safe fixes, check the files again and report the remaining findings\n",
            "\n",
            "Usage: actionlint fix [paths...] [options]\n",
            "\n",
            "Arguments:\n",
            "  paths  Directories to discover workflows and action manifests in, or files to\n",
            "         lint. Without a path, the check reads the current directory\n",
            "\n",
            "Options:\n",
            "  --cache-directory <path>   Directory for cached remote action manifests and\n",
            "                             reusable workflows. The flag overrides\n",
            "                             network.cache-directory\n",
            "  --config <path>            Configuration file to apply to every input instead\n",
            "                             of .github/actionlint.{yaml,yml,json,jsonc,toml} in\n",
            "                             each project root\n",
            "  --diff                     Print the edits as a unified diff and write no\n",
            "                             files [default: false]\n",
            "  --include-suggested        Also apply fixes that need review [default: false]\n",
            "  --no-config                Apply no configuration file [conflicts with:\n",
            "                             --config; default: false]\n",
            "  --offline                  Resolve remote actions and reusable workflows only\n",
            "                             from the cache, without network access. The flag\n",
            "                             overrides network.offline [default: false]\n",
            "  --online                   Allow network access for remote actions and\n",
            "                             reusable workflows. The flag overrides\n",
            "                             network.offline [conflicts with: --offline;\n",
            "                             default: false]\n",
            "  --plugin <path>            WebAssembly component file of a plugin to run in\n",
            "                             addition to the configured plugins. Repeat the flag\n",
            "                             for each plugin [default: []]\n",
            "  --remote-findings <value>  Report findings in remote actions and reusable\n",
            "                             workflows: failing reports only the codes that fail\n",
            "                             the GitHub run, all reports every finding. The flag\n",
            "                             overrides lint.remote-findings [choices: failing,\n",
            "                             all]\n",
            "\n",
            "Global options:\n",
            "  -h, --help     Show help\n",
            "  -V, --version  Show version\n",
            "  --json         Write structured JSON\n",
        )
    );
}

#[test]
fn a_report_that_cannot_be_written_is_an_operational_failure() {
    let configured = ConfiguredRepositoryCopy::new(
        "cli-a-report-that-cannot-be-written-is-an-operational-failure",
    );
    let scratch = scratch_directory("cli-report-unwritable");
    let target = format!("json={}", scratch.join("missing/report.json").display());
    let output = offline_check_in(
        &configured.parent,
        &["-o", &target, "configured-repository"],
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(
        text(&output.stderr).starts_with(&format!(
            "{}: ",
            scratch.join("missing/report.json").display()
        )),
        "{}",
        text(&output.stderr)
    );
    let output = offline_check_in(
        &configured.parent,
        &["-o", "json=", "configured-repository"],
    );
    assert_eq!(output.status.code(), Some(2));
    fs::remove_dir_all(scratch).unwrap();
}

#[test]
fn a_workflow_named_like_a_sibling_workflow_is_reported_when_only_it_is_checked() {
    let scratch = scratch_directory("cli-a-workflow-named-like-a-sibling-workflow");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/go-codes/duplicate-workflow-name/workflow-name-used-twice"),
        &scratch,
    );
    let output = offline_check_in(&scratch, &["-o", "oneline", ".github/workflows/ci.yml"]);
    assert_eq!(
        text(&output.stdout),
        ".github/workflows/ci.yml:1:7: warning: workflow name \"CI\" is also used by \".github/workflows/nightly.yml\" (as \"ci\"), and the Actions tab and workflow_run filters cannot tell these workflows apart [duplicate-workflow-name/workflow-name-used-twice]\n"
    );
    assert_eq!(
        text(&output.stderr),
        "Checked 1 file: 0 errors, 1 warning, 0 information\n"
    );
    let output = offline_check_in(&scratch, &["-o", "oneline"]);
    assert_eq!(
        text(&output.stdout),
        concat!(
            ".github/workflows/ci.yml:1:7: warning: workflow name \"CI\" is also used by \".github/workflows/nightly.yml\" (as \"ci\"), and the Actions tab and workflow_run filters cannot tell these workflows apart [duplicate-workflow-name/workflow-name-used-twice]\n",
            ".github/workflows/nightly.yml:1:7: warning: workflow name \"ci\" is also used by \".github/workflows/ci.yml\" (as \"CI\"), and the Actions tab and workflow_run filters cannot tell these workflows apart [duplicate-workflow-name/workflow-name-used-twice]\n",
        )
    );
    fs::remove_dir_all(scratch).unwrap();
}
