use crate::common::{ProjectFixture, findings, texts, workflow_findings};
use indoc::{formatdoc, indoc};

fn length_findings(text: &str) -> Vec<(String, String, Option<String>)> {
    workflow_findings(text, "expression-syntax")
        .into_iter()
        .map(|finding| (finding.code, finding.message, finding.help))
        .collect()
}

fn run_with_prefix(prefix_length: usize) -> String {
    formatdoc!(
        r##"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: "#{}${{{{ github.sha }}}}"
        "##,
        "x".repeat(prefix_length - 1)
    )
}

#[test]
fn expression_length_rejects_the_language_service_fixture() {
    let workflow = include_str!("testdata/expression_length/errors-step-run-exceeds-length.yml")
        .split(indoc! {r#"

            ---
        "#})
        .nth(1)
        .unwrap();
    similar_asserts::assert_eq!(
        actual: length_findings(workflow),
        expected: vec![(
            "expression-exceeds-maximum-length".to_owned(),
            "the runner turns this text into a format() expression of 21350 characters, and it rejects expressions longer than 21000".to_owned(),
            Some("move the text into a file or an environment variable".to_owned()),
        )],
    );
}

#[test]
fn expression_length_measures_the_format_call_of_interpolated_text() {
    similar_asserts::assert_eq!(
        actual: length_findings(&run_with_prefix(20975)),
        expected: vec![],
    );
    similar_asserts::assert_eq!(
        actual: length_findings(&run_with_prefix(20976)),
        expected: vec![(
            "expression-exceeds-maximum-length".to_owned(),
            "the runner turns this text into a format() expression of 21001 characters, and it rejects expressions longer than 21000".to_owned(),
            Some("move the text into a file or an environment variable".to_owned()),
        )],
    );
    let quotes_and_braces = formatdoc!(
        r##"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: "#{}${{{{ github.sha }}}}"
        "##,
        "'{".repeat(5244)
    );
    similar_asserts::assert_eq!(
        actual: length_findings(&quotes_and_braces),
        expected: vec![(
            "expression-exceeds-maximum-length".to_owned(),
            "the runner turns this text into a format() expression of 21002 characters, and it rejects expressions longer than 21000".to_owned(),
            Some("move the text into a file or an environment variable".to_owned()),
        )],
    );
}

#[test]
fn expression_length_measures_a_whole_value_expression() {
    let at_limit = formatdoc!(
        r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: ${{{{ format('{}') }}}}
        "#,
        "a".repeat(20990)
    );
    similar_asserts::assert_eq!(actual: length_findings(&at_limit), expected: []);
    let over_limit = at_limit.replace("aaaa'", "aaaaa'");
    similar_asserts::assert_eq!(
        actual: length_findings(&over_limit),
        expected: [(
            "expression-exceeds-maximum-length".to_owned(),
            "the expression is 21001 characters long, and the runner rejects expressions longer than 21000".to_owned(),
            None
        )]
    );
}

#[test]
fn expression_length_reports_workflow_and_manifest_expressions() {
    let mut fixture = ProjectFixture::new();
    let long = "x".repeat(21000);
    fixture.workflow(
        "workflow.yml",
        &formatdoc!(
            r#"
                on: push
                env:
                  LONG: {long}${{{{ github.sha }}}}
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#
        ),
    );
    fixture.manifest(
        "action.yml",
        &formatdoc!(
            r#"
                name: n
                description: d
                runs:
                  using: composite
                  steps:
                    - run: {long}${{{{ github.sha }}}}
                      shell: bash
            "#
        ),
    );
    let findings = findings(&fixture.build(), "expression-syntax");
    let documents: Vec<&str> = texts(&findings)
        .into_iter()
        .map(|(document, _, _)| document)
        .collect();
    similar_asserts::assert_eq!(actual: documents, expected: ["workflow.yml", "action.yml"]);
}

#[test]
fn expression_length_measures_a_job_and_a_step_condition() {
    let conditions_of_length = |length: usize| {
        let literal = "a".repeat(length - "format('')".len());
        formatdoc!(
            r#"
                on: push
                jobs:
                  test:
                    if: format('{literal}')
                    runs-on: ubuntu-latest
                    steps:
                      - if: ${{{{ format('{literal}') }}}}
                        run: echo
            "#
        )
    };
    similar_asserts::assert_eq!(
        actual: [
            length_findings(&conditions_of_length(21000)),
            length_findings(&conditions_of_length(21001)),
        ],
        expected: [
            vec![],
            vec![
                (
                    "expression-exceeds-maximum-length".to_owned(),
                    "the expression is 21001 characters long, and the runner rejects expressions longer than 21000".to_owned(),
                    None
                ),
                (
                    "expression-exceeds-maximum-length".to_owned(),
                    "the expression is 21001 characters long, and the runner rejects expressions longer than 21000".to_owned(),
                    None
                ),
            ],
        ]
    );
}
