use actionlint::builtin_rule_enablement;
use actionlint::diagnostic::RuleId;
use actionlint::rule_api::{DeclaredCodeFamily, GithubRunEffect, RuleDeclaration};

use crate::rule_explanation::listing;
use crate::{
    RuleCodeFamilyListing, RuleCodeListing, RuleListing, RulesListing, builtin_rule_listings,
    render_rules_listing, rule_explanation, rule_listings_with_plugin_rules,
};
use indoc::indoc;

const THE_RUN_FAILS_AT_LOAD_OR_STARTUP: &str = "the run fails at load or startup";
const THE_RUN_IS_UNAFFECTED: &str = "the run is unaffected";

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

fn code_severity_and_effect(rule: &RuleListing) -> Vec<(&str, &str, &str)> {
    rule.codes
        .iter()
        .map(|code| {
            (
                code.code.as_str(),
                code.default_severity,
                code.effect_on_github_run,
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
fn the_listing_states_each_code_of_a_rule_with_its_default_severity_and_effect_on_the_run() {
    let listing = builtin_rule_listings().unwrap();
    similar_asserts::assert_eq!(
        actual: code_severity_and_effect(&builtin_rule(&listing, "cron-schedule")),
        expected: [
            (
                "invalid-cron-expression",
                "error",
                THE_RUN_FAILS_AT_LOAD_OR_STARTUP
            ),
            (
                "schedule-more-frequent-than-five-minutes",
                "warning",
                THE_RUN_IS_UNAFFECTED
            ),
            ("unknown-time-zone", "error", THE_RUN_FAILS_AT_LOAD_OR_STARTUP),
        ]
    );
    similar_asserts::assert_eq!(
        actual: code_severity_and_effect(&builtin_rule(&listing, "glob")),
        expected: [
            (
                "invalid-filter-pattern",
                "error",
                THE_RUN_FAILS_AT_LOAD_OR_STARTUP
            ),
            (
                "filter-pattern-that-matches-nothing",
                "warning",
                THE_RUN_IS_UNAFFECTED
            ),
            ("no-including-filter-pattern", "error", THE_RUN_IS_UNAFFECTED),
        ]
    );
    similar_asserts::assert_eq!(
        actual: code_severity_and_effect(&builtin_rule(&listing, "reusable-workflow-path")),
        expected: [
            (
                "reusable-workflow-not-a-yaml-file",
                "error",
                THE_RUN_FAILS_AT_LOAD_OR_STARTUP
            ),
            (
                "reusable-workflow-outside-workflows-directory",
                "error",
                THE_RUN_FAILS_AT_LOAD_OR_STARTUP
            ),
            (
                "job-uses-names-no-workflow",
                "error",
                THE_RUN_FAILS_AT_LOAD_OR_STARTUP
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
                effect_on_github_run: THE_RUN_IS_UNAFFECTED,
            }],
        )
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
            effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
        }],
    )
    .unwrap()
    .reading_script_languages(vec!["bash".to_owned(), "sh".to_owned()]);
    let listed = listing(&declaration, &builtin_rule_enablement().unwrap());
    similar_asserts::assert_eq!(
        actual: (listed.codes, listed.code_families, listed.script_languages),
        expected: (
            Vec::new(),
            vec![RuleCodeFamilyListing {
                prefix: "SC".to_owned(),
                pattern: "SC<letters><digits>".to_owned(),
                effect_on_github_run: THE_RUN_IS_UNAFFECTED,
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
        effect_on_github_run: THE_RUN_IS_UNAFFECTED,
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
                        effect on the run: the run is unaffected
                "#}
                .to_owned()
            ),
        )
    );
}

#[test]
fn the_explanation_states_the_effect_on_the_run_of_each_code() {
    let listing = RulesListing {
        rules: vec![rule_listed_by_hand(
            "made-up-rule",
            true,
            vec![
                RuleCodeListing {
                    code: "failing-code".to_owned(),
                    default_severity: "error",
                    effect_on_github_run: THE_RUN_FAILS_AT_LOAD_OR_STARTUP,
                },
                RuleCodeListing {
                    code: "harmless-code".to_owned(),
                    default_severity: "warning",
                    effect_on_github_run: THE_RUN_IS_UNAFFECTED,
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
                    effect on the run: the run fails at load or startup
                  code: harmless-code (warning)
                    effect on the run: the run is unaffected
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
                    effect_on_github_run: THE_RUN_FAILS_AT_LOAD_OR_STARTUP,
                }],
            ),
            rule_listed_by_hand(
                "second-rule",
                false,
                vec![RuleCodeListing {
                    code: "second-code".to_owned(),
                    default_severity: "information",
                    effect_on_github_run: THE_RUN_IS_UNAFFECTED,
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
              code: second-code (information)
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
