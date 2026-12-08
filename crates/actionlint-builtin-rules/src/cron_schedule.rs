use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, ScheduleTrigger,
};
use actionlint_workflow_model::ScheduleEntry;

use crate::cron_expression::{
    CronExpressionProblem, CronField, CronFieldProblem, parse_cron_expression,
};

pub struct CronSchedule;

// The workflow parser rejects an invalid cron expression at upstream/actions-languageservices workflow-parser/src/model/converter/events.ts:164.
pub const INVALID_CRON_EXPRESSION: RuleCode = RuleCode {
    name: "invalid-cron-expression",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup,
};

pub const SCHEDULE_MORE_FREQUENT_THAN_FIVE_MINUTES: RuleCode = RuleCode {
    name: "schedule-more-frequent-than-five-minutes",
    default_severity: Severity::Warning,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

// GitHub rejected the schedule time zone Not/A/Timezone in run 48074538802.
pub const UNKNOWN_TIME_ZONE: RuleCode = RuleCode {
    name: "unknown-time-zone",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup,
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
    };

    fn check<'project>(
        &self,
        subject: &&'project ScheduleEntry,
        _context: &RuleContext<'project, ScheduleTrigger>,
        report: &mut Reporter,
    ) {
        if let Some(time_zone) = &subject.timezone
            && !jiff_tzdb::available().any(|name| name == time_zone.value)
        {
            report.report(
                &UNKNOWN_TIME_ZONE,
                time_zone.span,
                format!(
                    "time zone \"{}\" is unknown; name an IANA time zone such as \"Europe/Amsterdam\"",
                    time_zone.value
                ),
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
                            "cron expression \"{}\" runs {} apart at its closest; GitHub runs scheduled workflows at most once every {SHORTEST_SCHEDULE_INTERVAL_IN_MINUTES} minutes",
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

fn invalid_expression_message(expression: &str, problem: &CronExpressionProblem) -> String {
    match problem {
        CronExpressionProblem::WrongFieldCount { found } => format!(
            "cron expression \"{expression}\" has {found} fields separated by spaces; a schedule needs 5: minute, hour, day of month, month and day of week"
        ),
        CronExpressionProblem::InvalidField {
            field,
            text,
            problem,
        } => format!(
            "{} field \"{text}\" of cron expression \"{expression}\" {}",
            field_name(*field),
            field_problem_description(*field, problem)
        ),
    }
}

fn field_problem_description(field: CronField, problem: &CronFieldProblem) -> String {
    let bounds = format!("{} to {}", field.minimum(), field.maximum());
    match problem {
        CronFieldProblem::EmptyField => "is empty".to_owned(),
        CronFieldProblem::EmptyListItem => {
            "has an empty item in its comma-separated list".to_owned()
        }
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
