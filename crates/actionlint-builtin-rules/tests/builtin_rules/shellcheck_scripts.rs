use crate::common::{ProjectFixture, findings, manifest_findings, texts, workflow_findings};

const RULE: &str = "shellcheck";

fn job_with_steps(steps: &str) -> String {
    format!("on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n{steps}")
}

#[test]
fn one_rule_reports_job_steps_and_composite_action_steps() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow("workflow.yml", &job_with_steps("      - run: echo $1\n"));
    fixture.manifest(
        "action.yml",
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - run: echo $1\n      shell: bash\n",
    );
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "shellcheck-information", "$1"),
            ("action.yml", "shellcheck-information", "$1"),
        ]
    );
    let expected = "SC2086: Double quote to prevent globbing and word splitting";
    assert_eq!(findings[0].message, expected);
    assert_eq!(findings[1].message, expected);
}

#[test]
fn findings_in_a_literal_block_map_to_their_source_line() {
    let findings = workflow_findings(
        &job_with_steps("      - run: |\n          echo ok\n          echo $1\n"),
        RULE,
    );
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "shellcheck-information", "$1")]
    );
}

#[test]
fn findings_in_a_folded_block_map_across_folded_line_breaks() {
    let findings = workflow_findings(
        &job_with_steps("      - run: >\n          echo\n          ok $1\n"),
        RULE,
    );
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "shellcheck-information", "$1")]
    );
}

#[test]
fn findings_in_a_double_quoted_scalar_map_across_escape_sequences() {
    let findings = workflow_findings(
        &job_with_steps("      - run: \"true\\n\\techo \\u00e9 $1\"\n"),
        RULE,
    );
    assert_eq!(
        texts(&findings),
        [("workflow.yml", "shellcheck-information", "$1")]
    );
}

#[test]
fn an_aliased_script_is_checked_where_its_anchor_holds_the_text() {
    let findings = workflow_findings(
        &job_with_steps(
            "      - run: &script echo $1\n      - run: *script\n      - run: [echo, $1]\n",
        ),
        RULE,
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "shellcheck-information", "$1"),
            ("workflow.yml", "shellcheck-information", "$1"),
        ]
    );
}

#[test]
fn template_expressions_are_masked_and_keep_later_offsets() {
    let findings = workflow_findings(
        &job_with_steps(
            "      - run: |\n          if ${{ contains(github.ref, 'é}}') }}; then echo $1; fi\n          echo \"${{ github.ref }}\" $2\n",
        ),
        RULE,
    );
    assert_eq!(
        texts(&findings),
        [
            ("workflow.yml", "shellcheck-information", "$1"),
            ("workflow.yml", "shellcheck-information", "$2"),
        ]
    );
}

#[test]
fn severities_choose_the_rule_code() {
    let findings = workflow_findings(
        &job_with_steps(
            "      - run: '[ -z \"$x\"]'\n      - run: cd dir\n      - run: echo $1\n      - run: x=`date`\n",
        ),
        RULE,
    );
    let codes: Vec<(&str, &str, &str)> = findings
        .iter()
        .map(|finding| {
            (
                finding.code.as_str(),
                finding.text.as_str(),
                finding.message.get(..6).unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        codes,
        [
            ("shellcheck-error", "", "SC1073"),
            ("shellcheck-error", "", "SC1019"),
            ("shellcheck-error", "", "SC1020"),
            ("shellcheck-error", "", "SC1072"),
            ("shellcheck-warning", "cd dir", "SC2164"),
            ("shellcheck-information", "$1", "SC2086"),
            ("shellcheck-warning", "x", "SC2034"),
            ("shellcheck-style", "`date`", "SC2006"),
        ]
    );
    assert_eq!(
        findings[4].message,
        "SC2164: Use 'cd ... || exit' or 'cd ... || return' in case cd fails"
    );
}

#[test]
fn the_effective_shell_chooses_the_dialect_or_skips_the_script() {
    let steps = [
        "      - run: '[[ -n $x ]]'\n        shell: sh\n",
        "      - run: '[[ -n $x ]]'\n        shell: bash -e {0}\n",
        "      - run: echo $1\n        shell: bash -e\n",
        "      - run: echo $1\n        shell: pwsh\n",
        "      - run: echo $1\n        shell: ${{ inputs.shell }}\n",
        "      - run: echo $1\n        shell: SH\n",
    ]
    .concat();
    let findings = workflow_findings(&job_with_steps(&steps), RULE);
    let codes: Vec<(&str, &str)> = findings
        .iter()
        .map(|finding| {
            (
                finding.code.as_str(),
                finding.message.get(..6).unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        codes,
        [
            ("shellcheck-warning", "SC3010"),
            ("shellcheck-information", "SC2086"),
        ]
    );
}

#[test]
fn runner_defaults_check_linux_and_macos_and_skip_windows_and_unknown_runners() {
    let on = |runs_on: &str| {
        workflow_findings(
            &format!(
                "on: push\njobs:\n  test:\n    runs-on: {runs_on}\n    steps:\n      - run: echo $1\n"
            ),
            RULE,
        )
        .len()
    };
    assert_eq!(on("ubuntu-latest"), 1);
    assert_eq!(on("macos-latest"), 1);
    assert_eq!(on("windows-latest"), 0);
    assert_eq!(on("${{ matrix.os }}"), 0);
    let defaults = workflow_findings(
        "on: push\ndefaults:\n  run:\n    shell: ${{ inputs.shell }}\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo $1\n",
        RULE,
    );
    assert_eq!(defaults, []);
}

#[test]
fn excluded_codes_follow_the_go_implementation() {
    let findings = manifest_findings(
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - run: |\n        source ./env.sh\n        echo \"$UNDEFINED_ELSEWHERE\"\n        if [ \"a\" = \"b\" ]; then echo; fi\n        for x in 1; do echo \"$x\"; done\n      shell: bash\n",
        RULE,
    );
    assert_eq!(findings, []);
}
