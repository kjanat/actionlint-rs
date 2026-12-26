use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::ScheduleTrigger;
use actionlint_workflow_documents::model::ScheduleEntry;

use crate::cron_expression::CronExpressionProblem;
use crate::cron_expression::CronField;
use crate::cron_expression::CronFieldProblem;
use crate::cron_expression::parse_cron_expression;
use crate::source_text_edits::close_spelling_rename;
use crate::source_text_edits::misspelled_or_else;
use crate::source_text_edits::report_with_fix_when_available;

pub struct CronSchedule;

/// The workflow parser in the language services rejects an invalid cron expression.
///
/// - [`events.ts`, line 164][invalid-cron-expression]
///
/// [invalid-cron-expression]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/events.ts#L164
pub const INVALID_CRON_EXPRESSION: RuleCode =
    RuleCode::new("invalid-cron-expression", Severity::Error)
        .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

pub const SCHEDULE_MORE_FREQUENT_THAN_FIVE_MINUTES: RuleCode = RuleCode::new(
    "schedule-more-frequent-than-five-minutes",
    Severity::Warning,
);

/// GitHub rejects a workflow file with an unknown schedule time zone, such as
/// `timezone: Not/A/Timezone`, at load.
pub const UNKNOWN_TIME_ZONE: RuleCode = RuleCode::new("unknown-time-zone", Severity::Error)
    .rejected_by_github(GithubRejection::WhenGithubLoadsTheFile);

const SHORTEST_SCHEDULE_INTERVAL_IN_MINUTES: u32 = 5;

impl Rule for CronSchedule {
    type Subject = ScheduleTrigger;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "cron-schedule",
        "Validate the cron expression and the time zone of each schedule trigger",
        &[
            &INVALID_CRON_EXPRESSION,
            &SCHEDULE_MORE_FREQUENT_THAN_FIVE_MINUTES,
            &UNKNOWN_TIME_ZONE,
        ],
    );

    fn check<'project>(
        &self,
        subject: &&'project ScheduleEntry,
        context: &RuleContext<'project, ScheduleTrigger>,
        report: &mut Reporter,
    ) {
        if let Some(time_zone) = &subject.timezone
            && !time_zone.value.is_empty()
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
                misspelled_or_else(&time_zone.value, jiff_tzdb::available(), || {
                    DiagnosticWording::stating(format!(
                        "time zone \"{}\" is unknown",
                        time_zone.value
                    ))
                    .with_help("use a name from the IANA time zone database")
                }),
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
                            "\"{}\" has runs {} apart. The minimum interval is {SHORTEST_SCHEDULE_INTERVAL_IN_MINUTES} minutes",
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
            "\"{expression}\" has {found} fields, a schedule needs 5"
        ))
        .with_help("write minute, hour, day of month, month and day of week"),
        CronExpressionProblem::InvalidField {
            field,
            text,
            problem,
        } => DiagnosticWording::stating(format!(
            "{} field \"{text}\" {}",
            field_name(*field),
            field_problem_description(*field, text, problem)
        )),
    }
}

fn field_problem_description(field: CronField, text: &str, problem: &CronFieldProblem) -> String {
    let is_or_has = |value: &str| {
        if value == text {
            "is".to_owned()
        } else {
            format!("has \"{value}\", which is")
        }
    };
    let bounds = format!("{} to {}", field.minimum(), field.maximum());
    match problem {
        CronFieldProblem::EmptyField => "is empty".to_owned(),
        CronFieldProblem::RangeNeedsStartAndEnd => {
            "needs one start and one end around \"-\"".to_owned()
        }
        CronFieldProblem::StepNeedsStartAndSize => {
            "needs one start and one step around \"/\"".to_owned()
        }
        CronFieldProblem::StepSizeIsNotAWholeNumberInRange { size } => format!(
            "has step \"{size}\", a step is a whole number from {} to {}",
            field.minimum().max(1),
            field.maximum()
        ),
        CronFieldProblem::ValueIsNotANumberOrName { value } if field.has_names() => format!(
            "{} neither a number from {bounds} nor a three-letter {} name",
            is_or_has(value),
            field_name(field)
        ),
        CronFieldProblem::ValueIsNotANumberOrName { value } => {
            format!("{} not a number from {bounds}", is_or_has(value))
        }
        CronFieldProblem::ValueOutOfRange { value } => {
            let is_the_whole_field = text.bytes().all(|byte| byte.is_ascii_digit());
            let subject = if is_the_whole_field {
                "is".to_owned()
            } else if *value == u64::MAX {
                "has a number that is".to_owned()
            } else {
                is_or_has(&value.to_string())
            };
            format!("{subject} outside the range {bounds}")
        }
        CronFieldProblem::RangeStartsAfterEnd { start, end } => {
            format!("starts at {start} and ends before that, at {end}")
        }
        CronFieldProblem::WildcardAsRangeBound => "can't have \"*\" in a range".to_owned(),
    }
}
