use indoc::indoc;

use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::{DiagnosticCode, RuleId};
use actionlint_suppression_policy::{
    ForbiddenRules, ForbiddenSuppressionReporting, GO_CODE_CORRESPONDENCES, RuleCheck,
    SuppressionPermission, SuppressionPolicy, SuppressionSelector, UnresolvedRuleName,
    code_of_any_rule, go_code_correspondence, selector_naming,
    suppression_policy_rule_declarations,
};

use super::{by_directive, messages, outcome, reported, suppressed, triple, workflow_project};

const SECRET_IN_A_SCRIPT: &str = indoc! {r#"
    on: push
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - run: echo ${{ secrets.TOKEN }} # actionlint:ignore secret-interpolation
          - run: echo plain # actionlint:ignore secret-interpolation
          - run: echo ${{ secrets.OTHER }} # ignore secret-interpolation
"#};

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

/// The Go implementation reports a missing or malformed `format()` placeholder as
/// `expression-call/format-placeholder` and an argument that no placeholder reads as
/// `expression-call/unused-format-argument`: kjanat/actionlint commit ab45ed0ea.
#[test]
fn a_directive_naming_a_go_format_code_suppresses_only_the_rust_code_of_that_name() {
    let project = workflow_project(indoc! {r#"
        on: push
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo ${{ format('{1}', 'a') }} # ignore expression-call/format-placeholder
              - run: echo ${{ format('{0}', 'a', 'b') }} # ignore expression-call/format-placeholder
              - run: echo ${{ format('{0}', 'a', 'c') }} # ignore expression-call/unused-format-argument
    "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let rules = ["expression-call"];
    similar_asserts::assert_eq!(
        actual: (
            reported(&project, &outcome, &rules),
            suppressed(&project, &outcome, &rules),
        ),
        expected: (
            vec![triple("expression-call", "unused-format-argument", "'b'")],
            vec![
                by_directive("expression-call", "format-placeholder", "format"),
                by_directive("expression-call", "unused-format-argument", "'c'"),
            ],
        )
    );
}

#[test]
fn a_bare_word_that_names_a_code_selects_that_code_in_any_rule() {
    let project = workflow_project(SECRET_IN_A_SCRIPT);
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let rules = [
        "script-injection",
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
                    "# actionlint:ignore secret-interpolation"
                ),
                triple(
                    "script-injection",
                    "secret-interpolation",
                    "secrets.OTHER"
                ),
            ],
            vec![by_directive(
                "script-injection",
                "secret-interpolation",
                "secrets.TOKEN"
            )],
        )
    );
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["unused-suppression"]),
        expected: [(
            "unused-suppression",
            "suppression of secret-interpolation matches no diagnostic on this line",
            Some("remove it")
        )]
    );
}

#[test]
fn the_suppression_policy_forbids_a_bare_code_of_a_forbidden_rule() {
    let project = workflow_project(SECRET_IN_A_SCRIPT);
    let declarations = builtin_rule_set().unwrap().declarations();
    let policy = SuppressionPolicy {
        permission: SuppressionPermission::Forbidden {
            rules: ForbiddenRules::ListedChecks(
                selector_naming("script-injection", &declarations)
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
                "the suppression policy forbids suppressing secret-interpolation",
                Some("fix the finding instead")
            ),
            (
                "forbidden-suppression",
                "the suppression policy forbids suppressing secret-interpolation",
                Some("fix the finding instead")
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &["script-injection"]),
        expected: [by_directive(
            "script-injection",
            "secret-interpolation",
            "secrets.TOKEN"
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
              - run: echo test # actionlint:ignore emtpy-run
    "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["inline-suppression", "unused-suppression"]),
        expected: [(
            "inline-suppression",
            "suppression names the unknown rule \"emtpy-run\"",
            Some("write \"empty-run\" instead")
        )]
    );
}

#[test]
fn a_bare_word_resolves_to_the_rules_that_declare_it_as_a_code() {
    let declarations = builtin_rule_set().unwrap().declarations();
    similar_asserts::assert_eq!(
        actual: (
            code_of_any_rule("secret-interpolation", &declarations),
            code_of_any_rule("script-injection/secret-interpolation", &declarations),
            code_of_any_rule("no-such-code", &declarations),
            selector_naming("secret-interpolation", &declarations),
        ),
        expected: (
            Some(SuppressionSelector::CodeOfAnyRule {
                code: DiagnosticCode::new("secret-interpolation").unwrap(),
                declaring_rules: vec![RuleId::new("script-injection").unwrap()],
            }),
            None,
            None,
            Err(UnresolvedRuleName::UnknownRule {
                rule: "secret-interpolation".to_owned()
            }),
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

#[test]
fn the_go_code_metadata_parse_covers_every_code_of_a_manifest_that_does_not_load() {
    let covered: Vec<String> = go_code_correspondence("syntax-check", "metadata-parse")
        .map(|correspondence| correspondence.checks)
        .unwrap_or_default()
        .iter()
        .map(|check| check.text())
        .collect();
    similar_asserts::assert_eq!(
        actual: [
            "syntax-check/unterminated-flow-collection",
            "syntax-check/bad-indentation",
            "syntax-check/content-after-document-root",
            "syntax-check/non-specific-tag",
            "syntax-check/wrong-value-shape",
            "syntax-check/duplicate-key",
            "syntax-check/file-dialect-violation",
            "syntax-check/duplicate-anchor",
            "syntax-check/no-yaml-document",
        ]
        .map(|check| covered.iter().any(|covered| covered == check)),
        expected: [true, true, true, true, true, true, true, false, false]
    );
}
