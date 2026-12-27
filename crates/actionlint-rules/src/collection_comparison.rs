use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::syntax::ComparisonOperator;
use actionlint_github_actions_expressions::syntax::Expression as ExpressionTree;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_project_model::typed_expressions::ExpressionMeaning;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Expression;

use crate::expression_rule_support::evaluated_subexpressions;
use crate::expression_rule_support::quoted_part_of;
use crate::expression_rule_support::source_span;

pub struct CollectionComparison;

pub const COLLECTION_IDENTITY_COMPARISON: RuleCode =
    RuleCode::new("collection-identity-comparison", Severity::Warning);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CollectionKind {
    Object,
    Array,
}

impl Rule for CollectionComparison {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "collection-comparison",
        "Report == and != between two objects or two arrays",
        &[&COLLECTION_IDENTITY_COMPARISON],
    );

    /// The runner compares objects and arrays by reference.
    ///
    /// - [`EvaluationResult.cs`, line 267][reference-equals]
    ///
    /// [reference-equals]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/EvaluationResult.cs#L267
    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        let ExpressionMeaning::Analyzed(analysis) = &subject.meaning else {
            return;
        };
        for expression in evaluated_subexpressions(&subject.expression.expression) {
            let ExpressionKind::Comparison {
                operator: ComparisonOperator::Equal | ComparisonOperator::NotEqual,
                left,
                right,
            } = &expression.kind
            else {
                continue;
            };
            let kind_of = |operand: &ExpressionTree| match analysis.type_of_subexpression(operand) {
                Some(ValueType::Object(_)) => Some(CollectionKind::Object),
                Some(ValueType::Array(_)) => Some(CollectionKind::Array),
                _ => None,
            };
            let (Some(left_kind), Some(right_kind)) = (kind_of(left), kind_of(right)) else {
                continue;
            };
            let same_reference =
                reference_path(left).is_some_and(|path| Some(path) == reference_path(right));
            if left_kind != right_kind || same_reference {
                continue;
            }
            report.report(
                &COLLECTION_IDENTITY_COMPARISON,
                source_span(subject.expression, expression.span),
                DiagnosticWording::stating(format!(
                    "{} doesn't look at the contents, two {} with the same contents aren't equal",
                    quoted_part_of(subject.expression, expression.span),
                    match left_kind {
                        CollectionKind::Object => "objects",
                        CollectionKind::Array => "arrays",
                    }
                ))
                .with_help("compare the fields or items you care about"),
            );
        }
    }
}

fn reference_path(expression: &ExpressionTree) -> Option<Vec<String>> {
    match &expression.kind {
        ExpressionKind::Grouping { inner } => reference_path(inner),
        ExpressionKind::ContextAccess(context) => Some(vec![context.case_insensitive_name()]),
        ExpressionKind::PropertyDereference { receiver, property } => {
            let mut path = reference_path(receiver)?;
            path.push(property.case_insensitive_name());
            Some(path)
        }
        ExpressionKind::IndexAccess { operand, index } => {
            let mut path = reference_path(operand)?;
            match &index.kind {
                ExpressionKind::StringLiteral(key) => path.push(key.to_ascii_lowercase()),
                ExpressionKind::IntegerLiteral(position) => path.push(format!("[{position}]")),
                ExpressionKind::NullLiteral
                | ExpressionKind::BooleanLiteral(_)
                | ExpressionKind::FloatLiteral(_)
                | ExpressionKind::ContextAccess(_)
                | ExpressionKind::PropertyDereference { .. }
                | ExpressionKind::IndexAccess { .. }
                | ExpressionKind::ObjectFilter { .. }
                | ExpressionKind::FunctionCall { .. }
                | ExpressionKind::LogicalNot { .. }
                | ExpressionKind::Comparison { .. }
                | ExpressionKind::LogicalChain { .. }
                | ExpressionKind::Grouping { .. }
                | ExpressionKind::MissingAfterSyntaxError => return None,
            }
            Some(path)
        }
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}
