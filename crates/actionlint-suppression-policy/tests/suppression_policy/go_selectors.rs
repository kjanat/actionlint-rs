use indoc::{formatdoc, indoc};

use actionlint_builtin_rules::builtin_rule_set;
use actionlint_diagnostic::{DiagnosticCode, RuleId, RuleNamespace, Severity};
use actionlint_project_model::Project;
use actionlint_rule_api::{DeclaredCode, RuleDeclaration};
use actionlint_suppression_policy::{
    ForbiddenRules, ForbiddenSuppressionReporting, GO_CODE_CORRESPONDENCES,
    GO_RULE_CORRESPONDENCES, IgnoreLocation, PolicyOutcome, RuleCheck, SuppressionPermission,
    SuppressionPolicy, SuppressionSelector, UnresolvedRuleName, UnusedConfiguredIgnoreReporting,
    code_of_any_rule, go_code_correspondence, go_rule_correspondence, go_rule_ids_selecting,
    go_rule_selector, selector_naming, suppression_policy_rule_declarations,
};

use super::{
    CLEAN_JOB, by_configured_ignore, by_directive, ignore, manifest_project, messages,
    outcome_of_rules, reported, suppressed, triple, workflow_project,
};

fn outcome(project: &Project, policy: &SuppressionPolicy) -> PolicyOutcome {
    outcome_of_rules(project, &builtin_rule_set().unwrap(), policy)
}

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

#[test]
fn a_directive_naming_the_go_rule_id_selects_the_corresponding_rules() {
    let project = workflow_project(indoc! {r#"
            on: push
            jobs:
              my.job: # actionlint:ignore id
                runs-on: ubuntu-latest
                steps:
                  - id: 1st # ignore id
                    run: echo "${{ github }}" # ignore expression
                  - uses: actions/checkout # ignore[invalid-action-reference]
                  - uses: ./local
                    with:
                      a: ${{ github.event }}
                container:
                  image: node
                  credentials: ${{ 'text' }} # ignore expression
              other: # ignore id
                runs-on: ubuntu-latest
                steps:
                  - run: echo # ignore invalid-action-reference
        "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let rules = [
        "job-id",
        "step-id",
        "object-rendered-as-text",
        "syntax-check",
        "uses-reference",
        "unused-suppression",
    ];
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &rules),
        expected: [
            by_directive("job-id", "invalid-job-id", "my.job"),
            by_directive("step-id", "invalid-step-id", "1st"),
            by_directive(
                "object-rendered-as-text",
                "object-or-array-in-text",
                "${{ github }}"
            ),
            by_directive("syntax-check", "invalid-uses-reference", "actions/checkout"),
            by_directive("syntax-check", "wrong-value-shape", "${{ 'text' }}"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &rules),
        expected: [
            triple(
                "unused-suppression",
                "unused-suppression-selector",
                "# ignore id"
            ),
            triple(
                "unused-suppression",
                "unused-suppression-selector",
                "# ignore invalid-action-reference"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["unused-suppression"]),
        expected: [
            (
                "unused-suppression",
                "suppression of id matches no diagnostic on this line",
                Some("remove it")
            ),
            (
                "unused-suppression",
                "suppression of invalid-action-reference matches no diagnostic on this line",
                Some("remove it")
            ),
        ]
    );
}

#[test]
fn a_go_rule_id_without_a_corresponding_rule_stays_unknown() {
    let project = workflow_project(&formatdoc!(
        r#"
            on: push
            jobs:
              test: # actionlint:ignore ruff
            {CLEAN_JOB}  other: # actionlint:ignore idd
            {CLEAN_JOB}"#
    ));
    let outcome = outcome(&project, &SuppressionPolicy::default());
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["inline-suppression", "unused-suppression"]),
        expected: [
            (
                "inline-suppression",
                "suppression names the unknown rule \"ruff\"",
                None
            ),
            (
                "inline-suppression",
                "suppression names the unknown rule \"idd\"",
                Some("write \"id\" instead")
            ),
        ]
    );
}

#[test]
fn a_configured_ignore_naming_a_go_rule_id_selects_the_corresponding_rules() {
    let project = workflow_project(&formatdoc!(
        r#"
        on: push
        jobs:
          my.job:
        {CLEAN_JOB}"#
    ));
    let rules = builtin_rule_set().unwrap();
    let selector = go_rule_selector("id", &rules.declarations()).unwrap();
    similar_asserts::assert_eq!(actual: selector.text(), expected: "id");
    similar_asserts::assert_eq!(
        actual: selector
            .rules()
            .into_iter()
            .map(RuleId::as_str)
            .collect::<Vec<_>>(),
        expected: ["action-input-id", "action-output-id", "job-id", "step-id"]
    );
    let policy = SuppressionPolicy {
        configured_ignores: vec![ignore(
            selector,
            IgnoreLocation::new(Some(".github/workflows/*.yml"), None, None, None).unwrap(),
        )],
        unused_configured_ignores: UnusedConfiguredIgnoreReporting::ReportUnusedConfiguredIgnores,
        ..SuppressionPolicy::default()
    };
    let outcome = outcome(&project, &policy);
    let selected_rules = [
        "action-input-id",
        "action-output-id",
        "job-id",
        "step-id",
        "unused-suppression",
    ];
    similar_asserts::assert_eq!(
        actual: (
            reported(&project, &outcome, &selected_rules),
            suppressed(&project, &outcome, &selected_rules),
        ),
        expected: (
            vec![],
            vec![by_configured_ignore("job-id", "invalid-job-id", "my.job")],
        )
    );
    similar_asserts::assert_eq!(
        actual: (
            go_rule_selector("ruff", &rules.declarations()),
            go_rule_selector("id", &[]),
        ),
        expected: (None, None)
    );
}

fn errexit_status_declaration_of_the_rshellcheck_plugin() -> RuleDeclaration {
    RuleDeclaration::new(
        RuleId::in_namespace(
            &RuleNamespace::new("rshellcheck").unwrap(),
            &RuleId::new("errexit-status").unwrap(),
        ),
        "Report a read of $? right after a command in a bash or sh run script under errexit",
        "RunScript",
        vec![DeclaredCode::new(
            DiagnosticCode::new("status-read-after-errexit-command").unwrap(),
            Severity::Warning,
        )],
        Vec::new(),
    )
    .unwrap()
}

#[test]
fn every_go_rule_correspondence_names_declared_rules_and_codes_only() {
    let declarations: Vec<RuleDeclaration> = builtin_rule_set()
        .unwrap()
        .declarations()
        .into_iter()
        .chain(suppression_policy_rule_declarations().unwrap())
        .chain([errexit_status_declaration_of_the_rshellcheck_plugin()])
        .collect();
    let (actual, expected): (Vec<_>, Vec<_>) = GO_RULE_CORRESPONDENCES
        .iter()
        .map(|correspondence| {
            let selected_checks = match go_rule_selector(correspondence.go_rule, &declarations) {
                Some(SuppressionSelector::GoRule { checks, .. }) => Some(
                    checks
                        .iter()
                        .map(|check| match check {
                            RuleCheck::WholeRule { rule } => rule.to_string(),
                            RuleCheck::OneCode { rule, code } => format!("{rule}/{code}"),
                        })
                        .collect::<Vec<_>>(),
                ),
                Some(_) | None => None,
            };
            let same_named_rule = declarations
                .iter()
                .find(|declaration| declaration.id().as_str() == correspondence.go_rule)
                .map(|declaration| declaration.id().to_string());
            let declared_checks = same_named_rule
                .into_iter()
                .chain(correspondence.checks.iter().map(|check| check.text()))
                .collect::<Vec<_>>();
            (
                (
                    correspondence.go_rule,
                    go_rule_correspondence(correspondence.go_rule).copied(),
                    selected_checks,
                ),
                (
                    correspondence.go_rule,
                    Some(*correspondence),
                    Some(declared_checks),
                ),
            )
        })
        .unzip();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
    similar_asserts::assert_eq!(actual: go_rule_ids_selecting("job-id"), expected: ["id"]);
    similar_asserts::assert_eq!(
        actual: go_rule_ids_selecting("snapshot-version-pattern"),
        expected: ["glob"]
    );
    similar_asserts::assert_eq!(
        actual: go_rule_ids_selecting("syntax-check"),
        expected: [
            "action-runtime",
            "context-availability",
            "empty-triggers",
            "events",
            "expression",
            "expression-syntax",
            "glob",
            "invalid-action-reference",
            "invalid-dockerfile",
            "parallel-steps",
            "permissions",
            "shell-name",
            "workflow-call"
        ]
    );
    similar_asserts::assert_eq!(
        actual: go_rule_ids_selecting("shellcheck"),
        expected: Vec::<&str>::new()
    );
}

#[test]
fn the_go_rule_errexit_status_selects_the_errexit_status_rule_of_rshellcheck() {
    let plugin_rule = RuleId::in_namespace(
        &RuleNamespace::new("rshellcheck").unwrap(),
        &RuleId::new("errexit-status").unwrap(),
    );
    let declarations = [RuleDeclaration::new(
        plugin_rule.clone(),
        "description",
        "Step",
        Vec::new(),
        Vec::new(),
    )
    .unwrap()];
    similar_asserts::assert_eq!(
        actual: (
            go_rule_selector("errexit-status", &declarations),
            go_rule_selector("errexit-status", &builtin_rule_set().unwrap().declarations()),
        ),
        expected: (
            Some(SuppressionSelector::GoRule {
                go_rule: "errexit-status".to_owned(),
                checks: vec![RuleCheck::WholeRule { rule: plugin_rule }],
            }),
            None,
        )
    );
}

#[test]
fn the_go_rule_id_glob_selects_the_glob_rule_and_snapshot_version_patterns() {
    let project = workflow_project(indoc! {r#"
            on:
              push:
                branches: ['[]'] # ignore glob
            jobs:
              ignored:
                runs-on: ubuntu-latest
                snapshot:
                  image-name: image
                  version: 'v[0-' # ignore glob
                steps:
                  - run: echo
              kept:
                runs-on: ubuntu-latest
                snapshot:
                  image-name: image
                  version: 'v[9-1]'
                steps:
                  - run: echo
        "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let rules = ["glob", "snapshot-version-pattern", "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: (
            reported(&project, &outcome, &rules),
            suppressed(&project, &outcome, &rules),
        ),
        expected: (
            vec![triple(
                "snapshot-version-pattern",
                "invalid-snapshot-version-pattern",
                "1"
            )],
            vec![
                by_directive("glob", "invalid-filter-pattern", "]"),
                by_directive(
                    "snapshot-version-pattern",
                    "invalid-snapshot-version-pattern",
                    "-"
                ),
            ],
        )
    );
}

#[test]
fn the_go_rule_id_for_misspelled_action_metadata_keys_selects_the_misspelled_key_of_an_input() {
    let project = manifest_project(include_str!(
        "fixtures/misspelled-input-key-under-a-go-directive-action.yml"
    ));
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let rules = [
        "misspelled-action-metadata-key",
        "syntax-check",
        "unused-suppression",
    ];
    similar_asserts::assert_eq!(
        actual: (
            reported(&project, &outcome, &rules),
            suppressed(&project, &outcome, &rules),
        ),
        expected: (
            Vec::new(),
            vec![by_directive(
                "misspelled-action-metadata-key",
                "key-one-edit-from-documented-key",
                "descripton"
            )],
        )
    );
}

#[test]
fn a_go_rule_id_that_names_a_rule_here_also_selects_the_rules_its_checks_moved_to() {
    let project = workflow_project(indoc! {r#"
            on:
              workflow_dispatch:
                inputs:
                  a: # ignore events
                    type: choice
                  b: # ignore workflow-dispatch-input
                    type: choice
                  c: # ignore[events workflow-dispatch-input]
                    type: choice
              schedule: [] # ignore workflow-dispatch-input
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let rules = ["events", "workflow-dispatch-input", "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &rules),
        expected: [
            by_directive("workflow-dispatch-input", "choice-without-options", "a"),
            by_directive("workflow-dispatch-input", "choice-without-options", "b"),
            by_directive("workflow-dispatch-input", "choice-without-options", "c"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &rules),
        expected: [
            triple("events", "schedule-without-entries", "[]"),
            triple(
                "unused-suppression",
                "unused-suppression-selector",
                "# ignore workflow-dispatch-input"
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: messages(&outcome, &["unused-suppression"]),
        expected: [(
            "unused-suppression",
            "suppression of workflow-dispatch-input matches no diagnostic on this line",
            Some("remove it")
        )]
    );
}

#[test]
fn the_go_rule_id_event_payload_selects_undocumented_event_properties() {
    let project = workflow_project(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - if: github.event.suppressed # ignore event-payload
                    run: echo
                  - if: github.event.reported
                    run: echo
        "#});
    let outcome = outcome(&project, &SuppressionPolicy::default());
    let rules = ["expression-reference", "unused-suppression"];
    similar_asserts::assert_eq!(
        actual: suppressed(&project, &outcome, &rules),
        expected: [by_directive(
            "expression-reference",
            "undocumented-event-property",
            "suppressed"
        )]
    );
    similar_asserts::assert_eq!(
        actual: reported(&project, &outcome, &rules),
        expected: [triple(
            "expression-reference",
            "undocumented-event-property",
            "reported"
        )]
    );
}
