use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::syntax::Expression as ExpressionTree;
use actionlint_github_actions_expressions::type_inference::ExpressionAnalysis;
use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_project_model::typed_expressions::ExpressionMeaning;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_project_model::typed_expressions::ExpressionPlacement;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Expression;

use crate::expression_rule_support::quoted_part_of;
use crate::expression_rule_support::source_span;
use crate::suspicious_expression_support::ConditionField;
use crate::suspicious_expression_support::condition_field;
use crate::suspicious_expression_support::static_reference_path;
use crate::suspicious_expression_support::subexpression_type;

/// The Go implementation ships this rule disabled.
///
/// - [`rules.md`, line 1177][string-conditions-disabled]
///
/// [string-conditions-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L1177
pub struct StringConditions;

pub const BARE_STRING_CONDITION: RuleCode =
    RuleCode::new("bare-string-condition", Severity::Warning);

/// Webhook payloads hold these text fields even where no event schema types them.
///
/// - [`condition-values-check.go`, lines 48 to 53][documented-text-fields]
///
/// [documented-text-fields]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/suspicious/condition-values-check.go#L48-L53
pub(crate) const DOCUMENTED_EVENT_TEXT_FIELDS: [&str; 7] = [
    "github.event.comment.body",
    "github.event.issue.title",
    "github.event.issue.body",
    "github.event.pull_request.title",
    "github.event.pull_request.body",
    "github.event.deployment.environment",
    "github.event.label.name",
];

impl Rule for StringConditions {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "string-conditions",
        "Report an if condition that is a bare string reference",
        &[&BARE_STRING_CONDITION],
    )
    .disabled_until_the_configuration_enables_it();

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        match condition_field(subject.site) {
            ConditionField::WorkflowCondition | ConditionField::CompositeStepCondition => {}
            ConditionField::OtherField => return,
        }
        match subject.placement {
            ExpressionPlacement::WholeValue | ExpressionPlacement::ImplicitCondition => {}
            ExpressionPlacement::PartOfInterpolatedText
            | ExpressionPlacement::MappingKey
            | ExpressionPlacement::InsertedMappingValue => return,
        }
        let ExpressionMeaning::Analyzed(analysis) = &subject.meaning else {
            return;
        };
        let root = &subject.expression.expression;
        if is_string_reference(analysis, root) {
            report.report(
                &BARE_STRING_CONDITION,
                source_span(subject.expression, root.span),
                DiagnosticWording::stating(format!(
                    "{} is true for every text except an empty one, also for \"false\" and \"0\"",
                    quoted_part_of(subject.expression, root.span)
                ))
                .with_help(
                    "compare it with '' to test for any text, or with 'true' to test for true",
                ),
            );
        }
    }
}

pub(crate) fn is_string_reference(
    analysis: &ExpressionAnalysis,
    expression: &ExpressionTree,
) -> bool {
    let Some(path) = static_reference_path(expression) else {
        return false;
    };
    matches!(subexpression_type(analysis, expression), ValueType::String)
        || DOCUMENTED_EVENT_TEXT_FIELDS.contains(&path.as_str())
}
