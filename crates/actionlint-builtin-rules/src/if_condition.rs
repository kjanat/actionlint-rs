use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_github_actions_expressions::constant_condition_truth::{
    ConditionTruth, constant_condition_truth,
};
use actionlint_project_model::typed_expressions::ConditionOccurrence;
use actionlint_rule_analysis::rule_interface::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_rule_analysis::subjects::Condition;
use actionlint_workflow_documents::model::{
    Condition as ConditionValue, EmbeddedExpression, InterpolatedSegment,
};

pub struct IfCondition;

pub const TEXT_AROUND_EXPRESSION: RuleCode =
    RuleCode::new("text-around-expression", Severity::Error);

pub const CONSTANT_TRUE_CONDITION: RuleCode =
    RuleCode::new("constant-true-condition", Severity::Warning);

pub const CONSTANT_FALSE_CONDITION: RuleCode =
    RuleCode::new("constant-false-condition", Severity::Warning);

impl Rule for IfCondition {
    type Subject = Condition;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "if-cond",
        "Report conditions that always evaluate to true or false",
        &[
            &TEXT_AROUND_EXPRESSION,
            &CONSTANT_TRUE_CONDITION,
            &CONSTANT_FALSE_CONDITION,
        ],
    );

    fn check<'project>(
        &self,
        subject: &ConditionOccurrence<'project>,
        _context: &RuleContext<'project, Condition>,
        report: &mut Reporter,
    ) {
        match subject.condition {
            ConditionValue::Interpolated(text) => {
                let has_text_outside = text.segments.iter().any(|segment| match segment {
                    InterpolatedSegment::Text(text) => !text.value.is_empty(),
                    InterpolatedSegment::Expression(_) => false,
                });
                if has_text_outside {
                    report.report(
                        &TEXT_AROUND_EXPRESSION,
                        text.span,
                        DiagnosticWording::stating(
                            "the condition is always true because text outside ${{ }} turns it into a non-empty string",
                        )
                        .with_help("put the whole condition inside ${{ }}"),
                    );
                }
            }
            ConditionValue::SingleExpression(expression) | ConditionValue::Implicit(expression) => {
                report_constant(expression, report);
            }
            ConditionValue::Empty { .. } => {}
        }
    }
}

fn report_constant(expression: &EmbeddedExpression, report: &mut Reporter) {
    if !expression.syntax_errors.is_empty() {
        return;
    }
    match constant_condition_truth(&expression.expression) {
        ConditionTruth::AlwaysTrue => report.report(
            &CONSTANT_TRUE_CONDITION,
            expression.delimited_span,
            DiagnosticWording::stating("the condition is always true").with_help("remove it"),
        ),
        ConditionTruth::AlwaysFalse => report.report(
            &CONSTANT_FALSE_CONDITION,
            expression.delimited_span,
            DiagnosticWording::stating(
                "the condition is always false, so what it guards never runs",
            ),
        ),
        ConditionTruth::DecidedAtRuntime => {}
    }
}
