use indoc::indoc;

use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::{DiagnosticCode, RuleId};
use actionlint_suppression_policy::{
    ForbiddenRules, ForbiddenSuppressionReporting, GO_CODE_CORRESPONDENCES, RuleCheck,
    SuppressionPermission, SuppressionPolicy, suppression_policy_rule_declarations,
};

use super::{by_directive, outcome, reported, suppressed, triple, workflow_project};

#[test]
fn a_directive_naming_a_go_rule_and_code_selects_the_checks_the_go_code_covers() {
    let project = workflow_project(indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            defaults: {run: {}} # ignore syntax-check/missing-key
            steps:
              - id: 1st # ignore id/invalid-step-id
                run: echo
    "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let rules = ["empty-defaults", "step-id", "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: (
            reported(&project, &outcome, &rules),
            suppressed(&project, &outcome, &rules),
        ),
        expected: (
            vec![],
            vec![
                by_directive("empty-defaults", "defaults-without-setting", "{run: {}}"),
                by_directive("step-id", "invalid-step-id", "1st"),
            ],
        )
    );
}

#[test]
fn every_go_code_correspondence_names_declared_rules_and_codes_only() {
    let declarations: Vec<_> = builtin_rule_set()
        .unwrap()
        .declarations()
        .into_iter()
        .chain(suppression_policy_rule_declarations().unwrap())
        .collect();
    let undeclared: Vec<String> = GO_CODE_CORRESPONDENCES
        .iter()
        .flat_map(|correspondence| {
            correspondence.checks.iter().filter_map(|check| {
                let named = check.text();
                let (rule, code) = named.split_once('/')?;
                let declared = declarations.iter().any(|declaration| {
                    declaration.id().as_str() == rule
                        && declaration.code_declaration(code).is_some()
                });
                (!declared).then(|| {
                    format!(
                        "{}/{} -> {named}",
                        correspondence.go_rule, correspondence.go_code
                    )
                })
            })
        })
        .collect();
    similar_asserts::assert_eq!(actual: undeclared, expected: Vec::<String>::new());
}

#[test]
fn the_suppression_policy_declares_its_three_rules_with_their_codes() {
    let declared: Vec<(String, Vec<String>)> = suppression_policy_rule_declarations()
        .unwrap()
        .iter()
        .map(|declaration| {
            (
                declaration.id().to_string(),
                declaration
                    .codes()
                    .iter()
                    .map(|declared| declared.code.to_string())
                    .collect(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: declared,
        expected: [
            (
                "inline-suppression".to_owned(),
                vec!["invalid-suppression-directive".to_owned()]
            ),
            (
                "unused-suppression".to_owned(),
                vec![
                    "unused-suppression-selector".to_owned(),
                    "unused-configured-ignore".to_owned()
                ]
            ),
            (
                "forbidden-suppression".to_owned(),
                vec!["forbidden-suppression".to_owned()]
            ),
        ]
    );
}

#[test]
fn a_forbidden_code_forbids_a_selector_of_its_whole_rule_and_leaves_other_codes() {
    let project = workflow_project(indoc! {r#"
        on: push
        jobs:
          my.job: # ignore job-id
            runs-on: ubuntu-latest
            steps:
              - run: echo
          __job: # ignore job-id/reserved-job-id-prefix
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#});
    let policy = SuppressionPolicy {
        permission: SuppressionPermission::Forbidden {
            rules: ForbiddenRules::ListedChecks(vec![RuleCheck::OneCode {
                rule: RuleId::new("job-id").unwrap(),
                code: DiagnosticCode::new("invalid-job-id").unwrap(),
            }]),
            reporting: ForbiddenSuppressionReporting::ReportSuppressionAndKeepFinding,
        },
        ..SuppressionPolicy::default()
    };
    let outcome = outcome(&project, &policy);
    let rules = ["job-id", "forbidden-suppression"];
    similar_asserts::assert_eq!(
        actual: (
            reported(&project, &outcome, &rules),
            suppressed(&project, &outcome, &rules),
        ),
        expected: (
            vec![
                triple("job-id", "invalid-job-id", "my.job"),
                triple("forbidden-suppression", "forbidden-suppression", "# ignore job-id"),
            ],
            vec![by_directive("job-id", "reserved-job-id-prefix", "__job")],
        )
    );
}
