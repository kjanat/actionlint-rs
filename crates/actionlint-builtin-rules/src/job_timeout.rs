use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::ProposedEdit;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Job;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::Job as JobDeclaration;
use actionlint_workflow_documents::model::JobKind;
use actionlint_workflow_documents::model::Templated;

use crate::source_text_edits::editable_source_text;
use crate::source_text_edits::report_with_fix_when_available;

/// The Go implementation ships this rule disabled.
///
/// - [`rules.md`, line 681][job-timeout-disabled]
///
/// [job-timeout-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L681
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct JobTimeout {
    pub limits: JobTimeoutLimits,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeoutMinutes(f64);

impl Eq for TimeoutMinutes {}

impl TimeoutMinutes {
    pub fn new(minutes: f64) -> Option<Self> {
        (minutes.is_finite() && minutes > 0.0).then_some(Self(minutes))
    }

    pub fn minutes(self) -> f64 {
        self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct JobTimeoutLimits {
    minimum: Option<TimeoutMinutes>,
    maximum: Option<TimeoutMinutes>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeoutMinimumAboveMaximum {
    pub minimum: TimeoutMinutes,
    pub maximum: TimeoutMinutes,
}

impl JobTimeoutLimits {
    pub fn new(
        minimum: Option<TimeoutMinutes>,
        maximum: Option<TimeoutMinutes>,
    ) -> Result<Self, TimeoutMinimumAboveMaximum> {
        match (minimum, maximum) {
            (Some(minimum), Some(maximum)) if minimum.minutes() > maximum.minutes() => {
                Err(TimeoutMinimumAboveMaximum { minimum, maximum })
            }
            (Some(_) | None, Some(_) | None) => Ok(Self { minimum, maximum }),
        }
    }
}

pub const JOB_WITHOUT_TIMEOUT: RuleCode = RuleCode::new("job-without-timeout", Severity::Error);

pub const TIMEOUT_BELOW_CONFIGURED_MINIMUM: RuleCode =
    RuleCode::new("timeout-below-configured-minimum", Severity::Error);

pub const TIMEOUT_ABOVE_CONFIGURED_MAXIMUM: RuleCode =
    RuleCode::new("timeout-above-configured-maximum", Severity::Error);

impl Rule for JobTimeout {
    type Subject = Job;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "job-timeout",
        "Require timeout-minutes on every job that runs steps, within configured bounds",
        &[
            &JOB_WITHOUT_TIMEOUT,
            &TIMEOUT_BELOW_CONFIGURED_MINIMUM,
            &TIMEOUT_ABOVE_CONFIGURED_MAXIMUM,
        ],
    )
    .disabled_until_the_configuration_enables_it();

    /// A job without timeout-minutes runs for up to 360 minutes:
    /// <https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#jobsjob_idtimeout-minutes>
    fn check<'project>(
        &self,
        subject: &&'project JobDeclaration,
        context: &RuleContext<'project, Job>,
        report: &mut Reporter,
    ) {
        let JobKind::StepRunning(job) = &subject.kind else {
            return;
        };
        if job.steps.is_none() {
            return;
        }
        match &job.timeout_minutes {
            None => {}
            Some(Templated::Literal(timeout)) => {
                self.report_timeout_outside_the_limits(
                    context,
                    subject,
                    timeout.value,
                    timeout.span,
                    report,
                );
                return;
            }
            Some(Templated::SingleExpression(_) | Templated::Interpolated(_)) => return,
        }
        report.report(
            &JOB_WITHOUT_TIMEOUT,
            subject.id.span,
            DiagnosticWording::stating(format!(
                "job \"{}\" has no timeout-minutes, so only GitHub's own limit stops it",
                subject.id.value
            )),
        );
    }
}

impl JobTimeout {
    fn report_timeout_outside_the_limits(
        &self,
        context: &RuleContext<'_, Job>,
        job: &JobDeclaration,
        timeout: f64,
        span: Span,
        report: &mut Reporter,
    ) {
        let job_name = &job.id.value;
        let set_to_the_bound = |bound: f64| {
            let written = editable_source_text(context, span)?;
            (written.parse::<f64>().ok() == Some(timeout)).then(|| ProposedFix {
                title: format!("Replace \"{written}\" with \"{bound}\""),
                applicability: FixApplicability::NeedsReview,
                edits: vec![ProposedEdit {
                    span,
                    replacement: bound.to_string(),
                }],
            })
        };
        if let Some(minimum) = self.limits.minimum
            && timeout < minimum.minutes()
        {
            let minimum = minimum.minutes();
            report_with_fix_when_available(
                report,
                &TIMEOUT_BELOW_CONFIGURED_MINIMUM,
                span,
                DiagnosticWording::stating(format!(
                    "job \"{job_name}\" has timeout-minutes {timeout}, your minimum is {minimum}"
                )),
                set_to_the_bound(minimum),
            );
        }
        if let Some(maximum) = self.limits.maximum
            && timeout > maximum.minutes()
        {
            let maximum = maximum.minutes();
            report_with_fix_when_available(
                report,
                &TIMEOUT_ABOVE_CONFIGURED_MAXIMUM,
                span,
                DiagnosticWording::stating(format!(
                    "job \"{job_name}\" has timeout-minutes {timeout}, your maximum is {maximum}"
                )),
                set_to_the_bound(maximum),
            );
        }
    }
}
