use indoc::indoc;

use actionlint_diagnostic::DiagnosticCode;
use actionlint_diagnostic::RuleId;
use actionlint_rule_analysis::legacy_rule_names::CorrespondingCheck;
use actionlint_rule_analysis::legacy_rule_names::GoCodeCorrespondence;
use actionlint_rule_analysis::legacy_rule_names::GoRuleCorrespondence;
use actionlint_rule_analysis::legacy_rule_names::LegacyRuleNames;
use actionlint_rule_analysis::rule_selectors::RuleCheck;
use actionlint_rule_analysis::rule_selectors::SuppressionSelector;
use actionlint_rule_analysis::rule_selectors::UnresolvedRuleName;
use actionlint_rule_analysis::rule_selectors::closest_rule_name;
use actionlint_rule_analysis::rule_selectors::selector_naming;
use actionlint_rule_analysis::suppression::SuppressionPolicy;

use crate::by_directive;
use crate::messages;
use crate::outcome_with_legacy_rule_names;
use crate::rules_declared_for_these_tests::rules_declared_for_these_tests;
use crate::suppressed;
use crate::workflow_project;

const LEGACY_RULE_NAMES: LegacyRuleNames = LegacyRuleNames {
    go_rules: &[
        GoRuleCorrespondence {
            go_rule: "id",
            checks: &[
                CorrespondingCheck::WholeRule {
                    rule: "job-id-check",
                },
                CorrespondingCheck::OneCode {
                    rule: "step-id-check",
                    code: "unexpected-step-id",
                },
                CorrespondingCheck::OneCode {
                    rule: "step-id-check",
                    code: "undeclared-code",
                },
            ],
        },
        GoRuleCorrespondence {
            go_rule: "expression-check",
            checks: &[CorrespondingCheck::OneCode {
                rule: "action-call-check",
                code: "container-image",
            }],
        },
        GoRuleCorrespondence {
            go_rule: "without-a-rule-here",
            checks: &[CorrespondingCheck::WholeRule {
                rule: "undeclared-rule",
            }],
        },
    ],
    go_codes: &[
        GoCodeCorrespondence {
            go_rule: "id",
            go_code: "invalid-id",
            checks: &[
                CorrespondingCheck::OneCode {
                    rule: "job-id-check",
                    code: "unexpected-job-id",
                },
                CorrespondingCheck::OneCode {
                    rule: "undeclared-rule",
                    code: "unexpected-job-id",
                },
            ],
        },
        GoCodeCorrespondence {
            go_rule: "expression-check",
            go_code: "unknown-property",
            checks: &[
                CorrespondingCheck::OneCode {
                    rule: "action-call-check",
                    code: "local-action",
                },
                CorrespondingCheck::OneCode {
                    rule: "expression-check",
                    code: "unknown-property",
                },
            ],
        },
    ],
};

fn rule(name: &str) -> RuleId {
    RuleId::new(name).unwrap()
}

fn whole_rule(name: &str) -> RuleCheck {
    RuleCheck::WholeRule { rule: rule(name) }
}

fn one_code(rule_name: &str, code: &str) -> RuleCheck {
    RuleCheck::OneCode {
        rule: rule(rule_name),
        code: DiagnosticCode::new(code).unwrap(),
    }
}

fn selector_of(name: &str) -> Result<SuppressionSelector, UnresolvedRuleName> {
    selector_naming(
        name,
        &rules_declared_for_these_tests().declarations(),
        LEGACY_RULE_NAMES,
    )
}

#[test]
fn a_legacy_rule_id_selects_the_rule_of_its_own_name_and_the_declared_checks_it_lists() {
    similar_asserts::assert_eq!(
        actual: ["id", "expression-check", "without-a-rule-here"].map(selector_of),
        expected: [
            Ok(SuppressionSelector::GoRule {
                go_rule: "id".to_owned(),
                checks: vec![
                    whole_rule("job-id-check"),
                    one_code("step-id-check", "unexpected-step-id"),
                ],
            }),
            Ok(SuppressionSelector::GoRule {
                go_rule: "expression-check".to_owned(),
                checks: vec![
                    whole_rule("expression-check"),
                    one_code("action-call-check", "container-image"),
                ],
            }),
            Err(UnresolvedRuleName::UnknownRule {
                rule: "without-a-rule-here".to_owned(),
            }),
        ]
    );
}

#[test]
fn a_legacy_code_selects_the_code_of_its_own_name_and_each_declared_check_it_lists_once() {
    similar_asserts::assert_eq!(
        actual: ["id/invalid-id", "expression-check/unknown-property"].map(selector_of),
        expected: [
            Ok(SuppressionSelector::GoCode {
                go_rule: "id".to_owned(),
                go_code: "invalid-id".to_owned(),
                checks: vec![one_code("job-id-check", "unexpected-job-id")],
            }),
            Ok(SuppressionSelector::GoCode {
                go_rule: "expression-check".to_owned(),
                go_code: "unknown-property".to_owned(),
                checks: vec![
                    one_code("expression-check", "unknown-property"),
                    one_code("action-call-check", "local-action"),
                ],
            }),
        ]
    );
}

#[test]
fn a_code_that_a_legacy_rule_lacks_is_an_unknown_code_of_that_legacy_rule() {
    similar_asserts::assert_eq!(
        actual: selector_of("id/no-such-code"),
        expected: Err(UnresolvedRuleName::UnknownCode {
            rule: rule("id"),
            code: "no-such-code".to_owned(),
        })
    );
}

#[test]
fn the_closest_rule_name_is_a_declared_rule_or_a_legacy_rule_id_that_selects_one() {
    let declarations = rules_declared_for_these_tests().declarations();
    similar_asserts::assert_eq!(
        actual: ["idd", "step-id-chek", "without-a-rule-her"]
            .map(|name| closest_rule_name(name, &declarations, LEGACY_RULE_NAMES)),
        expected: [Some(rule("id")), Some(rule("step-id-check")), None]
    );
}

#[test]
fn a_directive_resolves_and_suggests_legacy_rule_ids() {
    let project = workflow_project(indoc! {r#"
        on: push
        jobs:
          my.job: # ignore id
            runs-on: ubuntu-latest
            steps:
              - id: 1st # actionlint:ignore id/invalid-id
                run: echo
          other: # actionlint:ignore idd
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#});
    let outcome =
        outcome_with_legacy_rule_names(&project, LEGACY_RULE_NAMES, &SuppressionPolicy::default());
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &["job-id-check", "step-id-check"]),
        expected: [by_directive("job-id-check", "unexpected-job-id", "my.job")]
    );
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["inline-suppression", "unused-suppression"]),
        expected: [
            (
                "unused-suppression",
                "suppression of id/invalid-id matches no diagnostic on this line",
                None
            ),
            (
                "inline-suppression",
                "\"idd\" should be \"id\"",
                None
            ),
        ]
    );
}
