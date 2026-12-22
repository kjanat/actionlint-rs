use crate::common::{
    Finding, ProjectFixture, applied_fix, applied_workflow_fixes, findings, texts,
    workflow_findings,
};
use actionlint_diagnostic::FixApplicability;
use indoc::{formatdoc, indoc};

const RULE: &str = "cron-schedule";

fn schedule_findings(cron: &str) -> Vec<Finding> {
    workflow_findings(
        &formatdoc!(
            r#"
                on:
                  schedule:
                    - cron: "{cron}"
                jobs:
                  test:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo
            "#
        ),
        RULE,
    )
}

fn codes(cron: &str) -> Vec<String> {
    schedule_findings(cron)
        .into_iter()
        .map(|finding| finding.code)
        .collect()
}

#[test]
fn the_rule_reports_in_workflows_and_finds_no_subject_in_composite_actions() {
    let mut fixture = ProjectFixture::new();
    fixture.workflow(
        "workflow.yml",
        indoc! {r#"
            on:
              schedule:
                - cron: '0 */3 * *'
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
    );
    fixture.manifest(
        "action.yml",
        indoc! {r#"
            name: n
            description: d
            runs:
              using: composite
              steps:
                - run: echo
                  shell: bash
        "#},
    );
    similar_asserts::assert_eq!(
        actual: findings(&fixture.build(), RULE),
        expected: [Finding {
            document: "workflow.yml".to_owned(),
            code: "invalid-cron-expression".to_owned(),
            text: "'0 */3 * *'".to_owned(),
            message: "cron expression \"0 */3 * *\" has 4 fields separated by spaces".to_owned(),
            help: Some(
                "a schedule needs 5: minute, hour, day of month, month and day of week".to_owned()
            ),
        }]
    );
}

#[test]
fn valid_expressions_from_the_language_service_tests() {
    for valid in [
        "0 0 * * *",
        "0 000 001 * *",
        "15 * * * *",
        "2,10 4,5 * * *",
        "30 4-6 * * *",
        "0 4-4 * * *",
        "20/15 * * * *",
        "30 5,17 * * *",
        "28 */4 * * *",
        "28 5,*/4 * * *",
        "28 5,*/4,6-8 * * *",
        "0 0 * * SUN",
        "0 0 * * SUN-TUE",
        "0 0 * * SUN-2",
        "0 2-4/5 * * *",
        "0   0  *  *               *",
    ] {
        similar_asserts::assert_eq!(actual: codes(valid), expected: [] as [String; 0], "{valid}");
    }
}

#[test]
fn invalid_expressions_from_the_language_service_tests() {
    for invalid in [
        "0 0 * *",
        "0 0 * * * * *",
        "0 -1 * * *",
        "0 1- * * *",
        "0 /1 * * *",
        "0 1/ * * *",
        "0 5--5 * * *",
        "0 *//5 * * *",
        "0 */* * * *",
        "0 5/* * * *",
        "0 *-4 5-* *-* *",
        "0 ,, * * *",
        ", , , , ,",
        "0 ** * * *",
        "0 0 * * BUN",
        "0 0 * SUN JAN",
        "0 0 * * FRI-TUE",
        "0 12-4 * * *",
        "0 */0 * * *",
        "0 2/4-5 * * *",
        "0 2-4-6 * * *",
        "0 2/4/6 * * *",
        "0 * * */FEB */TUE",
    ] {
        similar_asserts::assert_eq!(actual: codes(invalid), expected: ["invalid-cron-expression"], "{invalid}");
    }
}

#[test]
fn a_list_with_empty_items_is_valid_as_github_ran_it() {
    for cron in ["0,,30 0 1 1 *", "0 ,1 * * *", "0 1, * * *", "0 1,,2 * * *"] {
        similar_asserts::assert_eq!(actual: codes(cron), expected: [] as [String; 0], "{cron}");
    }
}

#[test]
fn field_problems_name_the_field_and_the_cause() {
    let message = |cron| schedule_findings(cron).remove(0).message;
    similar_asserts::assert_eq!(
        actual: message("60 * * * *"),
        expected: "minute field \"60\" of cron expression \"60 * * * *\" has 60, outside the range 0 to 59"
    );
    similar_asserts::assert_eq!(
        actual: message("0 0 * * BUN"),
        expected: "day of week field \"BUN\" of cron expression \"0 0 * * BUN\" has \"BUN\", which is neither a number from 0 to 6 nor a three-letter day of week name"
    );
    similar_asserts::assert_eq!(
        actual: message("0 0 32 * *"),
        expected: "day of month field \"32\" of cron expression \"0 0 32 * *\" has 32, outside the range 1 to 31"
    );
    similar_asserts::assert_eq!(
        actual: message("0 0 * 0 *"),
        expected: "month field \"0\" of cron expression \"0 0 * 0 *\" has 0, outside the range 1 to 12"
    );
    similar_asserts::assert_eq!(
        actual: message("0 x * * *"),
        expected: "hour field \"x\" of cron expression \"0 x * * *\" has \"x\", which is not a number from 0 to 23"
    );
    similar_asserts::assert_eq!(
        actual: message("0 12-4 * * *"),
        expected: "hour field \"12-4\" of cron expression \"0 12-4 * * *\" has a range that starts at 12 after its end 4"
    );
    similar_asserts::assert_eq!(
        actual: message("0 *-4 * * *"),
        expected: "hour field \"*-4\" of cron expression \"0 *-4 * * *\" uses \"*\" as a range bound"
    );
    similar_asserts::assert_eq!(
        actual: message("0 1- * * *"),
        expected: "hour field \"1-\" of cron expression \"0 1- * * *\" needs exactly one start and one end around \"-\""
    );
    similar_asserts::assert_eq!(
        actual: message("0 2/4/6 * * *"),
        expected: "hour field \"2/4/6\" of cron expression \"0 2/4/6 * * *\" needs exactly one start and one step size around \"/\""
    );
    similar_asserts::assert_eq!(
        actual: message("0 */24 * * *"),
        expected: "hour field \"*/24\" of cron expression \"0 */24 * * *\" has step size \"24\", and a step size is a whole number from 1 to 23"
    );
    similar_asserts::assert_eq!(
        actual: message(" 0 * * *"),
        expected: "minute field \"\" of cron expression \" 0 * * *\" is empty"
    );
    similar_asserts::assert_eq!(
        actual: message("99999999999999999999999 * * * *"),
        expected: "minute field \"99999999999999999999999\" of cron expression \"99999999999999999999999 * * * *\" has 18446744073709551615, outside the range 0 to 59"
    );
}

#[test]
fn intervals_from_the_language_service_tests() {
    let frequent = ["schedule-more-frequent-than-five-minutes"];
    for cron in [
        "*/1 * * * *",
        "*/4 * * * *",
        "0,2,4 * * * *",
        "0,10,12 * * * *",
        "0,58 * * * *",
        "2,59 * * * *",
        "* * * * *",
        "0-4 * * * *",
    ] {
        similar_asserts::assert_eq!(actual: codes(cron), expected: frequent, "{cron}");
    }
    for cron in [
        "*/5 * * * *",
        "*/15 * * * *",
        "0,10,20 * * * *",
        "0,30 * * * *",
        "0 * * * *",
    ] {
        similar_asserts::assert_eq!(actual: codes(cron), expected: [] as [String; 0], "{cron}");
    }
}

#[test]
fn intervals_follow_actual_firing_times_across_hours_and_days() {
    let frequent = ["schedule-more-frequent-than-five-minutes"];
    similar_asserts::assert_eq!(actual: codes("0,58 0 * * *"), expected: [] as [String; 0]);
    similar_asserts::assert_eq!(actual: codes("58 0,1 * * *"), expected: [] as [String; 0]);
    similar_asserts::assert_eq!(actual: codes("58 23 * * *"), expected: [] as [String; 0]);
    similar_asserts::assert_eq!(actual: codes("0,58 0,23 * * *"), expected: frequent);
    similar_asserts::assert_eq!(actual: codes("0,58 0,23 * * 1"), expected: [] as [String; 0]);
    similar_asserts::assert_eq!(actual: codes("0,58 0,23 * * 1-2"), expected: frequent);
    similar_asserts::assert_eq!(actual: codes("0,58 0,23 * * 6,0"), expected: frequent);
    similar_asserts::assert_eq!(actual: codes("0,58 0,23 15 * *"), expected: [] as [String; 0]);
    similar_asserts::assert_eq!(actual: codes("0,58 0,23 15,16 * *"), expected: frequent);
    similar_asserts::assert_eq!(actual: codes("0,58 0,23 1,31 * *"), expected: frequent);
    similar_asserts::assert_eq!(actual: codes("0,58 0,23 15 * 1"), expected: frequent);
    let every_minute = schedule_findings("* 3 * * *").remove(0);
    similar_asserts::assert_eq!(
        actual: every_minute.message,
        expected: "cron expression \"* 3 * * *\" runs 1 minute apart at its closest, and GitHub runs scheduled workflows at most once every 5 minutes"
    );
    similar_asserts::assert_eq!(actual: every_minute.help, expected: None);
    let every_three_minutes = schedule_findings("0,3 * * * *").remove(0);
    similar_asserts::assert_eq!(
        actual: every_three_minutes.message,
        expected: "cron expression \"0,3 * * * *\" runs 3 minutes apart at its closest, and GitHub runs scheduled workflows at most once every 5 minutes"
    );
    similar_asserts::assert_eq!(actual: every_three_minutes.help, expected: None);
}

#[test]
fn go_implementation_fixtures() {
    let five_minutes = workflow_findings(
        include_str!("testdata/cron_schedule/cron_5minutes_limit.yaml"),
        RULE,
    );
    let codes_and_texts = |findings: &[Finding]| {
        findings
            .iter()
            .map(|finding| (finding.code.clone(), finding.text.clone()))
            .collect::<Vec<_>>()
    };
    similar_asserts::assert_eq!(
        actual: codes_and_texts(&five_minutes),
        expected: [(
            "schedule-more-frequent-than-five-minutes".to_owned(),
            "\"*/4 * * * *\"".to_owned()
        )]
    );
    let schedule_check = workflow_findings(
        include_str!("testdata/cron_schedule/cron_schedule_check.yaml"),
        RULE,
    );
    let found: Vec<_> = schedule_check
        .iter()
        .map(|finding| (finding.code.as_str(), finding.text.as_str()))
        .collect();
    similar_asserts::assert_eq!(
        actual: found,
        expected: [
            ("invalid-cron-expression", "\"0 */3 * *\""),
            (
                "schedule-more-frequent-than-five-minutes",
                "\"* */3 * * *\""
            ),
            ("unknown-time-zone", "\"Asia/Somewhere\""),
        ]
    );
}

#[test]
fn a_schedule_time_zone_must_be_an_iana_name() {
    let findings = |time_zone: &str| {
        workflow_findings(
            &formatdoc!(
                r#"
                    on:
                      schedule:
                        - cron: '0 0 * * *'
                          timezone: {time_zone}
                    jobs:
                      test:
                        runs-on: ubuntu-latest
                        steps:
                          - run: echo
                "#
            ),
            RULE,
        )
    };
    for known in ["Europe/Amsterdam", "America/New_York", "UTC"] {
        similar_asserts::assert_eq!(actual: findings(known), expected: [], "{known}");
    }
    let unknown = findings("Not/A/Timezone");
    similar_asserts::assert_eq!(
        actual: unknown
            .iter()
            .map(|finding| (finding.code.as_str(), finding.text.as_str()))
            .collect::<Vec<_>>(),
        expected: [("unknown-time-zone", "Not/A/Timezone")]
    );
    similar_asserts::assert_eq!(
        actual: unknown[0].message,
        expected: "time zone \"Not/A/Timezone\" is unknown"
    );
    similar_asserts::assert_eq!(
        actual: unknown[0].help.as_deref(),
        expected: Some("name an IANA time zone such as \"Europe/Amsterdam\"")
    );
}

#[test]
fn an_empty_or_missing_cron_is_left_to_the_syntax_check() {
    let empty = workflow_findings(
        indoc! {r#"
            on:
              schedule:
                - cron: ''
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(actual: empty, expected: []);
    let missing = workflow_findings(
        indoc! {r#"
            on:
              schedule:
                - timezone: UTC
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: echo
        "#},
        RULE,
    );
    similar_asserts::assert_eq!(actual: missing, expected: []);
}

#[test]
fn an_empty_time_zone_is_one_syntax_check_finding() {
    similar_asserts::assert_eq!(
        actual: crate::common::rule_code_and_text_of_every_workflow_finding(indoc! {r#"
            on:
              schedule:
                - cron: '0 0 * * *'
                  timezone: ''
            permissions: {}
            jobs:
              test:
                runs-on: ubuntu-latest
                timeout-minutes: 5
                steps:
                  - run: echo
        "#}),
        expected: [(
            "syntax-check".to_owned(),
            "empty-string".to_owned(),
            "''".to_owned()
        )]
    );
}

fn workflow_with_time_zone(time_zone: &str) -> String {
    formatdoc! {r#"
        on:
          schedule:
            - cron: "0 0 * * *"
              timezone: {time_zone}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - run: echo
    "#}
}

#[test]
fn an_unknown_time_zone_with_one_close_time_zone_is_renamed_to_it() {
    for (written, applicability) in [
        ("europe/amsterdam", FixApplicability::Safe),
        ("Europe/Amsterdm", FixApplicability::NeedsReview),
    ] {
        similar_asserts::assert_eq!(
            actual: applied_workflow_fixes(&workflow_with_time_zone(written), RULE),
            expected: [applied_fix(
                &format!("Rename \"{written}\" to \"Europe/Amsterdam\""),
                applicability,
                &workflow_with_time_zone("Europe/Amsterdam"),
                &[],
            )],
            "{written}"
        );
    }
}

#[test]
fn an_unknown_time_zone_between_two_equally_close_time_zones_gets_no_rename() {
    let input = workflow_with_time_zone("Etc/UCC");
    similar_asserts::assert_eq!(
        actual: texts(&workflow_findings(&input, RULE)),
        expected: [("workflow.yml", "unknown-time-zone", "Etc/UCC")]
    );
    similar_asserts::assert_eq!(actual: applied_workflow_fixes(&input, RULE), expected: []);
}
