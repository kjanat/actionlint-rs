use crate::common::{Finding, manifest_findings, workflow_findings};
use actionlint_project_model::DocumentKind;
use indoc::indoc;

const RULE: &str = "syntax-check";

fn codes_and_texts(findings: &[Finding]) -> Vec<(&str, &str)> {
    findings
        .iter()
        .map(|finding| (finding.code.as_str(), finding.text.as_str()))
        .collect()
}

#[test]
fn lowering_problems_become_diagnostics_at_their_span() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            nmae: ci
            jobs:
              test:
                runs-on: ubuntu-latest
                timeout-minutes: [1]
                steps:
                  - run: echo
                    uses: actions/checkout@v4
                  - shell: bash
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&findings),
        expected: [
            ("unknown-key", "nmae"),
            ("wrong-value-shape", "[1]"),
            (
                "ambiguous-step-kind",
                "run: echo\n        uses: actions/checkout@v4"
            ),
            ("missing-one-of-keys", "shell: bash"),
        ]
    );
}

#[test]
fn template_problems_become_diagnostics_at_their_span() {
    let findings = workflow_findings(
        indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo ${{ github.sha
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&findings),
        expected: [("invalid-template", "${{ github.sha")]
    );
}

#[test]
fn yaml_syntax_problems_become_diagnostics_at_their_span() {
    let findings = workflow_findings("on: [push\n", RULE);
    similar_asserts::assert_eq!(
        actual: findings
            .iter()
            .filter(|finding| finding.code == "unterminated-flow-collection")
            .map(|finding| {
                (
                    finding.code.as_str(),
                    finding.text.as_str(),
                    finding.message.as_str(),
                )
            })
            .collect::<Vec<_>>(),
        expected: [(
            "unterminated-flow-collection",
            "[",
            "flow collection is never closed"
        )]
    );
}

#[test]
fn yaml_syntax_problems_are_reported_by_their_github_verdict_in_each_document_kind() {
    let workflow = |env: &str| {
        indoc::formatdoc! {r#"
            on: push
            env:
              {env}
        "#}
    };
    let manifest = |branding: &str| {
        indoc::formatdoc! {r#"
            name: n
            description: d
            runs:
              using: node24
              main: index.js
            branding:
              {branding}
        "#}
    };
    let verdict_codes = [
        "colon-inside-flow-plain-scalar",
        "non-specific-tag",
        "comment-without-preceding-whitespace",
    ];
    let reported = |findings: Vec<Finding>| {
        findings
            .into_iter()
            .map(|finding| finding.code)
            .filter(|code| verdict_codes.contains(&code.as_str()))
            .collect::<Vec<_>>()
    };
    let cases = [
        (DocumentKind::Workflow, "a: { b: c:d }", vec![]),
        (DocumentKind::Workflow, "e: ! f", vec![]),
        (DocumentKind::Workflow, "a: 'b'#c", vec![]),
        (
            DocumentKind::ActionManifest,
            "a: { b: c:d }",
            vec!["colon-inside-flow-plain-scalar"],
        ),
        (
            DocumentKind::ActionManifest,
            "e: ! f",
            vec!["non-specific-tag"],
        ),
        (DocumentKind::ActionManifest, "a: 'b'#c", vec![]),
    ];
    similar_asserts::assert_eq!(
        actual: cases
            .iter()
            .map(|(document, entry, _)| {
                let findings = match document {
                    DocumentKind::Workflow => workflow_findings(&workflow(entry), RULE),
                    DocumentKind::ActionManifest => manifest_findings(&manifest(entry), RULE),
                };
                (*document, *entry, reported(findings))
            })
            .collect::<Vec<_>>(),
        expected: cases
            .iter()
            .map(|(document, entry, codes)| {
                (
                    *document,
                    *entry,
                    codes.iter().map(|code| (*code).to_owned()).collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_file_without_a_yaml_document_is_rejected_as_a_workflow_and_fails_the_step_as_an_action_manifest()
 {
    let workflow_rejected = (
        "no-yaml-document".to_owned(),
        "the workflow file holds no YAML document, and GitHub rejects the workflow file".to_owned(),
        Some("add the keys on and jobs, or delete the file".to_owned()),
    );
    let manifest_failing_its_step = (
        "no-yaml-document-in-action-manifest".to_owned(),
        "the action manifest holds no YAML document, and the runner fails the step that uses the action"
            .to_owned(),
        Some("add the keys name, description and runs, or delete the file".to_owned()),
    );
    let control = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          probe:
            runs-on: ubuntu-slim
            steps:
              - run: echo push-reached-workflows
    "#};
    let cases = [
        (DocumentKind::Workflow, "", vec![workflow_rejected.clone()]),
        (
            DocumentKind::Workflow,
            "# probe workflow file with only a comment\n",
            vec![workflow_rejected],
        ),
        (DocumentKind::Workflow, control, vec![]),
        (
            DocumentKind::ActionManifest,
            "",
            vec![manifest_failing_its_step.clone()],
        ),
        (
            DocumentKind::ActionManifest,
            "# only a comment\n",
            vec![manifest_failing_its_step],
        ),
    ];
    let reported = |document: DocumentKind, input: &str| {
        let findings = match document {
            DocumentKind::Workflow => workflow_findings(input, RULE),
            DocumentKind::ActionManifest => manifest_findings(input, RULE),
        };
        findings
            .into_iter()
            .map(|finding| (finding.code, finding.message, finding.help))
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: cases
            .iter()
            .map(|(document, input, _)| (*document, *input, reported(*document, input)))
            .collect::<Vec<_>>(),
        expected: cases
            .iter()
            .map(|(document, input, expected)| (*document, *input, expected.clone()))
            .collect::<Vec<_>>(),
    );
}
