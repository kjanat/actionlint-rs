use crate::common::{Finding, ProjectFixture, findings, workflow_findings};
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
    let findings = findings(&fixture.build(), RULE);
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].document, "workflow.yml");
    assert_eq!(findings[0].text, "'0 */3 * *'");
    assert_eq!(
        findings[0].message,
        "cron expression \"0 */3 * *\" has 4 fields separated by spaces"
    );
    assert_eq!(
        findings[0].help.as_deref(),
        Some("a schedule needs 5: minute, hour, day of month, month and day of week")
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
        assert_eq!(codes(valid), [] as [String; 0], "{valid}");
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
        assert_eq!(codes(invalid), ["invalid-cron-expression"], "{invalid}");
    }
}

#[test]
fn a_list_with_empty_items_is_valid_as_github_ran_it() {
    for cron in ["0,,30 0 1 1 *", "0 ,1 * * *", "0 1, * * *", "0 1,,2 * * *"] {
        assert_eq!(codes(cron), [] as [String; 0], "{cron}");
    }
}

#[test]
fn field_problems_name_the_field_and_the_cause() {
    let message = |cron| schedule_findings(cron).remove(0).message;
    assert_eq!(
        message("60 * * * *"),
        "minute field \"60\" of cron expression \"60 * * * *\" has 60, outside the range 0 to 59"
    );
    assert_eq!(
        message("0 0 * * BUN"),
        "day of week field \"BUN\" of cron expression \"0 0 * * BUN\" has \"BUN\", which is neither a number from 0 to 6 nor a three-letter day of week name"
    );
    assert_eq!(
        message("0 0 32 * *"),
        "day of month field \"32\" of cron expression \"0 0 32 * *\" has 32, outside the range 1 to 31"
    );
    assert_eq!(
        message("0 0 * 0 *"),
        "month field \"0\" of cron expression \"0 0 * 0 *\" has 0, outside the range 1 to 12"
    );
    assert_eq!(
        message("0 x * * *"),
        "hour field \"x\" of cron expression \"0 x * * *\" has \"x\", which is not a number from 0 to 23"
    );
    assert_eq!(
        message("0 12-4 * * *"),
        "hour field \"12-4\" of cron expression \"0 12-4 * * *\" has a range that starts at 12 after its end 4"
    );
    assert_eq!(
        message("0 *-4 * * *"),
        "hour field \"*-4\" of cron expression \"0 *-4 * * *\" uses \"*\" as a range bound"
    );
    assert_eq!(
        message("0 1- * * *"),
        "hour field \"1-\" of cron expression \"0 1- * * *\" needs exactly one start and one end around \"-\""
    );
    assert_eq!(
        message("0 2/4/6 * * *"),
        "hour field \"2/4/6\" of cron expression \"0 2/4/6 * * *\" needs exactly one start and one step size around \"/\""
    );
    assert_eq!(
        message("0 */24 * * *"),
        "hour field \"*/24\" of cron expression \"0 */24 * * *\" has step size \"24\", and a step size is a whole number from 1 to 23"
    );
    assert_eq!(
        message(" 0 * * *"),
        "minute field \"\" of cron expression \" 0 * * *\" is empty"
    );
    assert_eq!(
        message("99999999999999999999999 * * * *"),
        "minute field \"99999999999999999999999\" of cron expression \"99999999999999999999999 * * * *\" has 18446744073709551615, outside the range 0 to 59"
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
        assert_eq!(codes(cron), frequent, "{cron}");
    }
    for cron in [
        "*/5 * * * *",
        "*/15 * * * *",
        "0,10,20 * * * *",
        "0,30 * * * *",
        "0 * * * *",
    ] {
        assert_eq!(codes(cron), [] as [String; 0], "{cron}");
    }
}

#[test]
fn intervals_follow_actual_firing_times_across_hours_and_days() {
    let frequent = ["schedule-more-frequent-than-five-minutes"];
    assert_eq!(codes("0,58 0 * * *"), [] as [String; 0]);
    assert_eq!(codes("58 0,1 * * *"), [] as [String; 0]);
    assert_eq!(codes("58 23 * * *"), [] as [String; 0]);
    assert_eq!(codes("0,58 0,23 * * *"), frequent);
    assert_eq!(codes("0,58 0,23 * * 1"), [] as [String; 0]);
    assert_eq!(codes("0,58 0,23 * * 1-2"), frequent);
    assert_eq!(codes("0,58 0,23 * * 6,0"), frequent);
    assert_eq!(codes("0,58 0,23 15 * *"), [] as [String; 0]);
    assert_eq!(codes("0,58 0,23 15,16 * *"), frequent);
    assert_eq!(codes("0,58 0,23 1,31 * *"), frequent);
    assert_eq!(codes("0,58 0,23 15 * 1"), frequent);
    let every_minute = schedule_findings("* 3 * * *").remove(0);
    assert_eq!(
        every_minute.message,
        "cron expression \"* 3 * * *\" runs 1 minute apart at its closest, and GitHub runs scheduled workflows at most once every 5 minutes"
    );
    assert_eq!(every_minute.help, None);
    let every_three_minutes = schedule_findings("0,3 * * * *").remove(0);
    assert_eq!(
        every_three_minutes.message,
        "cron expression \"0,3 * * * *\" runs 3 minutes apart at its closest, and GitHub runs scheduled workflows at most once every 5 minutes"
    );
    assert_eq!(every_three_minutes.help, None);
}

#[test]
fn go_implementation_fixtures() {
    let five_minutes = workflow_findings(
        include_str!("testdata/cron_schedule/cron_5minutes_limit.yaml"),
        RULE,
    );
    assert_eq!(five_minutes.len(), 1);
    assert_eq!(
        five_minutes[0].code,
        "schedule-more-frequent-than-five-minutes"
    );
    assert_eq!(five_minutes[0].text, "\"*/4 * * * *\"");
    let schedule_check = workflow_findings(
        include_str!("testdata/cron_schedule/cron_schedule_check.yaml"),
        RULE,
    );
    let found: Vec<_> = schedule_check
        .iter()
        .map(|finding| (finding.code.as_str(), finding.text.as_str()))
        .collect();
    assert_eq!(
        found,
        [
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
        assert_eq!(findings(known), [], "{known}");
    }
    let unknown = findings("Not/A/Timezone");
    assert_eq!(
        unknown
            .iter()
            .map(|finding| (finding.code.as_str(), finding.text.as_str()))
            .collect::<Vec<_>>(),
        [("unknown-time-zone", "Not/A/Timezone")]
    );
    assert_eq!(
        unknown[0].message,
        "time zone \"Not/A/Timezone\" is unknown"
    );
    assert_eq!(
        unknown[0].help.as_deref(),
        Some("name an IANA time zone such as \"Europe/Amsterdam\"")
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
    assert_eq!(empty, []);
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
    assert_eq!(missing, []);
}
