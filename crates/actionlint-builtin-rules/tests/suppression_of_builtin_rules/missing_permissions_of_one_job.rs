use actionlint_builtin_rules::builtin_rule_set;
use actionlint_builtin_rules::go_rule_names::GO_RULE_NAMES;
use actionlint_project_model::DocumentRole;
use actionlint_project_model::ProjectBuilder;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::suppression::ConfiguredIgnore;
use actionlint_rule_analysis::suppression::IgnoreLocation;
use actionlint_rule_analysis::suppression::SuppressionPolicy;
use actionlint_rule_analysis::suppression::apply_policy;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::formatdoc;

use super::finding;
use super::ignore;
use super::of_rules;
use super::whole;

/// The reported texts with their help texts, and the suppressed texts.
fn findings_with_suppressed_jobs(
    comment_of_the_first_job: &str,
    comment_of_the_second_job: &str,
    configured_ignores: Vec<ConfiguredIgnore>,
) -> (Vec<(String, String)>, Vec<String>) {
    let mut builder = ProjectBuilder::new();
    builder
        .add_document(
            ".github/workflows/ci.yml",
            formatdoc! {"
                on: push
                jobs:
                  first:{comment_of_the_first_job}
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/setup-node@v7
                  second:{comment_of_the_second_job}
                    runs-on: ubuntu-latest
                    steps:
                      - uses: actions/checkout@v7
            "},
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let project = builder.build();
    let rules = builtin_rule_set().unwrap();
    let analysis = analyze(&project, &rules);
    let outcome = apply_policy(
        &project,
        &rules.declarations(),
        GO_RULE_NAMES,
        analysis.diagnostics,
        &analysis.completeness,
        &SuppressionPolicy {
            configured_ignores,
            ..SuppressionPolicy::default()
        },
    )
    .unwrap();
    let selected = ["missing-permissions", "unused-suppression"];
    let reported = of_rules(&outcome.diagnostics, &selected)
        .map(|diagnostic| {
            (
                finding(&project, diagnostic).2,
                diagnostic.help().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    let suppressed = of_rules(
        outcome
            .suppressed
            .iter()
            .map(|suppressed| &suppressed.diagnostic),
        &selected,
    )
    .map(|diagnostic| finding(&project, diagnostic).2)
    .collect();
    (reported, suppressed)
}

#[test]
fn a_suppressed_job_leaves_a_finding_on_each_other_job() {
    let directive = " # actionlint:ignore missing-permissions";
    let second = (
        "second".to_owned(),
        "add permissions: {contents: read} to this job or the workflow".to_owned(),
    );
    similar_asserts::assert_eq!(
        actual: findings_with_suppressed_jobs("", "", vec![]),
        expected: (
            vec![(
                "jobs".to_owned(),
                "add permissions: {} to the workflow and permissions: {contents: read} to job \"second\"".to_owned(),
            )],
            vec![],
        )
    );
    similar_asserts::assert_eq!(
        actual: findings_with_suppressed_jobs(directive, "", vec![]),
        expected: (vec![second.clone()], vec!["first".to_owned()])
    );
    similar_asserts::assert_eq!(
        actual: findings_with_suppressed_jobs(directive, directive, vec![]),
        expected: (vec![], vec!["first".to_owned(), "second".to_owned()])
    );
    similar_asserts::assert_eq!(
        actual: findings_with_suppressed_jobs(
            "",
            "",
            vec![ignore(
                whole("missing-permissions"),
                IgnoreLocation::new(None, Some("first"), None, None).unwrap(),
            )]
        ),
        expected: (vec![second], vec!["first".to_owned()])
    );
}
