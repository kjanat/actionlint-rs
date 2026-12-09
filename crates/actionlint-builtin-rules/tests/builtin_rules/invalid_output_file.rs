use indoc::indoc;

use crate::common::{
    ProjectFixture, skipped_rule_note_parts, skipped_rule_notes_naming_rule, texts,
    workflow_findings,
};

const HELP: &str =
    "write NAME=value, or NAME<<DELIMITER, the value lines and DELIMITER on a line of its own";

fn reported(workflow: &str) -> Vec<(String, String, String, Option<String>)> {
    workflow_findings(workflow, "invalid-output-file")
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
    let findings = workflow_findings(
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
        "invalid-output-file",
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
    let findings = workflow_findings(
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
        "invalid-output-file",
    );
    similar_asserts::assert_eq!(actual: texts(&findings), expected: []);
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
                  - run: echo 'available' >> "$env:GITHUB_OUTPUT"
                    shell: pwsh
                  - run: echo "unterminated >> "$GITHUB_OUTPUT"
        "#},
    );
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: echo 'available' >> "$GITHUB_OUTPUT"
        "#},
    );
    similar_asserts::assert_eq!(
        actual: skipped_rule_notes_naming_rule(&fixture.build(), "invalid-output-file"),
        expected: vec![
            skipped_rule_note_parts(
                "cannot check the run scripts under shell \"pwsh\", a shell other than bash and sh",
                "workflow.yml",
                &[indoc! {r#"
                    run: echo 'available' >> "$env:GITHUB_OUTPUT"
                            shell: pwsh"#}],
            ),
            skipped_rule_note_parts(
                "cannot check a run script that fails to parse",
                "workflow.yml",
                &["run: echo \"unterminated >> \"$GITHUB_OUTPUT\""],
            ),
        ]
    );
}
