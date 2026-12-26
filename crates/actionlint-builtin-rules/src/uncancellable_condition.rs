use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::expression_sites::ExpressionSite;
use actionlint_github_actions_expressions::syntax::Expression;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_github_actions_expressions::syntax::LogicalOperator;
use actionlint_project_model::typed_expressions::ConditionOccurrence;
use actionlint_rule_analysis::rule_interface::ProposedEdit;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Condition;
use actionlint_workflow_documents::model::Condition as ConditionValue;
use actionlint_workflow_documents::model::EmbeddedExpression;

/// The Go implementation ships this rule disabled.
///
/// - [`rules.md`, line 1232][uncancellable-condition-disabled]
///
/// [uncancellable-condition-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L1232
pub struct UncancellableCondition;

pub const JOB_RUNS_AFTER_CANCELLATION: RuleCode =
    RuleCode::new("job-runs-after-cancellation", Severity::Warning);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Truth {
    True,
    False,
    Unknown,
}

impl Truth {
    fn of(value: bool) -> Self {
        if value { Self::True } else { Self::False }
    }

    fn negated(self) -> Self {
        match self {
            Self::True => Self::False,
            Self::False => Self::True,
            Self::Unknown => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobStatus {
    Success,
    Failure,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RunState {
    status: JobStatus,
    cancelled: bool,
}

const STATEMENT: &str = "always() keeps this job running after someone cancels the workflow";

const HELP: &str = "only use always() for a job that has to clean up or report after a cancel";

impl Rule for UncancellableCondition {
    type Subject = Condition;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "uncancellable-condition",
        "Report job conditions that call always() and can be true after the workflow is cancelled",
        &[&JOB_RUNS_AFTER_CANCELLATION],
    )
    .disabled_until_the_configuration_enables_it();

    /// The truth of each status function follows `conditionContextTruth` in the Go implementation.
    ///
    /// - [`condition.go`, line 119][condition-context-truth]
    ///
    /// [condition-context-truth]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/workflows/conditions/condition.go#L119
    fn check<'project>(
        &self,
        subject: &ConditionOccurrence<'project>,
        _context: &RuleContext<'project, Condition>,
        report: &mut Reporter,
    ) {
        if subject.site != ExpressionSite::JobCondition {
            return;
        }
        let (embedded, wrapper) = match subject.condition {
            ConditionValue::Implicit(expression) => (expression.as_ref(), Wrapper::Bare),
            ConditionValue::SingleExpression(expression) => {
                (expression.as_ref(), Wrapper::Delimited)
            }
            ConditionValue::Interpolated(_) | ConditionValue::Empty { .. } => return,
        };
        if !embedded.syntax_errors.is_empty() || !ignores_cancellation(&embedded.expression) {
            return;
        }
        let wording = DiagnosticWording::stating(STATEMENT).with_help(HELP);
        match standalone_always_fix(embedded, wrapper) {
            Some(fix) => report.report_with_fix(
                &JOB_RUNS_AFTER_CANCELLATION,
                embedded.delimited_span,
                wording,
                fix,
            ),
            None => report.report(
                &JOB_RUNS_AFTER_CANCELLATION,
                embedded.delimited_span,
                wording,
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wrapper {
    Bare,
    Delimited,
}

fn standalone_always_fix(embedded: &EmbeddedExpression, wrapper: Wrapper) -> Option<ProposedFix> {
    if !is_status_call(&embedded.expression, "always") {
        return None;
    }
    let (span, replacement) = match wrapper {
        Wrapper::Bare => (embedded.delimited_span, "${{ !cancelled() }}"),
        Wrapper::Delimited => (
            embedded.source_span_of(embedded.expression.span)?,
            "!cancelled()",
        ),
    };
    Some(ProposedFix {
        title: "Skip this job when the workflow is cancelled".to_owned(),
        applicability: FixApplicability::NeedsReview,
        edits: vec![ProposedEdit {
            span,
            replacement: replacement.to_owned(),
        }],
    })
}

fn is_status_call(expression: &Expression, name: &str) -> bool {
    matches!(
        &expression.kind,
        ExpressionKind::FunctionCall { function, arguments }
            if arguments.is_empty() && function.spelling.eq_ignore_ascii_case(name)
    )
}

fn ignores_cancellation(expression: &Expression) -> bool {
    let calls_always = expression
        .self_and_descendants_in_preorder()
        .any(|node| is_status_call(node, "always"));
    calls_always
        && [JobStatus::Success, JobStatus::Failure, JobStatus::Other]
            .into_iter()
            .any(|status| {
                truth(
                    expression,
                    RunState {
                        status,
                        cancelled: true,
                    },
                ) != Truth::False
            })
}

fn truth(expression: &Expression, state: RunState) -> Truth {
    match &expression.kind {
        ExpressionKind::NullLiteral => Truth::False,
        ExpressionKind::BooleanLiteral(value) => Truth::of(*value),
        ExpressionKind::IntegerLiteral(value) => Truth::of(*value != 0),
        ExpressionKind::FloatLiteral(value) => Truth::of(*value != 0.0),
        ExpressionKind::StringLiteral(value) => Truth::of(!value.is_empty()),
        ExpressionKind::FunctionCall {
            function,
            arguments,
        } if arguments.is_empty() => match function.case_insensitive_name().as_str() {
            "always" => Truth::True,
            "success" => Truth::of(state.status == JobStatus::Success),
            "failure" => Truth::of(state.status == JobStatus::Failure),
            "cancelled" => Truth::of(state.cancelled),
            _ => Truth::Unknown,
        },
        ExpressionKind::LogicalNot { operand } => truth(operand, state).negated(),
        ExpressionKind::Grouping { inner } => truth(inner, state),
        ExpressionKind::LogicalChain { operator, operands } => {
            let truths: Vec<Truth> = operands
                .iter()
                .map(|operand| truth(operand, state))
                .collect();
            let (deciding, neutral) = match operator {
                LogicalOperator::And => (Truth::False, Truth::True),
                LogicalOperator::Or => (Truth::True, Truth::False),
            };
            if truths.contains(&deciding) {
                deciding
            } else if truths.iter().all(|value| *value == neutral) {
                neutral
            } else {
                Truth::Unknown
            }
        }
        ExpressionKind::FunctionCall { .. }
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::PropertyDereference { .. }
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::MissingAfterSyntaxError => Truth::Unknown,
    }
}
