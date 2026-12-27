use actionlint_project_model::DocumentRole;
use actionlint_project_model::Project;
use actionlint_project_model::ProjectBuilder;
use actionlint_project_model::UsesResolution;
use actionlint_project_model::UsesSiteId;
use actionlint_rule_analysis::legacy_rule_names::LegacyRuleNames;
use actionlint_rule_analysis::project_analysis::analyze;
use actionlint_rule_analysis::rule_enablement::RuleEnablement;
use actionlint_rule_analysis::suppression::IgnoreLocation;
use actionlint_rule_analysis::suppression::PolicyOutcome;
use actionlint_rule_analysis::suppression::SuppressionPolicy;
use actionlint_rule_analysis::suppression::apply_policy_counting_findings_withheld_from_the_report;
use actionlint_workflow_documents::model::DocumentKind;
use indoc::indoc;

use crate::ignore;
use crate::reported;
use crate::rules_declared_for_these_tests::rules_declared_for_these_tests;
use crate::suppressed;
use crate::triple;
use crate::whole;

const CALLER: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      call:
        uses: ./.github/workflows/called.yml
"#};

fn project_with_a_workflow_reached_only_through_a_call(called_text: &str) -> Project {
    let mut builder = ProjectBuilder::new();
    let caller = builder
        .add_document(
            ".github/workflows/ci.yml",
            CALLER,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let called = builder
        .add_document(
            ".github/workflows/called.yml",
            called_text,
            DocumentKind::Workflow,
            DocumentRole::WorkflowInWorkflowsDirectory,
        )
        .unwrap();
    let calls: Vec<UsesSiteId> = builder
        .uses_sites()
        .into_iter()
        .filter(|site| site.id.document == caller)
        .map(|site| site.id)
        .collect();
    for call in calls {
        builder
            .resolve_uses(call, UsesResolution::ReusableWorkflow(called))
            .unwrap();
    }
    builder.record_document_reached_only_through_calls(called);
    builder.build()
}

fn outcome_of_the_check_of_the_caller(
    project: &Project,
    policy: &SuppressionPolicy,
) -> PolicyOutcome {
    let rules = rules_declared_for_these_tests();
    let analysis = analyze(project, &rules);
    apply_policy_counting_findings_withheld_from_the_report(
        project,
        &rules.declarations(),
        LegacyRuleNames::default(),
        analysis.diagnostics,
        analysis.findings_withheld_until_the_called_workflow_is_checked,
        &analysis.completeness,
        policy,
    )
    .unwrap()
}

const RULES: [&str; 2] = ["expression-check", "unused-suppression"];

#[test]
fn a_directive_in_a_workflow_reached_only_through_a_call_that_its_own_check_uses_is_not_reported() {
    let project = project_with_a_workflow_reached_only_through_a_call(indoc! {r#"
        on: workflow_call
        permissions: {}
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo ${{ github.nope }} # actionlint-ignore expression-check -- test
    "#});
    let outcome = outcome_of_the_check_of_the_caller(&project, &SuppressionPolicy::default());
    similar_asserts::assert_eq!(actual: reported(&project, &outcome, &RULES), expected: []);
    similar_asserts::assert_eq!(actual: suppressed(&project, &outcome, &RULES), expected: []);
}

#[test]
fn an_unused_directive_in_a_workflow_reached_only_through_a_call_is_left_to_the_check_of_that_file()
{
    let project = project_with_a_workflow_reached_only_through_a_call(indoc! {r#"
        on: workflow_call
        permissions: {}
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo # actionlint-ignore expression-check -- test
    "#});
    let outcome = outcome_of_the_check_of_the_caller(&project, &SuppressionPolicy::default());
    similar_asserts::assert_eq!(actual: reported(&project, &outcome, &RULES), expected: []);
}

#[test]
fn a_configured_ignore_that_selects_only_a_withheld_finding_of_a_called_workflow_is_used() {
    let project = project_with_a_workflow_reached_only_through_a_call(indoc! {r#"
        on: workflow_call
        permissions: {}
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo ${{ github.nope }}
    "#});
    let policy = SuppressionPolicy {
        configured_ignores: vec![ignore(
            whole("expression-check"),
            IgnoreLocation::new(Some(".github/workflows/called.yml"), None, None, None).unwrap(),
        )],
        enablement: RuleEnablement::defaults_declared_by(
            &rules_declared_for_these_tests().declarations(),
        ),
        ..SuppressionPolicy::default()
    };
    let outcome = outcome_of_the_check_of_the_caller(&project, &policy);
    similar_asserts::assert_eq!(actual: reported(&project, &outcome, &RULES), expected: []);
    similar_asserts::assert_eq!(actual: suppressed(&project, &outcome, &RULES), expected: []);
}

#[test]
fn an_unused_configured_ignore_beside_a_called_workflow_is_still_reported() {
    let project = project_with_a_workflow_reached_only_through_a_call(indoc! {r#"
        on: workflow_call
        permissions: {}
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#});
    let policy = SuppressionPolicy {
        configured_ignores: vec![ignore(
            whole("expression-check"),
            IgnoreLocation::new(Some(".github/workflows/called.yml"), None, None, None).unwrap(),
        )],
        enablement: RuleEnablement::defaults_declared_by(
            &rules_declared_for_these_tests().declarations(),
        ),
        ..SuppressionPolicy::default()
    };
    let outcome = outcome_of_the_check_of_the_caller(&project, &policy);
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &RULES),
        expected: [triple("unused-suppression", "unused-configured-ignore", "on")]
    );
}
