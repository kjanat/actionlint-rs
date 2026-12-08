use actionlint_diagnostic::Severity;
use actionlint_expression_syntax::ExpressionKind;
use actionlint_rule_api::{Expression, Reporter, Rule, RuleCode, RuleContext, RuleMetadata};
use actionlint_semantic_facts::ExpressionOccurrence;

use crate::expression_rule_support::{evaluated_subexpressions, source_span};

pub struct SwappedStartsWithEndsWithArguments;

pub const LITERAL_SEARCHED_FOR_COMPUTED_AFFIX: RuleCode = RuleCode {
    name: "literal-searched-for-computed-affix",
    default_severity: Severity::Warning,
};

impl Rule for SwappedStartsWithEndsWithArguments {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "swapped-startswith-endswith-arguments",
        description: "Report startsWith() and endsWith() calls that search a string literal for a computed value",
        codes: &[&LITERAL_SEARCHED_FOR_COMPUTED_AFFIX],
    };

    // Both functions search their first argument at upstream/actions-runner src/Sdk/Expressions/Sdk/Functions/StartsWith.cs and EndsWith.cs.
    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        for node in evaluated_subexpressions(&subject.expression.expression) {
            let ExpressionKind::FunctionCall {
                function,
                arguments,
            } = &node.kind
            else {
                continue;
            };
            let (position, affix) = match function.case_insensitive_name().as_str() {
                "startswith" => ("starts", "prefix"),
                "endswith" => ("ends", "suffix"),
                _ => continue,
            };
            let [searched, value] = arguments.as_slice() else {
                continue;
            };
            let ExpressionKind::StringLiteral(literal) = &searched.kind else {
                continue;
            };
            if is_literal(&value.kind) {
                continue;
            }
            report.report(
                &LITERAL_SEARCHED_FOR_COMPUTED_AFFIX,
                source_span(subject.expression, node.span),
                format!(
                    "{}() tests whether the string literal \"{literal}\" {position} with the second argument; to test the second argument for the {affix} \"{literal}\", swap the arguments",
                    function.spelling
                ),
            );
        }
    }
}

fn is_literal(kind: &ExpressionKind) -> bool {
    matches!(
        kind,
        ExpressionKind::StringLiteral(_)
            | ExpressionKind::IntegerLiteral(_)
            | ExpressionKind::FloatLiteral(_)
            | ExpressionKind::BooleanLiteral(_)
            | ExpressionKind::NullLiteral
    )
}
