use crate::{
    RuleCodeEvidence, RuleCodeFamilyListing, RuleCodeListing, RuleListing, RulesListing,
    builtin_rule_listings, render_rules_listing, rule_explanation,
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

fn evidence_of_code(rule: &RuleListing, code: &str) -> Vec<Vec<RuleCodeEvidence>> {
    rule.codes
        .iter()
        .filter(|listed| listed.code == code)
        .map(|listed| listed.evidence.clone())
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
fn the_listing_of_a_rule_disabled_by_default_states_its_subject_and_a_code_without_evidence() {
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
                evidence: Vec::new(),
            }],
        )
    );
}

#[test]
fn the_listing_of_shellcheck_states_its_code_family_and_no_fixed_code() {
    let listing = builtin_rule_listings().unwrap();
    let shellcheck = builtin_rule(&listing, "shellcheck");
    similar_asserts::assert_eq!(
        actual: (shellcheck.codes, shellcheck.code_families),
        expected: (
            Vec::new(),
            vec![RuleCodeFamilyListing {
                prefix: "SC".to_owned(),
                pattern: "SC<letters><digits>".to_owned(),
                effect_on_github_run: THE_RUN_IS_UNAFFECTED,
                evidence: Vec::new(),
            }],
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
        evidence: vec![RuleCodeEvidence::DeclaredByPlugin],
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
                        evidence: declared by its plugin
                "#}
                .to_owned()
            ),
        )
    );
}

#[test]
fn the_listing_links_the_probe_file_and_the_run_of_a_code_measured_on_github() {
    let listing = builtin_rule_listings().unwrap();
    similar_asserts::assert_eq!(
        actual: evidence_of_code(&builtin_rule(&listing, "job-id"), "invalid-job-id"),
        expected: [vec![RuleCodeEvidence::MeasuredOnGithub {
            file: "https://github.com/kjanat/actionlint-rs/blob/6ad04fd3029d3a201316d75bcc1b29c97090be86/.github/workflows/probe-job-id-of-100-characters.yml".to_owned(),
            run: "https://github.com/kjanat/actionlint-rs/actions/runs/48044193334".to_owned(),
            outcome: "GitHub rejected the workflow file at load",
            github_message: None,
        }]]
    );
}

#[test]
fn a_measurement_on_github_serializes_under_the_key_measured_on_github() {
    let evidence = RuleCodeEvidence::MeasuredOnGithub {
        file: "https://github.com/octo/lab/blob/0123456789abcdef0123456789abcdef01234567/.github/workflows/probe-made-up.yml".to_owned(),
        run: "https://github.com/octo/lab/actions/runs/7".to_owned(),
        outcome: "GitHub rejected the workflow file at load",
        github_message: None,
    };
    similar_asserts::assert_eq!(
        actual: serde_json::to_value(&evidence).unwrap(),
        expected: serde_json::json!({
            "measured_on_github": {
                "file": "https://github.com/octo/lab/blob/0123456789abcdef0123456789abcdef01234567/.github/workflows/probe-made-up.yml",
                "run": "https://github.com/octo/lab/actions/runs/7",
                "outcome": "GitHub rejected the workflow file at load",
                "github_message": null
            }
        })
    );
}

#[test]
fn the_explanation_renders_a_measurement_on_github_as_its_outcome_its_probe_file_and_its_run() {
    let listing = RulesListing {
        rules: vec![rule_listed_by_hand(
            "made-up-rule",
            true,
            vec![
                RuleCodeListing {
                    code: "measured-code".to_owned(),
                    default_severity: "error",
                    effect_on_github_run: THE_RUN_FAILS_AT_LOAD_OR_STARTUP,
                    evidence: vec![RuleCodeEvidence::MeasuredOnGithub {
                        file: "https://github.com/octo/lab/blob/0123456789abcdef0123456789abcdef01234567/.github/workflows/probe-made-up.yml".to_owned(),
                        run: "https://github.com/octo/lab/actions/runs/7".to_owned(),
                        outcome: "GitHub rejected the workflow file at load",
                        github_message: None,
                    }],
                },
                RuleCodeListing {
                    code: "unmeasured-code".to_owned(),
                    default_severity: "warning",
                    effect_on_github_run: THE_RUN_IS_UNAFFECTED,
                    evidence: Vec::new(),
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
                  code: measured-code (error)
                    effect on the run: the run fails at load or startup
                    evidence, measured on GitHub:
                      - GitHub rejected the workflow file at load
                        probe file: https://github.com/octo/lab/blob/0123456789abcdef0123456789abcdef01234567/.github/workflows/probe-made-up.yml
                        run: https://github.com/octo/lab/actions/runs/7
                  code: unmeasured-code (warning)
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
                    evidence: vec![RuleCodeEvidence::DeclaredByPlugin],
                }],
            ),
            rule_listed_by_hand(
                "second-rule",
                false,
                vec![RuleCodeListing {
                    code: "second-code".to_owned(),
                    default_severity: "information",
                    effect_on_github_run: THE_RUN_IS_UNAFFECTED,
                    evidence: Vec::new(),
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
