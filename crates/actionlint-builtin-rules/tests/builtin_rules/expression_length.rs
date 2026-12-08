use crate::common::{ProjectFixture, findings, texts, workflow_findings};

fn length_findings(text: &str) -> Vec<(String, String)> {
    workflow_findings(text, "expression-syntax")
        .into_iter()
        .map(|finding| (finding.code, finding.message))
        .collect()
}

fn run_with_prefix(prefix_length: usize) -> String {
    format!(
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: \"#{}${{{{ github.sha }}}}\"\n",
        "x".repeat(prefix_length - 1)
    )
}

#[test]
fn expression_length_rejects_the_language_service_fixture() {
    let workflow = include_str!("testdata/expression_length/errors-step-run-exceeds-length.yml")
        .split("\n---\n")
        .nth(1)
        .unwrap();
    let findings = length_findings(workflow);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert_eq!(findings[0].0, "expression-exceeds-maximum-length");
}

#[test]
fn expression_length_measures_the_format_call_of_interpolated_text() {
    assert_eq!(length_findings(&run_with_prefix(20975)), []);
    assert_eq!(
        length_findings(&run_with_prefix(20976)),
        [(
            "expression-exceeds-maximum-length".to_owned(),
            "the runner turns this text into a format() expression of 21001 characters, and it rejects expressions longer than 21000; move the text into a file or an environment variable".to_owned()
        )]
    );
    let quotes_and_braces = format!(
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: \"#{}${{{{ github.sha }}}}\"\n",
        "'{".repeat(5244)
    );
    assert_eq!(length_findings(&quotes_and_braces).len(), 1);
}

#[test]
fn expression_length_measures_a_whole_value_expression() {
    let at_limit = format!(
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: ${{{{ format('{}') }}}}\n",
        "a".repeat(20990)
    );
    assert_eq!(length_findings(&at_limit), []);
    let over_limit = at_limit.replace("aaaa'", "aaaaa'");
    assert_eq!(
        length_findings(&over_limit),
        [(
            "expression-exceeds-maximum-length".to_owned(),
            "the expression is 21001 characters long, and the runner rejects expressions longer than 21000".to_owned()
        )]
    );
}

#[test]
fn expression_length_reports_workflow_and_manifest_expressions() {
    let mut fixture = ProjectFixture::new();
    let long = "x".repeat(21000);
    fixture.workflow(
        "workflow.yml",
        &format!(
            "on: push\nenv:\n  LONG: {long}${{{{ github.sha }}}}\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo\n"
        ),
    );
    fixture.manifest(
        "action.yml",
        &format!(
            "name: n\ndescription: d\nruns:\n  using: composite\n  steps:\n    - run: {long}${{{{ github.sha }}}}\n      shell: bash\n"
        ),
    );
    let findings = findings(&fixture.build(), "expression-syntax");
    let documents: Vec<&str> = texts(&findings)
        .into_iter()
        .map(|(document, _, _)| document)
        .collect();
    assert_eq!(documents, ["workflow.yml", "action.yml"]);
}
