use actionlint_diagnostic::RuleId;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_declarations::DeclaredCode;
use actionlint_rule_analysis::rule_declarations::DeclaredCodeFamily;
use actionlint_rule_analysis::rule_declarations::RuleDeclaration;
use actionlint_rule_analysis::rule_interface::RuleCode;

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

const REJECTED_WHEN_GITHUB_LOADS_THE_FILE: &str = "GitHub rejects the text when it loads the file";
const GITHUB_ACCEPTS_THE_TEXT: &str = "GitHub accepts the text";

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

fn rule_listed_by_hand(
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
fn the_listing_states_each_code_of_a_rule_with_its_default_severity_and_github_rejection() {
    let listing = builtin_rule_listings().unwrap();
    similar_asserts::assert_eq!(
        actual: code_severity_and_github_rejection(&builtin_rule(&listing, "cron-schedule")),
        expected: [
            (
                "invalid-cron-expression",
                "error",
                REJECTED_WHEN_GITHUB_LOADS_THE_FILE
            ),
            (
                "schedule-more-frequent-than-five-minutes",
                "warning",
                GITHUB_ACCEPTS_THE_TEXT
            ),
            ("unknown-time-zone", "error", REJECTED_WHEN_GITHUB_LOADS_THE_FILE),
        ]
    );
    similar_asserts::assert_eq!(
        actual: code_severity_and_github_rejection(&builtin_rule(&listing, "glob")),
        expected: [
            (
                "invalid-filter-pattern",
                "error",
                REJECTED_WHEN_GITHUB_LOADS_THE_FILE
            ),
            (
                "filter-pattern-that-matches-nothing",
                "warning",
                GITHUB_ACCEPTS_THE_TEXT
            ),
            ("no-including-filter-pattern", "error", GITHUB_ACCEPTS_THE_TEXT),
        ]
    );
    similar_asserts::assert_eq!(
        actual: code_severity_and_github_rejection(&builtin_rule(&listing, "reusable-workflow-path")),
        expected: [
            (
                "reusable-workflow-not-a-yaml-file",
                "error",
                REJECTED_WHEN_GITHUB_LOADS_THE_FILE
            ),
            (
                "reusable-workflow-outside-workflows-directory",
                "error",
                REJECTED_WHEN_GITHUB_LOADS_THE_FILE
            ),
            (
                "job-uses-names-no-workflow",
                "error",
                REJECTED_WHEN_GITHUB_LOADS_THE_FILE
            ),
        ]
    );
}

#[test]
fn the_listing_of_a_rule_disabled_by_default_states_its_subject_and_its_code() {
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
                github_rejection: GITHUB_ACCEPTS_THE_TEXT,
            }],
        )
    );
}

#[test]
fn a_code_is_enabled_by_default_when_both_its_rule_and_the_code_are() {
    let declaration = || {
        RuleDeclaration::new(
            RuleId::new("made-up-rule").unwrap(),
            "Describe made-up-rule",
            "Job",
            vec![
                DeclaredCode::declaring(&RuleCode::new("ordinary-code", Severity::Error)).unwrap(),
                DeclaredCode::declaring(
                    &RuleCode::new("opt-in-code", Severity::Error)
                        .disabled_until_the_configuration_enables_it(),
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
            declaration().disabled_until_the_configuration_enables_it(),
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
fn the_listing_of_a_script_rule_with_a_code_family_states_the_family_its_languages_and_no_fixed_code()
 {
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
fn the_listing_states_the_script_languages_of_a_rule_after_its_subject() {
    let mut script_rule = rule_listed_by_hand("script-rule", true, Vec::new());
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
fn the_listing_with_plugin_rules_holds_the_builtin_rules_and_the_plugin_rules_in_order_of_id() {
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
fn the_explanation_states_a_code_family_by_its_pattern_with_the_severity_of_each_finding() {
    let mut wrapped_tool = rule_listed_by_hand("wrapped-tool", true, Vec::new());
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
fn the_explanation_states_the_github_rejection_of_each_code() {
    let listing = RulesListing {
        rules: vec![rule_listed_by_hand(
            "made-up-rule",
            true,
            vec![
                RuleCodeListing {
                    code: "failing-code".to_owned(),
                    default_severity: "error",
                    enabled_by_default: true,
                    github_rejection: REJECTED_WHEN_GITHUB_LOADS_THE_FILE,
                },
                RuleCodeListing {
                    code: "harmless-code".to_owned(),
                    default_severity: "warning",
                    enabled_by_default: false,
                    github_rejection: GITHUB_ACCEPTS_THE_TEXT,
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
fn the_rules_listing_separates_rules_by_a_blank_line_and_states_which_are_enabled_by_default() {
    let listing = RulesListing {
        rules: vec![
            rule_listed_by_hand(
                "first-rule",
                true,
                vec![RuleCodeListing {
                    code: "first-code".to_owned(),
                    default_severity: "error",
                    enabled_by_default: true,
                    github_rejection: REJECTED_WHEN_GITHUB_LOADS_THE_FILE,
                }],
            ),
            rule_listed_by_hand(
                "second-rule",
                false,
                vec![RuleCodeListing {
                    code: "second-code".to_owned(),
                    default_severity: "information",
                    enabled_by_default: false,
                    github_rejection: GITHUB_ACCEPTS_THE_TEXT,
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
fn the_listing_of_the_builtin_rules_starts_with_action_branding_and_names_join_literal_disabled() {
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
fn the_explanation_of_a_rule_names_the_go_rule_id_that_also_selects_it() {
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
fn the_explanation_of_a_go_rule_id_lists_what_a_suppression_naming_it_selects() {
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
