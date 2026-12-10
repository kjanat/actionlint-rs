use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunEffectEvidence,
    ScheduleTrigger,
};
use actionlint_workflow_model::ScheduleEntry;

use crate::cron_expression::{
    CronExpressionProblem, CronField, CronFieldProblem, parse_cron_expression,
};
use crate::github_probe_runs;
use crate::source_text_edits::{close_spelling_rename, report_with_fix_when_available};

pub struct CronSchedule;

/// The workflow parser in the language services rejects an invalid cron expression.
///
/// - [`events.ts`, line 164][invalid-cron-expression]
///
/// [invalid-cron-expression]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/events.ts#L164
pub const INVALID_CRON_EXPRESSION: RuleCode = RuleCode {
    name: "invalid-cron-expression",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::CRON_WITH_FOUR_FIELDS_PROBE,
                github_probe_runs::CRON_WITH_SIX_FIELDS_PROBE,
                github_probe_runs::CRON_MINUTE_OUT_OF_RANGE_PROBE,
                github_probe_runs::CRON_STEP_SIZE_ZERO_PROBE,
                github_probe_runs::CRON_RANGE_STARTS_AFTER_END_PROBE,
                github_probe_runs::CRON_UNKNOWN_MONTH_NAME_PROBE,
            ],
        },
    ),
};

pub const SCHEDULE_MORE_FREQUENT_THAN_FIVE_MINUTES: RuleCode = RuleCode {
    name: "schedule-more-frequent-than-five-minutes",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

/// GitHub rejects an unknown schedule time zone.
///
/// - `timezone: Not/A/Timezone`: GitHub rejected the workflow file at load
///   ([probe file][schedule-with-unknown-timezone], [run][schedule-with-unknown-timezone-run])
///
/// [schedule-with-unknown-timezone]: https://github.com/kjanat/actionlint-rs/blob/2a070a00d9f72aa65865364c451cd61f2761bbf2/.github/workflows/probe-schedule-with-unknown-timezone.yml
/// [schedule-with-unknown-timezone-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48074538802
pub const UNKNOWN_TIME_ZONE: RuleCode = RuleCode {
    name: "unknown-time-zone",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[github_probe_runs::SCHEDULE_WITH_UNKNOWN_TIMEZONE_PROBE],
        },
    ),
};

const SHORTEST_SCHEDULE_INTERVAL_IN_MINUTES: u32 = 5;

impl Rule for CronSchedule {
    type Subject = ScheduleTrigger;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "cron-schedule",
        description: "Validate the cron expression and the time zone of each schedule trigger",
        codes: &[
            &INVALID_CRON_EXPRESSION,
            &SCHEDULE_MORE_FREQUENT_THAN_FIVE_MINUTES,
            &UNKNOWN_TIME_ZONE,
        ],
        code_families: &[],
    };

    fn check<'project>(
        &self,
        subject: &&'project ScheduleEntry,
        context: &RuleContext<'project, ScheduleTrigger>,
        report: &mut Reporter,
    ) {
        if let Some(time_zone) = &subject.timezone
            && !jiff_tzdb::available().any(|name| name == time_zone.value)
        {
            let fix = close_spelling_rename(
                context,
                time_zone.span,
                &time_zone.value,
                jiff_tzdb::available(),
            );
            report_with_fix_when_available(
                report,
                &UNKNOWN_TIME_ZONE,
                time_zone.span,
                DiagnosticWording::stating(format!("time zone \"{}\" is unknown", time_zone.value))
                    .with_help("name an IANA time zone such as \"Europe/Amsterdam\""),
                fix,
            );
        }
        let Some(cron) = &subject.cron else {
            return;
        };
        if cron.value.is_empty() {
            return;
        }
        match parse_cron_expression(&cron.value) {
            Err(problem) => report.report(
                &INVALID_CRON_EXPRESSION,
                cron.span,
                invalid_expression_message(&cron.value, &problem),
            ),
            Ok(schedule) => {
                let Some(interval) = schedule.shortest_interval_in_minutes() else {
                    return;
                };
                if interval < SHORTEST_SCHEDULE_INTERVAL_IN_MINUTES {
                    report.report(
                        &SCHEDULE_MORE_FREQUENT_THAN_FIVE_MINUTES,
                        cron.span,
                        format!(
                            "cron expression \"{}\" runs {} apart at its closest, and GitHub runs scheduled workflows at most once every {SHORTEST_SCHEDULE_INTERVAL_IN_MINUTES} minutes",
                            cron.value,
                            minutes(interval)
                        ),
                    );
                }
            }
        }
    }
}

fn minutes(count: u32) -> String {
    match count {
        1 => "1 minute".to_owned(),
        _ => format!("{count} minutes"),
    }
}

fn field_name(field: CronField) -> &'static str {
    match field {
        CronField::Minute => "minute",
        CronField::Hour => "hour",
        CronField::DayOfMonth => "day of month",
        CronField::Month => "month",
        CronField::DayOfWeek => "day of week",
    }
}

fn invalid_expression_message(
    expression: &str,
    problem: &CronExpressionProblem,
) -> DiagnosticWording {
    match problem {
        CronExpressionProblem::WrongFieldCount { found } => DiagnosticWording::stating(format!(
            "cron expression \"{expression}\" has {found} fields separated by spaces"
        ))
        .with_help("a schedule needs 5: minute, hour, day of month, month and day of week"),
        CronExpressionProblem::InvalidField {
            field,
            text,
            problem,
        } => DiagnosticWording::stating(format!(
            "{} field \"{text}\" of cron expression \"{expression}\" {}",
            field_name(*field),
            field_problem_description(*field, problem)
        )),
    }
}

fn field_problem_description(field: CronField, problem: &CronFieldProblem) -> String {
    let bounds = format!("{} to {}", field.minimum(), field.maximum());
    match problem {
        CronFieldProblem::EmptyField => "is empty".to_owned(),
        CronFieldProblem::RangeNeedsStartAndEnd => {
            "needs exactly one start and one end around \"-\"".to_owned()
        }
        CronFieldProblem::StepNeedsStartAndSize => {
            "needs exactly one start and one step size around \"/\"".to_owned()
        }
        CronFieldProblem::StepSizeIsNotAWholeNumberInRange { size } => format!(
            "has step size \"{size}\", and a step size is a whole number from {} to {}",
            field.minimum().max(1),
            field.maximum()
        ),
        CronFieldProblem::ValueIsNotANumberOrName { value } if field.has_names() => format!(
            "has \"{value}\", which is neither a number from {bounds} nor a three-letter {} name",
            field_name(field)
        ),
        CronFieldProblem::ValueIsNotANumberOrName { value } => {
            format!("has \"{value}\", which is not a number from {bounds}")
        }
        CronFieldProblem::ValueOutOfRange { value } => {
            format!("has {value}, outside the range {bounds}")
        }
        CronFieldProblem::RangeStartsAfterEnd { start, end } => {
            format!("has a range that starts at {start} after its end {end}")
        }
        CronFieldProblem::WildcardAsRangeBound => "uses \"*\" as a range bound".to_owned(),
    }
}
