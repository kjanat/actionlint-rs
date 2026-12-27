use actionlint_linter::analysis::analyze;
use actionlint_linter::enablement::RuleEnablement;
use actionlint_linter::legacy_names::LegacyRuleNames;
use actionlint_linter::suppression::IgnoreLocation;
use actionlint_linter::suppression::PolicyOutcome;
use actionlint_linter::suppression::SuppressionPolicy;
use actionlint_linter::suppression::apply_policy_counting_withheld_findings;
use actionlint_semantic::DocumentRole;
use actionlint_semantic::Project;
use actionlint_semantic::ProjectBuilder;
use actionlint_semantic::UsesResolution;
use actionlint_semantic::UsesSiteId;
use actionlint_workflow::model::DocumentKind;
use indoc::indoc;

use crate::findings_of;
use crate::ignore;
use crate::suppressions_of;
use crate::test_rules::test_rule_set;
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
    let rules = test_rule_set();
    let analysis = analyze(project, &rules);
    apply_policy_counting_withheld_findings(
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
    similar_asserts::assert_eq!(actual: findings_of(&project, &outcome, &RULES), expected: []);
    similar_asserts::assert_eq!(actual: suppressions_of(&project, &outcome, &RULES), expected: []);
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
    similar_asserts::assert_eq!(actual: findings_of(&project, &outcome, &RULES), expected: []);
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
        enablement: RuleEnablement::declaration_defaults(&test_rule_set().declarations()),
        ..SuppressionPolicy::default()
    };
    let outcome = outcome_of_the_check_of_the_caller(&project, &policy);
    similar_asserts::assert_eq!(actual: findings_of(&project, &outcome, &RULES), expected: []);
    similar_asserts::assert_eq!(actual: suppressions_of(&project, &outcome, &RULES), expected: []);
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
        enablement: RuleEnablement::declaration_defaults(&test_rule_set().declarations()),
        ..SuppressionPolicy::default()
    };
    let outcome = outcome_of_the_check_of_the_caller(&project, &policy);
    similar_asserts::assert_eq!(
        actual: findings_of(&project, &outcome, &RULES),
        expected: [triple("unused-suppression", "unused-configured-ignore", "on")]
    );
}
