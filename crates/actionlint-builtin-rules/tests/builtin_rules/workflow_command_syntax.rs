use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::IncompletenessNote;
use indoc::indoc;

use crate::common::{
    OwnedFindingTextsAndSkippedRuleNotes, ProjectFixture, findings, owned_texts,
    skipped_rule_note_parts, skipped_rule_notes_naming_rule, texts, workflow_findings,
};

const RULE: &str = "workflow-command-syntax";

const HELP: &str = "write ::name::message or ::name key=value::message, and wrap an intended example in ::stop-commands::";

fn reported(workflow: &str) -> Vec<(String, String, String, Option<String>)> {
    workflow_findings(workflow, RULE)
        .into_iter()
        .map(|finding| (finding.code, finding.text, finding.message, finding.help))
        .collect()
}

#[test]
fn an_unknown_command_name_is_reported_from_the_go_fixture() {
    similar_asserts::assert_eq!(
        actual: reported(include_str!(
            "../../../../tests/fixtures/go-codes/workflow-command-syntax/unknown-workflow-command.yml"
        )),
        expected: [(
            "unknown-workflow-command".to_owned(),
            "\"::notise::Up to date\"".to_owned(),
            "the runner knows no workflow command \"notise\", so it prints this line as text"
                .to_owned(),
            Some(HELP.to_owned()),
        )]
    );
}

#[test]
fn a_command_without_its_closing_separator_is_reported_from_the_go_fixture() {
    similar_asserts::assert_eq!(
        actual: reported(include_str!(
            "../../../../tests/fixtures/go-codes/workflow-command-syntax/workflow-command-without-closing-separator.yml"
        )),
        expected: [(
            "workflow-command-without-closing-separator".to_owned(),
            "\"::notice:Up to date\"".to_owned(),
            "workflow command \"notice\" has no \"::\" after its name and properties, so the runner prints this line as text"
                .to_owned(),
            Some(HELP.to_owned()),
        )]
    );
}

#[test]
fn only_printed_lines_before_unknown_output_are_read() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: |
                      # echo "::notise::in a comment"
                      set -eu
                      echo 'ok' >> "$GITHUB_OUTPUT"
                      printf '::warning::fine\n::debg::first\n'
                      echo "::stop-commands::example-token"
                      echo "::notise::an example"
                      echo "::example-token::"
                      echo "::endgroup:"
                      make
                      echo "::notise::after unknown output"
                  - run: |
                      cat > notes.txt <<'EOF'
                      ::notise::in a file
                      EOF
                  - run: echo '::notise::${{ inputs.text }}'
                  - run: echo "::notise::$TEXT"
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "unknown-workflow-command",
                r"'::warning::fine\n::debg::first\n'"
            ),
            (
                "workflow.yml",
                "workflow-command-without-closing-separator",
                "\"::endgroup:\""
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings[0].message,
        expected: "the runner knows no workflow command \"debg\", so it prints this line as text"
    );
}

#[test]
fn scripts_the_rule_cannot_read_are_noted_as_skipped() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: Write-Output "::notise::text"
                    shell: pwsh
                  - run: echo "unterminated
        "#},
    );
    similar_asserts::assert_eq!(
        actual: skipped_rule_notes_naming_rule(&fixture.build(), RULE),
        expected: vec![
            skipped_rule_note_parts(
                "cannot check the run scripts under shell \"pwsh\", a shell other than bash and sh",
                "workflow.yml",
                &[indoc! {r#"
                    run: Write-Output "::notise::text"
                            shell: pwsh"#}],
            ),
            skipped_rule_note_parts(
                "cannot check a run script that fails to parse",
                "workflow.yml",
                &["run: echo \"unterminated"],
            ),
        ]
    );
}

#[test]
fn one_note_for_a_skipped_script_lists_every_script_rule_that_skips_it() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: Write-Output "::notise::text"
                    shell: pwsh
                  - run: echo "unterminated
        "#},
    );
    let project = fixture.build();
    let report = analyze(&project, &builtin_rule_set().unwrap());
    let rules_of_each_note: Vec<(&str, Vec<&str>)> = report
        .completeness
        .notes()
        .into_iter()
        .filter_map(|note| match note {
            IncompletenessNote::RulesSkipped { rules, reason, .. }
                if rules.iter().any(|rule| rule.as_str() == RULE) =>
            {
                Some((
                    reason.explanation,
                    rules.iter().map(|rule| rule.as_str()).collect(),
                ))
            }
            IncompletenessNote::Reason { .. } | IncompletenessNote::RulesSkipped { .. } => None,
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: (report.rule_defects, rules_of_each_note),
        expected: (
            Vec::new(),
            vec![
                (
                    "cannot check the run scripts under shell \"pwsh\", a shell other than bash and sh",
                    vec![
                        "errexit-status",
                        "invalid-output-file",
                        "shellcheck",
                        "workflow-command-syntax",
                    ],
                ),
                (
                    "cannot check a run script that fails to parse",
                    vec!["errexit-status", "invalid-output-file", "workflow-command-syntax"],
                ),
            ],
        ),
    );
}

#[test]
fn the_shell_from_job_defaults_workflow_defaults_the_runner_or_a_composite_step_decides_the_check()
{
    let workflow_case = |workflow: &str| {
        let mut fixture = ProjectFixture::new();
        fixture.workflow("workflow.yml", workflow);
        let project = fixture.build();
        (
            owned_texts(&findings(&project, RULE)),
            skipped_rule_notes_naming_rule(&project, RULE),
        )
    };
    let composite_case = {
        let mut fixture = ProjectFixture::new();
        fixture.manifest(
            "action.yml",
            indoc! {r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - shell: bash
                      run: echo "::notise::x"
            "#},
        );
        let project = fixture.build();
        (
            owned_texts(&findings(&project, RULE)),
            skipped_rule_notes_naming_rule(&project, RULE),
        )
    };
    let actual: Vec<(&str, OwnedFindingTextsAndSkippedRuleNotes)> = vec![
        (
            "job defaults shell pwsh",
            workflow_case(indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    defaults:
                      run:
                        shell: pwsh
                    steps:
                      - run: echo "::notise::x"
            "#}),
        ),
        (
            "workflow defaults shell pwsh",
            workflow_case(indoc! {r#"
                on: push
                defaults:
                  run:
                    shell: pwsh
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo "::notise::x"
            "#}),
        ),
        (
            "windows runner default",
            workflow_case(indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: windows-latest
                    steps:
                      - run: echo "::notise::x"
            "#}),
        ),
        ("composite step shell bash", composite_case),
    ];
    let pwsh_note = || {
        vec![skipped_rule_note_parts(
            "cannot check the run scripts under shell \"pwsh\", a shell other than bash and sh",
            "workflow.yml",
            &["run: echo \"::notise::x\""],
        )]
    };
    let expected: Vec<(&str, OwnedFindingTextsAndSkippedRuleNotes)> = vec![
        ("job defaults shell pwsh", (Vec::new(), pwsh_note())),
        ("workflow defaults shell pwsh", (Vec::new(), pwsh_note())),
        (
            "windows runner default",
            (
                Vec::new(),
                vec![skipped_rule_note_parts(
                    "cannot check the run scripts without a shell on Windows runners, which run them in PowerShell",
                    "workflow.yml",
                    &["run: echo \"::notise::x\""],
                )],
            ),
        ),
        (
            "composite step shell bash",
            (
                vec![(
                    "action.yml".to_owned(),
                    "unknown-workflow-command".to_owned(),
                    "\"::notise::x\"".to_owned(),
                )],
                Vec::new(),
            ),
        ),
    ];
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}
