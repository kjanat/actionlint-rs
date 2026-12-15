use indoc::indoc;

use crate::{
    ProjectFixture, note, rule_findings, rule_workflow_findings, texts,
    unevaluated_places_naming_rule,
};

const RULE: &str = "rshellcheck:invalid-output-file";

const HELP: &str =
    "write NAME=value, or NAME<<DELIMITER, the value lines and DELIMITER on a line of its own";

fn reported(workflow: &str) -> Vec<(String, String, String, Option<String>)> {
    rule_workflow_findings(RULE, workflow)
        .into_iter()
        .map(|finding| (finding.code, finding.text, finding.message, finding.help))
        .collect()
}

fn finding(code: &str, statement: &str) -> (String, String, String, Option<String>) {
    (
        code.to_owned(),
        "\"$GITHUB_OUTPUT\"".to_owned(),
        statement.to_owned(),
        Some(HELP.to_owned()),
    )
}

#[test]
fn a_line_without_a_record_form_is_reported_at_the_output_file() {
    similar_asserts::assert_eq!(
        actual: reported(include_str!(
            "../../../../tests/fixtures/go-codes/invalid-output-file/line-neither-name-value-nor-heredoc.yml"
        )),
        expected: [finding(
            "line-without-a-record-form",
            "GITHUB_OUTPUT receives the line \"available\", which is neither NAME=value nor NAME<<DELIMITER",
        )]
    );
}

#[test]
fn a_delimited_record_without_a_name_or_a_delimiter_is_reported() {
    similar_asserts::assert_eq!(
        actual: reported(include_str!(
            "../../../../tests/fixtures/go-codes/invalid-output-file/multiline-record-empty-name-or-delimiter.yml"
        )),
        expected: [finding(
            "delimited-record-without-name-or-delimiter",
            "GITHUB_OUTPUT receives the record \"name<<\", which lacks a name or a delimiter",
        )]
    );
}

#[test]
fn a_delimited_record_without_its_closing_delimiter_is_reported() {
    similar_asserts::assert_eq!(
        actual: reported(include_str!(
            "../../../../tests/fixtures/go-codes/invalid-output-file/multiline-record-without-matching-delimiter.yml"
        )),
        expected: [finding(
            "delimited-record-without-closing-delimiter",
            "GITHUB_OUTPUT receives the record \"name<<EOF\" and no line \"EOF\" that ends it",
        )]
    );
}

#[test]
fn the_environment_and_state_files_follow_the_same_record_format() {
    let findings = rule_workflow_findings(
        RULE,
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo 'PATH_ENTRY' >> "$GITHUB_ENV"
                  - run: echo 'saved<<END' >> "$GITHUB_STATE"
                  - run: printf 'name=value\n' >> "$GITHUB_OUTPUT"
        "#},
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [
            (
                "workflow.yml",
                "line-without-a-record-form",
                "\"$GITHUB_ENV\""
            ),
            (
                "workflow.yml",
                "delimited-record-without-closing-delimiter",
                "\"$GITHUB_STATE\""
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .map(|finding| finding.message.as_str())
            .collect::<Vec<_>>(),
        expected: [
            "GITHUB_ENV receives the line \"PATH_ENTRY\", which is neither NAME=value nor NAME<<DELIMITER",
            "GITHUB_STATE receives the record \"saved<<END\" and no line \"END\" that ends it",
        ]
    );
}

#[test]
fn scripts_outside_the_literal_forms_are_left_alone() {
    let findings = rule_workflow_findings(
        RULE,
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo '${{ inputs.line }}' >> "$GITHUB_OUTPUT"
                  - run: |
                      make
                      echo 'available' >> "$GITHUB_OUTPUT"
        "#},
    );
    similar_asserts::assert_eq!(actual: texts(&findings), expected: []);
}

#[test]
fn a_composite_action_step_is_checked_like_a_job_step() {
    let mut fixture = ProjectFixture::new();
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: echo 'available' >> "$GITHUB_OUTPUT"
                  shell: bash
        "#},
    );
    similar_asserts::assert_eq!(
        actual: texts(&rule_findings(RULE, &fixture.build())),
        expected: [(
            "action.yml",
            "line-without-a-record-form",
            "\"$GITHUB_OUTPUT\""
        )]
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
                  - run: echo 'available' >> "$GITHUB_OUTPUT"
                    shell: bash -c {0}
                  - run: echo "unterminated >> "$GITHUB_OUTPUT"
        "#},
    );
    similar_asserts::assert_eq!(
        actual: unevaluated_places_naming_rule(&fixture.build(), RULE),
        expected: vec![
            note(
                "cannot check the run scripts under shell \"bash -c {0}\", where the step passes the script path as the command string",
                "workflow.yml",
                &[indoc! {r#"
                    run: echo 'available' >> "$GITHUB_OUTPUT"
                            shell: bash -c {0}"#}],
            ),
            note(
                "cannot check a run script that fails to parse",
                "workflow.yml",
                &["run: echo \"unterminated >> \"$GITHUB_OUTPUT\""],
            ),
        ]
    );
}

#[test]
fn a_shell_that_reads_the_script_without_running_it_writes_no_record() {
    let findings = rule_workflow_findings(
        RULE,
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo 'available' >> "$GITHUB_OUTPUT"
                    shell: bash -n {0}
                  - run: echo 'available' >> "$GITHUB_OUTPUT"
                    shell: bash -o noexec {0}
                  - run: echo 'available' >> "$GITHUB_OUTPUT"
                    shell: bash -e {0}
        "#},
    );
    similar_asserts::assert_eq!(
        actual: texts(&findings),
        expected: [(
            "workflow.yml",
            "line-without-a-record-form",
            "\"$GITHUB_OUTPUT\""
        )]
    );
}
