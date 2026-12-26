use indoc::indoc;

use actionlint_diagnostic::DiagnosticCode;
use actionlint_diagnostic::RuleId;
use actionlint_rule_analysis::legacy_rule_names::LegacyRuleNames;
use actionlint_rule_analysis::rule_selectors::RuleCheck;
use actionlint_rule_analysis::rule_selectors::SuppressionSelector;
use actionlint_rule_analysis::rule_selectors::UnresolvedRuleName;
use actionlint_rule_analysis::rule_selectors::code_of_any_rule;
use actionlint_rule_analysis::rule_selectors::selector_naming;
use actionlint_rule_analysis::suppression::ForbiddenRules;
use actionlint_rule_analysis::suppression::ForbiddenSuppressionReporting;
use actionlint_rule_analysis::suppression::SuppressionPermission;
use actionlint_rule_analysis::suppression::SuppressionPolicy;

use crate::by_directive;
use crate::messages;
use crate::outcome;
use crate::reported;
use crate::rules_declared_for_these_tests::rules_declared_for_these_tests;
use crate::suppressed;
use crate::triple;
use crate::workflow_project;

const UNKNOWN_PROPERTY_IN_A_SCRIPT: &str = indoc! {r#"
    on: push
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - run: echo ${{ github.nope }} # actionlint:ignore unknown-property
          - run: echo plain # actionlint:ignore unknown-property
          - run: echo ${{ github.nope.other }} # ignore unknown-property
"#};

#[test]
fn a_bare_word_that_names_a_code_selects_that_code_in_any_rule() {
    let project = workflow_project(UNKNOWN_PROPERTY_IN_A_SCRIPT);
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let rules = [
        "expression-check",
        "unused-suppression",
        "inline-suppression",
    ];
    similar_asserts::assert_eq!(
        actual: (
            reported(&project, &outcome, &rules),
            suppressed(&project, &outcome, &rules),
        ),
        expected: (
            vec![
                triple(
                    "unused-suppression",
                    "unused-suppression-selector",
                    "# actionlint:ignore unknown-property"
                ),
                triple(
                    "expression-check",
                    "unknown-property",
                    "${{ github.nope.other }}"
                ),
            ],
            vec![by_directive(
                "expression-check",
                "unknown-property",
                "${{ github.nope }}"
            )],
        )
    );
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["unused-suppression"]),
        expected: [(
            "unused-suppression",
            "suppression of unknown-property matches no diagnostic on this line",
            None
        )]
    );
}

#[test]
fn the_suppression_policy_forbids_a_bare_code_of_a_forbidden_rule() {
    let project = workflow_project(UNKNOWN_PROPERTY_IN_A_SCRIPT);
    let declarations = rules_declared_for_these_tests().declarations();
    let policy = SuppressionPolicy {
        permission: SuppressionPermission::Forbidden {
            rules: ForbiddenRules::ListedChecks(
                selector_naming(
                    "expression-check",
                    &declarations,
                    LegacyRuleNames::default(),
                )
                .unwrap()
                .checks(),
            ),
            reporting: ForbiddenSuppressionReporting::ReportSuppressionAndSuppressFinding,
        },
        ..SuppressionPolicy::default()
    };
    let outcome = outcome(&project, &policy);
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["forbidden-suppression"]),
        expected: [
            (
                "forbidden-suppression",
                "the suppression policy forbids suppressing unknown-property",
                None
            ),
            (
                "forbidden-suppression",
                "the suppression policy forbids suppressing unknown-property",
                None
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &["expression-check"]),
        expected: [by_directive(
            "expression-check",
            "unknown-property",
            "${{ github.nope }}"
        )]
    );
}

#[test]
fn a_word_that_names_neither_a_rule_nor_a_code_stays_an_unknown_rule() {
    let project = workflow_project(indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo test # actionlint:ignore jbo-id-check
    "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["inline-suppression", "unused-suppression"]),
        expected: [(
            "inline-suppression",
            "\"jbo-id-check\" should be \"job-id-check\"",
            None
        )]
    );
}

#[test]
fn a_bare_word_resolves_to_the_rules_that_declare_it_as_a_code() {
    let declarations = rules_declared_for_these_tests().declarations();
    similar_asserts::assert_eq!(
        actual: (
            code_of_any_rule("unknown-property", &declarations),
            code_of_any_rule("expression-check/unknown-property", &declarations),
            code_of_any_rule("no-such-code", &declarations),
            selector_naming("unknown-property", &declarations, LegacyRuleNames::default()),
        ),
        expected: (
            Some(SuppressionSelector::CodeOfAnyRule {
                code: DiagnosticCode::new("unknown-property").unwrap(),
                declaring_rules: vec![RuleId::new("expression-check").unwrap()],
            }),
            None,
            None,
            Err(UnresolvedRuleName::UnknownRule {
                rule: "unknown-property".to_owned()
            }),
        )
    );
}

#[test]
fn a_forbidden_code_forbids_a_selector_of_its_whole_rule_and_leaves_other_codes() {
    let project = workflow_project(indoc! {r#"
        on: push
        jobs:
          my.job: # ignore job-id-check
            runs-on: ubuntu-latest
            steps:
              - run: echo
          __job: # ignore job-id-check/reserved-job-id
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#});
    let policy = SuppressionPolicy {
        permission: SuppressionPermission::Forbidden {
            rules: ForbiddenRules::ListedChecks(vec![RuleCheck::OneCode {
                rule: RuleId::new("job-id-check").unwrap(),
                code: DiagnosticCode::new("unexpected-job-id").unwrap(),
            }]),
            reporting: ForbiddenSuppressionReporting::ReportSuppressionAndKeepFinding,
        },
        ..SuppressionPolicy::default()
    };
    let outcome = outcome(&project, &policy);
    let rules = ["job-id-check", "forbidden-suppression"];
    similar_asserts::assert_eq!(
        actual: (
            reported(&project, &outcome, &rules),
            suppressed(&project, &outcome, &rules),
        ),
        expected: (
            vec![
                triple("job-id-check", "unexpected-job-id", "my.job"),
                triple("forbidden-suppression", "forbidden-suppression", "# ignore job-id-check"),
            ],
            vec![by_directive("job-id-check", "reserved-job-id", "__job")],
        )
    );
}
