use indoc::indoc;

use crate::common::OwnedFindingTexts;
use crate::common::ProjectFixture;
use crate::common::UnevaluatedPlaceParts;
use crate::common::findings;
use crate::common::owned_texts;
use crate::common::texts;
use crate::common::unevaluated_places_naming_rule;
use crate::common::workflow_findings;

const RULE: &str = "workflow-command-syntax";

const HELP: &str = "::stop-commands:: turns off commands for lines you want to print";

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
            "workflow command \"notise\" doesn't exist, so this line is only printed"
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
            "workflow command \"notice\" has no closing \"::\", so this line is only printed"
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
        expected: "workflow command \"debg\" doesn't exist, so this line is only printed"
    );
}

#[test]
fn the_shell_from_job_defaults_workflow_defaults_the_runner_or_a_composite_step_picks_the_reader() {
    let workflow_case = |workflow: &str| {
        let mut fixture = ProjectFixture::new();
        fixture.workflow("workflow.yml", workflow);
        owned_texts(&findings(&fixture.build(), RULE))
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
                    - shell: python
                      run: print("::notise::y")
            "#},
        );
        owned_texts(&findings(&fixture.build(), RULE))
    };
    let actual: Vec<(&str, OwnedFindingTexts)> = vec![
        (
            "job defaults shell sh",
            workflow_case(indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    defaults:
                      run:
                        shell: sh
                    steps:
                      - run: echo "::notise::x"
            "#}),
        ),
        (
            "workflow defaults shell python",
            workflow_case(indoc! {r#"
                on: push
                defaults:
                  run:
                    shell: python
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: print('::notise::x')
            "#}),
        ),
        (
            "container default sh",
            workflow_case(indoc! {r#"
                on: push
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    container: alpine:3
                    steps:
                      - run: echo "::notise::x"
            "#}),
        ),
        ("composite steps with shells", composite_case),
    ];
    let finding = |document: &str, text: &str| {
        vec![(
            document.to_owned(),
            "unknown-workflow-command".to_owned(),
            text.to_owned(),
        )]
    };
    let mut composite = finding("action.yml", "\"::notise::x\"");
    composite.extend(finding("action.yml", "\"::notise::y\""));
    let expected: Vec<(&str, OwnedFindingTexts)> = vec![
        (
            "job defaults shell sh",
            finding("workflow.yml", "\"::notise::x\""),
        ),
        (
            "workflow defaults shell python",
            finding("workflow.yml", "'::notise::x'"),
        ),
        (
            "container default sh",
            finding("workflow.yml", "\"::notise::x\""),
        ),
        ("composite steps with shells", composite),
    ];
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}

#[test]
fn a_script_without_a_reader_gets_no_finding_and_no_note() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ${{ inputs.runner }}
                steps:
                  - run: echo "::notise::x"
                  - shell: fish {0}
                    run: echo "::notise::x"
        "#},
    );
    let project = fixture.build();
    similar_asserts::assert_eq!(
        actual: (
            owned_texts(&findings(&project, RULE)),
            unevaluated_places_naming_rule(&project, RULE)
        ),
        expected: (Vec::new(), Vec::<UnevaluatedPlaceParts>::new())
    );
}

#[test]
fn a_shell_that_reads_the_script_without_running_it_prints_no_command() {
    similar_asserts::assert_eq!(
        actual: reported(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo '::unknown-command::message'
                    shell: bash -n {0}
                  - run: echo '::unknown-command::message'
                    shell: bash -e {0}
        "#})
        .len(),
        expected: 1
    );
}

#[test]
fn a_composite_step_is_read_under_each_shell_that_its_expression_chooses() {
    let mut fixture = ProjectFixture::new();
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            inputs:
              posix: {description: p}
            runs:
              using: composite
              steps:
                - run: echo "::notise::one"
                  shell: ${{ inputs.posix == 'true' && 'sh' || 'bash' }}
                - run: echo "::notise::two"
                  shell: ${{ inputs.posix == 'true' && 'sh -n {0}' || 'fish {0}' }}
        "#},
    );
    similar_asserts::assert_eq!(
        actual: owned_texts(&findings(&fixture.build(), RULE)),
        expected: [(
            "action.yml".to_owned(),
            "unknown-workflow-command".to_owned(),
            "\"::notise::one\"".to_owned(),
        )]
    );
}
