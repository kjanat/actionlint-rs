use actionlint_diagnostics::RuleId;
use actionlint_diagnostics::Severity;
use actionlint_linter::declarations::DeclaredCode;
use actionlint_linter::declarations::DeclaredCodeFamily;
use actionlint_linter::declarations::RuleDeclaration;
use actionlint_linter::interface::RuleCode;

use crate::RuleCodeFamilyListing;
use crate::RuleCodeListing;
use crate::RuleListing;
use crate::RulesListing;
use crate::builtin_rule_listings;
use crate::render_rules_listing;
use crate::rule_explanation;
use crate::rule_listing::listing;
use crate::rule_listings_with_plugin_rules;
use indoc::indoc;

const GITHUB_REJECTS_ON_FILE_LOAD: &str = "GitHub rejects the text when it loads the file";
const GITHUB_ACCEPTS_TEXT: &str = "GitHub accepts the text";

fn builtin_rule(listing: &RulesListing, rule: &str) -> RuleListing {
    let found: Vec<&RuleListing> = listing
        .rules
        .iter()
        .filter(|listed| listed.rule == rule)
        .collect();
    let [found] = found.as_slice() else {
        panic!("{rule} is listed {} times", found.len());
    };
    (*found).clone()
}

fn code_severity_and_github_rejection(rule: &RuleListing) -> Vec<(&str, &str, &str)> {
    rule.codes
        .iter()
        .map(|code| {
            (
                code.code.as_str(),
                code.default_severity,
                code.github_rejection,
            )
        })
        .collect()
}

fn lines_about_go_rule_ids(explanation: &str) -> Vec<&str> {
    explanation
        .lines()
        .filter(|line| line.starts_with("  a suppression or ignore that names "))
        .collect()
}

fn manual_listing(
    rule: &str,
    enabled_by_default: bool,
    codes: Vec<RuleCodeListing>,
) -> RuleListing {
    RuleListing {
        rule: rule.to_owned(),
        description: format!("Describe {rule}"),
        subject: "Job",
        subject_occurs_in: "each job",
        enabled_by_default,
        codes,
        code_families: Vec::new(),
        script_languages: Vec::new(),
    }
}

#[test]
fn listing_states_each_rule_code_with_default_severity_and_github_rejection() {
    let listing = builtin_rule_listings().unwrap();
    similar_asserts::assert_eq!(
        actual: code_severity_and_github_rejection(&builtin_rule(&listing, "cron-schedule")),
        expected: [
            (
                "invalid-cron-expression",
                "error",
                GITHUB_REJECTS_ON_FILE_LOAD
            ),
            (
                "schedule-more-frequent-than-five-minutes",
                "warning",
                GITHUB_ACCEPTS_TEXT
            ),
            ("unknown-time-zone", "error", GITHUB_REJECTS_ON_FILE_LOAD),
        ]
    );
    similar_asserts::assert_eq!(
        actual: code_severity_and_github_rejection(&builtin_rule(&listing, "glob")),
        expected: [
            (
                "invalid-filter-pattern",
                "error",
                GITHUB_REJECTS_ON_FILE_LOAD
            ),
            (
                "filter-pattern-that-matches-nothing",
                "warning",
                GITHUB_ACCEPTS_TEXT
            ),
            ("no-including-filter-pattern", "error", GITHUB_ACCEPTS_TEXT),
        ]
    );
    similar_asserts::assert_eq!(
        actual: code_severity_and_github_rejection(&builtin_rule(&listing, "reusable-workflow-path")),
        expected: [
            (
                "reusable-workflow-not-a-yaml-file",
                "error",
                GITHUB_REJECTS_ON_FILE_LOAD
            ),
            (
                "reusable-workflow-outside-workflows-directory",
                "error",
                GITHUB_REJECTS_ON_FILE_LOAD
            ),
            (
                "job-uses-names-no-workflow",
                "error",
                GITHUB_REJECTS_ON_FILE_LOAD
            ),
        ]
    );
}

#[test]
fn listing_of_default_off_rule_states_subject_and_code() {
    let listing = builtin_rule_listings().unwrap();
    let join_literal = builtin_rule(&listing, "join-literal");
    similar_asserts::assert_eq!(
        actual: (
            join_literal.enabled_by_default,
            join_literal.subject,
            join_literal.codes,
        ),
        expected: (
            false,
            "Expression",
            vec![RuleCodeListing {
                code: "join-of-string-literal".to_owned(),
                default_severity: "information",
                enabled_by_default: false,
                github_rejection: GITHUB_ACCEPTS_TEXT,
            }],
        )
    );
}

#[test]
fn code_starts_on_when_rule_and_code_both_default_on() {
    let declaration = || {
        RuleDeclaration::new(
            RuleId::new("made-up-rule").unwrap(),
            "Describe made-up-rule",
            "Job",
            vec![
                DeclaredCode::declaring(&RuleCode::new("ordinary-code", Severity::Error)).unwrap(),
                DeclaredCode::declaring(
                    &RuleCode::new("opt-in-code", Severity::Error).disabled_by_default(),
                )
                .unwrap(),
            ],
            Vec::new(),
        )
        .unwrap()
    };
    similar_asserts::assert_eq!(
        actual: [
            declaration(),
            declaration().disabled_by_default(),
        ]
        .map(|declaration| {
            listing(&declaration)
                .codes
                .into_iter()
                .map(|code| (code.code, code.enabled_by_default))
                .collect::<Vec<_>>()
        }),
        expected: [[true, false], [false, false]].map(|[ordinary, opt_in]| {
            vec![
                ("ordinary-code".to_owned(), ordinary),
                ("opt-in-code".to_owned(), opt_in),
            ]
        }),
    );
}

#[test]
fn script_rule_listing_states_code_family_and_languages_without_fixed_code() {
    let declaration = RuleDeclaration::new(
        RuleId::new("rshellcheck").unwrap(),
        "Check bash and sh run scripts with ShellCheck",
        "RunScript",
        Vec::new(),
        vec![DeclaredCodeFamily {
            prefix: "SC".to_owned(),
        }],
    )
    .unwrap()
    .reading_script_languages(vec!["bash".to_owned(), "sh".to_owned()]);
    let listed = listing(&declaration);
    similar_asserts::assert_eq!(
        actual: (listed.codes, listed.code_families, listed.script_languages),
        expected: (
            Vec::new(),
            vec![RuleCodeFamilyListing {
                prefix: "SC".to_owned(),
                pattern: "SC<letters><digits>".to_owned(),
            }],
            vec!["bash".to_owned(), "sh".to_owned()],
        )
    );
}

#[test]
fn listing_states_script_languages_after_subject() {
    let mut script_rule = manual_listing("script-rule", true, Vec::new());
    script_rule.script_languages = vec!["bash".to_owned(), "sh".to_owned()];
    similar_asserts::assert_eq!(
        actual: render_rules_listing(&RulesListing {
            rules: vec![script_rule]
        }),
        expected: indoc! {r#"
            script-rule (enabled by default)
              Describe script-rule
              subject: Job, which occurs in each job
              script languages: bash, sh
        "#}
    );
}

#[test]
fn listing_orders_builtin_and_plugin_rules_by_id() {
    let plugin_rule = RuleDeclaration::new(
        RuleId::new("aaa-plugin").unwrap(),
        "A plugin rule",
        "RunScript",
        Vec::new(),
        Vec::new(),
    )
    .unwrap()
    .reading_script_languages(vec!["python".to_owned()]);
    let listing = rule_listings_with_plugin_rules(&[plugin_rule]).unwrap();
    let first: Vec<(&str, &[String])> = listing
        .rules
        .iter()
        .take(2)
        .map(|rule| (rule.rule.as_str(), rule.script_languages.as_slice()))
        .collect();
    similar_asserts::assert_eq!(
        actual: (first, listing.rules.len()),
        expected: (
            vec![
                ("aaa-plugin", &["python".to_owned()][..]),
                ("action-branding", &[][..]),
            ],
            builtin_rule_listings().unwrap().rules.len() + 1,
        )
    );
}

#[test]
fn explanation_states_code_family_pattern_and_finding_severities() {
    let mut wrapped_tool = manual_listing("wrapped-tool", true, Vec::new());
    wrapped_tool.code_families = vec![RuleCodeFamilyListing {
        prefix: "PYI".to_owned(),
        pattern: "PYI<letters><digits>".to_owned(),
    }];
    let listing = RulesListing {
        rules: vec![wrapped_tool],
    };
    similar_asserts::assert_eq!(
        actual: (
            render_rules_listing(&listing),
            rule_explanation(&listing, "wrapped-tool"),
        ),
        expected: (
            indoc! {r#"
                wrapped-tool (enabled by default)
                  Describe wrapped-tool
                  subject: Job, which occurs in each job
                  codes: PYI<letters><digits> (the severity of each finding)
            "#}
            .to_owned(),
            Some(
                indoc! {r#"
                    wrapped-tool (enabled by default)
                      Describe wrapped-tool
                      subject: Job, which occurs in each job
                      codes: PYI<letters><digits> (the severity of each finding)
                "#}
                .to_owned()
            ),
        )
    );
}

#[test]
fn explanation_states_github_rejection_of_each_code() {
    let listing = RulesListing {
        rules: vec![manual_listing(
            "made-up-rule",
            true,
            vec![
                RuleCodeListing {
                    code: "failing-code".to_owned(),
                    default_severity: "error",
                    enabled_by_default: true,
                    github_rejection: GITHUB_REJECTS_ON_FILE_LOAD,
                },
                RuleCodeListing {
                    code: "harmless-code".to_owned(),
                    default_severity: "warning",
                    enabled_by_default: false,
                    github_rejection: GITHUB_ACCEPTS_TEXT,
                },
            ],
        )],
    };
    similar_asserts::assert_eq!(
        actual: rule_explanation(&listing, "made-up-rule"),
        expected: Some(
            indoc! {r#"
                made-up-rule (enabled by default)
                  Describe made-up-rule
                  subject: Job, which occurs in each job
                  code: failing-code (error)
                    GitHub rejection: GitHub rejects the text when it loads the file
                  code: harmless-code (warning, disabled by default)
                    GitHub rejection: GitHub accepts the text
            "#}
            .to_owned()
        )
    );
}

#[test]
fn rules_listing_separates_rules_with_blank_lines_and_marks_default_on_rules() {
    let listing = RulesListing {
        rules: vec![
            manual_listing(
                "first-rule",
                true,
                vec![RuleCodeListing {
                    code: "first-code".to_owned(),
                    default_severity: "error",
                    enabled_by_default: true,
                    github_rejection: GITHUB_REJECTS_ON_FILE_LOAD,
                }],
            ),
            manual_listing(
                "second-rule",
                false,
                vec![RuleCodeListing {
                    code: "second-code".to_owned(),
                    default_severity: "information",
                    enabled_by_default: false,
                    github_rejection: GITHUB_ACCEPTS_TEXT,
                }],
            ),
        ],
    };
    similar_asserts::assert_eq!(
        actual: render_rules_listing(&listing),
        expected: indoc! {r#"
            first-rule (enabled by default)
              Describe first-rule
              subject: Job, which occurs in each job
              code: first-code (error)

            second-rule (disabled by default)
              Describe second-rule
              subject: Job, which occurs in each job
              code: second-code (information, disabled by default)
        "#}
    );
}

#[test]
fn builtin_listing_starts_with_action_branding_and_lists_join_literal_as_off() {
    let rendered = render_rules_listing(&builtin_rule_listings().unwrap());
    let headings_of_the_two_rules: Vec<&str> = rendered
        .lines()
        .enumerate()
        .filter(|(index, line)| *index == 0 || line.starts_with("join-literal "))
        .map(|(_, line)| line)
        .collect();
    similar_asserts::assert_eq!(
        actual: headings_of_the_two_rules,
        expected: [
            "action-branding (enabled by default)",
            "join-literal (disabled by default)",
        ]
    );
}

#[test]
fn rule_explanation_names_selecting_go_rule_id() {
    let listing = builtin_rule_listings().unwrap();
    let explanation = rule_explanation(&listing, "step-id").unwrap();
    similar_asserts::assert_eq!(
        actual: explanation.lines().last(),
        expected: Some(
            "  a suppression or ignore that names the Go rule id \"id\" also selects this rule"
        )
    );
}

#[test]
fn go_rule_id_explanation_lists_suppression_selection() {
    let listing = builtin_rule_listings().unwrap();
    similar_asserts::assert_eq!(
        actual: rule_explanation(&listing, "id"),
        expected: Some(
            indoc! {r#"
                id (a rule id of the Go implementation)
                  a suppression or ignore that names "id" also selects what the Go rule reported there: action-input-id, action-output-id, job-id, step-id
            "#}
            .to_owned()
        )
    );
    let events = rule_explanation(&listing, "events").unwrap();
    similar_asserts::assert_eq!(
        actual: lines_about_go_rule_ids(&events),
        expected: [
            "  a suppression or ignore that names \"events\" also selects what the Go rule reported there: cron-schedule, workflow-call-interface, workflow-dispatch-input, syntax-check/unknown-event",
            "  a suppression or ignore that names the Go rule id \"syntax-check\" also selects this rule",
        ]
    );
    similar_asserts::assert_eq!(
        actual: rule_explanation(&listing, "vendor-lockin"),
        expected: None::<String>
    );
}
