use indoc::indoc;

use crate::{
    OwnedFindingTexts, ProjectFixture, explanations_and_rules_of_unevaluated_places, note,
    owned_texts, rule_findings, rule_workflow_findings, texts, unevaluated_places_naming_rule,
};

const RULE: &str = "rshellcheck:workflow-command-syntax";

const HELP: &str = "write ::name::message or ::name key=value::message, and wrap an intended example in ::stop-commands::";

fn reported(workflow: &str) -> Vec<(String, String, String, Option<String>)> {
    rule_workflow_findings(RULE, workflow)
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
    let findings = rule_workflow_findings(
        RULE,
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
fn scripts_the_rule_cannot_read_are_noted_as_unevaluated() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo "::notise::text"
                    shell: sh -o pipefail {0}
                  - run: echo "unterminated
        "#},
    );
    similar_asserts::assert_eq!(
        actual: unevaluated_places_naming_rule(&fixture.build(), RULE),
        expected: vec![
            note(
                "cannot check the run scripts under shell \"sh -o pipefail {0}\", whose options lie outside the known options of that shell",
                "workflow.yml",
                &[indoc! {r#"
                    run: echo "::notise::text"
                            shell: sh -o pipefail {0}"#}],
            ),
            note(
                "cannot check a run script that fails to parse",
                "workflow.yml",
                &["run: echo \"unterminated"],
            ),
        ]
    );
}

#[test]
fn one_note_for_a_skipped_script_lists_every_rule_of_the_plugin_that_skips_it() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo "::notise::text"
                    shell: bash -c {0}
                  - run: echo "unterminated
        "#},
    );
    let rules =
        |names: &[&str]| -> Vec<String> { names.iter().map(|name| (*name).to_owned()).collect() };
    similar_asserts::assert_eq!(
        actual: explanations_and_rules_of_unevaluated_places(&fixture.build()),
        expected: vec![
            (
                "cannot check the run scripts under shell \"bash -c {0}\", where the step passes the script path as the command string"
                    .to_owned(),
                rules(&[
                    "rshellcheck",
                    "rshellcheck:errexit-status",
                    "rshellcheck:invalid-output-file",
                    "rshellcheck:workflow-command-syntax",
                ]),
            ),
            (
                "cannot check a run script that fails to parse".to_owned(),
                rules(&[
                    "rshellcheck:errexit-status",
                    "rshellcheck:invalid-output-file",
                    "rshellcheck:workflow-command-syntax",
                ]),
            ),
        ]
    );
}

#[test]
fn scripts_under_powershell_from_defaults_or_the_runner_stay_unread_and_a_composite_bash_step_is_read()
 {
    let workflow_case = |workflow: &str| {
        let mut fixture = ProjectFixture::new();
        fixture.workflow("workflow.yml", workflow);
        let project = fixture.build();
        (
            owned_texts(&rule_findings(RULE, &project)),
            unevaluated_places_naming_rule(&project, RULE),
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
            owned_texts(&rule_findings(RULE, &project)),
            unevaluated_places_naming_rule(&project, RULE),
        )
    };
    let actual: Vec<(&str, (OwnedFindingTexts, Vec<crate::SkippedNote>))> = vec![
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
    let expected: Vec<(&str, (OwnedFindingTexts, Vec<crate::SkippedNote>))> = vec![
        ("job defaults shell pwsh", (Vec::new(), Vec::new())),
        ("workflow defaults shell pwsh", (Vec::new(), Vec::new())),
        ("windows runner default", (Vec::new(), Vec::new())),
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

#[test]
fn a_shell_that_reads_the_script_without_running_it_prints_no_command() {
    let findings = rule_workflow_findings(
        RULE,
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo '::unknown-command::message'
                    shell: bash -n {0}
                  - run: echo '::unknown-command::message'
                    shell: bash -e {0}
        "#},
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings).len(),
        expected: 1
    );
}
