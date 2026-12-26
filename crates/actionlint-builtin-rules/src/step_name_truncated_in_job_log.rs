use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Step;
use actionlint_workflow_documents::model::Step as StepDeclaration;
use actionlint_workflow_documents::model::Templated;
use unicode_width::UnicodeWidthStr;

/// The Go implementation ships this rule disabled.
///
/// - [`rules.md`, line 1146][step-name-truncated-disabled]
///
/// [step-name-truncated-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L1146
pub struct StepNameTruncatedInJobLog;

pub const STEP_NAME_WIDER_THAN_JOB_LOG_LINE: RuleCode =
    RuleCode::new("step-name-wider-than-job-log-line", Severity::Information);

/// The job log page shows about 73 columns of a step name in a 1012 px window, as measured for
/// `StepNameColumnsVisibleInJobLogWithoutTruncation` in the Go implementation.
///
/// - [`step-name-truncated-in-job-log.go`, lines 15 to 16][visible-columns]
///
/// [visible-columns]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/conventions/step-name-truncated-in-job-log.go#L15-L16
const VISIBLE_STEP_NAME_COLUMNS: usize = 73;

impl Rule for StepNameTruncatedInJobLog {
    type Subject = Step;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "step-name-truncated-in-job-log",
        "Report step names wider than the job log page shows on one line",
        &[&STEP_NAME_WIDER_THAN_JOB_LOG_LINE],
    )
    .disabled_until_the_configuration_enables_it();

    fn check<'project>(
        &self,
        subject: &&'project StepDeclaration,
        _context: &RuleContext<'project, Step>,
        report: &mut Reporter,
    ) {
        let Some(Templated::Literal(name)) = &subject.name else {
            return;
        };
        let collapsed = name
            .value
            .split([' ', '\t', '\n', '\u{c}', '\r'])
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let columns = collapsed.width();
        if columns > VISIBLE_STEP_NAME_COLUMNS {
            report.report(
                &STEP_NAME_WIDER_THAN_JOB_LOG_LINE,
                name.span,
                DiagnosticWording::stating(format!(
                    "step name is {columns} columns wide, the log cuts it at {VISIBLE_STEP_NAME_COLUMNS}"
                )),
            );
        }
    }
}
