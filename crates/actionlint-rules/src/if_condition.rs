use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::constant_condition_truth::ConditionTruth;
use actionlint_github_actions_expressions::constant_condition_truth::constant_condition_truth;
use actionlint_github_actions_expressions::syntax::parse_expression;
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
use actionlint_workflow_documents::model::InterpolatedSegment;
use actionlint_workflow_documents::model::InterpolatedText;

use crate::expression_rule_support::quoted_part_of;
use crate::source_text_edits::editable_source_text;
use crate::source_text_edits::help_without_a_fix;
use crate::source_text_edits::report_with_fix_when_available;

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
        context: &RuleContext<'project, Condition>,
        report: &mut Reporter,
    ) {
        match subject.condition {
            ConditionValue::Interpolated(text) => {
                let has_text_outside = text.segments.iter().any(|segment| match segment {
                    InterpolatedSegment::Text(text) => !text.value.is_empty(),
                    InterpolatedSegment::Expression(_) => false,
                });
                if has_text_outside {
                    let fix = whole_condition_in_one_expression(context, text);
                    report_with_fix_when_available(
                        report,
                        &TEXT_AROUND_EXPRESSION,
                        text.span,
                        help_without_a_fix(
                            DiagnosticWording::stating(
                                "this condition is always true, because of the text outside ${{ }}",
                            ),
                            "put the whole condition inside ${{ }}",
                            fix.as_ref(),
                        ),
                        fix,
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

/// The condition with its operators moved inside `${{ }}`, when the text around the expressions
/// joins them to one valid expression.
fn whole_condition_in_one_expression(
    context: &RuleContext<'_, Condition>,
    text: &InterpolatedText,
) -> Option<ProposedFix> {
    let written = editable_source_text(context, text.span)?;
    let mut as_written = String::new();
    let mut joined = String::new();
    for segment in &text.segments {
        match segment {
            InterpolatedSegment::Text(literal) => {
                as_written.push_str(&literal.value);
                joined.push_str(&literal.value);
            }
            InterpolatedSegment::Expression(expression) => {
                as_written.push_str(&format!("${{{{{}}}}}", expression.text));
                let inner = expression.text.trim();
                let is_one_operand = inner.chars().all(|character| {
                    character.is_ascii_alphanumeric() || "._-".contains(character)
                });
                if is_one_operand {
                    joined.push_str(inner);
                } else {
                    joined.push_str(&format!("({inner})"));
                }
            }
        }
    }
    let joined = joined.trim();
    if written != as_written || !parse_expression(joined).errors.is_empty() {
        return None;
    }
    Some(ProposedFix {
        title: "Put the whole condition inside ${{ }}".to_owned(),
        applicability: FixApplicability::NeedsReview,
        edits: vec![ProposedEdit {
            span: text.span,
            replacement: format!("${{{{ {joined} }}}}"),
        }],
    })
}

fn report_constant(expression: &EmbeddedExpression, report: &mut Reporter) {
    if !expression.syntax_errors.is_empty() {
        return;
    }
    match constant_condition_truth(&expression.expression) {
        ConditionTruth::AlwaysTrue => report.report(
            &CONSTANT_TRUE_CONDITION,
            expression.delimited_span,
            DiagnosticWording::stating(format!(
                "{} is always true",
                quoted_part_of(expression, expression.expression.span)
            )),
        ),
        ConditionTruth::AlwaysFalse => report.report(
            &CONSTANT_FALSE_CONDITION,
            expression.delimited_span,
            format!(
                "{} is always false, so this never runs",
                quoted_part_of(expression, expression.expression.span)
            ),
        ),
        ConditionTruth::DecidedAtRuntime => {}
    }
}
