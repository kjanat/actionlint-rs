use crate::common::{Finding, manifest_findings, texts, workflow_findings};

const RULE: &str = "syntax-check";

#[test]
fn lowering_problems_become_diagnostics_with_rule_messages() {
    let findings = workflow_findings(
        "on: push\nnmae: ci\njobs:\n  test:\n    runs-on: ubuntu-latest\n    timeout-minutes: [1]\n    steps:\n      - run: echo\n        uses: actions/checkout@v4\n      - shell: bash\n",
        RULE,
    );
    let found: Vec<(&str, &str)> = findings
        .iter()
        .map(|finding| (finding.code.as_str(), finding.message.as_str()))
        .collect();
    assert_eq!(
        found,
        [
            (
                "unknown-key",
                "key \"nmae\" is unknown in the workflow; valid keys are \"on\", \"name\", \"description\", \"run-name\", \"defaults\", \"env\", \"permissions\", \"concurrency\", \"jobs\", \"cache-mode\""
            ),
            (
                "wrong-value-shape",
                "value is a sequence; expected a number"
            ),
            (
                "ambiguous-step-kind",
                "step has the keys \"run\", \"uses\", and a step takes exactly one of them"
            ),
            (
                "missing-one-of-keys",
                "A step needs one of the keys \"run\", \"uses\", \"wait\", \"wait-all\", \"cancel\", \"parallel\""
            ),
        ]
    );
}

#[test]
fn template_problems_become_diagnostics() {
    let findings = workflow_findings(
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ${{ github.sha\n",
        RULE,
    );
    assert!(
        texts(&findings)
            .iter()
            .any(|(_, code, _)| *code == "invalid-template"),
        "{findings:#?}"
    );
    assert!(
        findings.iter().any(
            |finding| finding.message == "expression opened with \"${{\" has no closing \"}}\""
        )
    );
}

#[test]
fn action_manifests_reject_anchors() {
    let findings = manifest_findings(
        "name: &name n\ndescription: *name\nruns:\n  using: node24\n  main: index.js\n",
        RULE,
    );
    let found: Vec<(&str, &str)> = findings
        .iter()
        .map(|finding| (finding.code.as_str(), finding.message.as_str()))
        .collect();
    assert!(
        found.contains(&(
            "file-dialect-violation",
            "GitHub Actions rejects YAML anchors in an action manifest"
        )),
        "{found:#?}"
    );
    assert!(
        found.contains(&(
            "file-dialect-violation",
            "GitHub Actions rejects YAML aliases in an action manifest"
        )),
        "{found:#?}"
    );
}

#[test]
fn uses_and_filter_problems_become_diagnostics() {
    let findings = workflow_findings(
        "on:\n  push:\n    branches: ['']\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout\n",
        RULE,
    );
    let codes: Vec<&str> = findings
        .iter()
        .map(|finding| finding.code.as_str())
        .collect();
    assert!(codes.contains(&"invalid-uses-reference"), "{findings:#?}");
    assert!(
        findings
            .iter()
            .any(|finding| finding.message == "repository reference has no @ref"),
        "{findings:#?}"
    );
}

fn codes_of(findings: &[Finding]) -> Vec<&str> {
    findings
        .iter()
        .map(|finding| finding.code.as_str())
        .collect()
}

#[test]
fn yaml_syntax_problems_become_diagnostics_at_their_span() {
    let findings = workflow_findings("on: [push\n", RULE);
    let unterminated: Vec<_> = findings
        .iter()
        .filter(|finding| finding.code == "unterminated-flow-collection")
        .collect();
    assert_eq!(unterminated.len(), 1, "{findings:#?}");
    assert_eq!(unterminated[0].text, "[");
    assert_eq!(unterminated[0].message, "flow collection is never closed");
}

#[test]
fn runner_only_yaml_rejections_are_reported_in_action_manifests_alone() {
    let workflow_text = "on: push\nenv:\n  a: { b: c:d }\n  e: ! f\n";
    let manifest_text = "name: n\ndescription: d\nruns:\n  using: node24\n  main: index.js\nbranding:\n  a: { b: c:d }\n  e: ! f\n";
    let in_workflow = workflow_findings(workflow_text, RULE);
    assert!(
        !codes_of(&in_workflow).contains(&"colon-inside-flow-plain-scalar"),
        "{in_workflow:#?}"
    );
    assert!(
        !codes_of(&in_workflow).contains(&"non-specific-tag"),
        "{in_workflow:#?}"
    );
    let in_manifest = manifest_findings(manifest_text, RULE);
    assert!(
        codes_of(&in_manifest).contains(&"colon-inside-flow-plain-scalar"),
        "{in_manifest:#?}"
    );
    assert!(
        codes_of(&in_manifest).contains(&"non-specific-tag"),
        "{in_manifest:#?}"
    );
}

#[test]
fn yaml_that_github_accepts_against_the_specification_is_not_reported() {
    let workflow_text = "on: push\nenv:\n  a: 'b'#c\n";
    let manifest_text = "name: n\ndescription: d\nruns:\n  using: node24\n  main: index.js\nbranding:\n  a: 'b'#c\n";
    for findings in [
        workflow_findings(workflow_text, RULE),
        manifest_findings(manifest_text, RULE),
    ] {
        assert!(
            !codes_of(&findings).contains(&"comment-without-preceding-whitespace"),
            "{findings:#?}"
        );
    }
}

#[test]
fn anchor_problems_that_github_accepts_are_still_reported() {
    let findings = workflow_findings("on: push\nenv:\n  a: &x 1\n  b: &x 2\n  c: *x\n", RULE);
    let codes = codes_of(&findings);
    assert!(codes.contains(&"duplicate-anchor"), "{findings:#?}");
    assert!(codes.contains(&"unused-anchor"), "{findings:#?}");
}

#[test]
fn syntax_check_warns_about_later_workflow_documents_and_rejects_them_in_an_action_manifest() {
    let body = "on: push\npermissions: {}\njobs:\n  check:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo ok\n";
    let later_documents = |findings: Vec<Finding>| {
        findings
            .into_iter()
            .filter(|finding| finding.code.ends_with("-yaml-document"))
            .map(|finding| (finding.code, finding.text))
            .collect::<Vec<_>>()
    };
    let ignored = |text: &str| ("ignored-yaml-document".to_owned(), text.to_owned());
    for source in [
        body.to_owned(),
        format!("---\n{body}"),
        format!("{body}...\n"),
    ] {
        assert_eq!(
            later_documents(workflow_findings(&source, RULE)),
            [],
            "{source}"
        );
    }
    let findings = workflow_findings(&format!("{body}---\nfoo: bar\n"), RULE);
    assert_eq!(
        findings[0].message,
        "another YAML document starts here, and GitHub Actions reads the first document of a workflow file and ignores the later ones; remove this document or move it to its own file"
    );
    assert_eq!(later_documents(findings), [ignored("---")]);
    assert_eq!(
        later_documents(workflow_findings(
            &format!("{body}---\nfoo: bar\n---\n...\nbaz: 1\n"),
            RULE
        )),
        [ignored("---"), ignored("---"), ignored("")]
    );
    let findings = manifest_findings(
        "name: n\ndescription: d\nruns:\n  using: composite\n  steps: []\n---\nname: other\n",
        RULE,
    );
    assert_eq!(
        texts(&findings),
        [("action.yml", "additional-yaml-document", "---")]
    );
    assert_eq!(
        findings[0].message,
        "another YAML document starts here, and the runner rejects an action manifest with more than one document; remove this document or move it to its own file"
    );
}
