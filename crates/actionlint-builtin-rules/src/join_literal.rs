use actionlint_diagnostic::Severity;
use actionlint_expression_syntax::ExpressionKind;
use actionlint_rule_api::{Expression, Reporter, Rule, RuleCode, RuleContext, RuleMetadata};
use actionlint_semantic_facts::ExpressionOccurrence;

use crate::expression_rule_support::{evaluated_subexpressions, source_span};

pub struct JoinLiteral;

pub const JOIN_OF_STRING_LITERAL: RuleCode = RuleCode {
    name: "join-of-string-literal",
    default_severity: Severity::Information,
};

impl Rule for JoinLiteral {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "join-literal",
        description: "Report join() calls whose first argument is a string literal",
        codes: &[&JOIN_OF_STRING_LITERAL],
    };

    // join() returns a string argument unchanged at upstream/actions-runner src/Sdk/Expressions/Sdk/Functions/Join.cs.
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
            if function.case_insensitive_name() != "join" || !(1..=2).contains(&arguments.len()) {
                continue;
            }
            let Some(first) = arguments.first() else {
                continue;
            };
            if let ExpressionKind::StringLiteral(_) = first.kind {
                report.report(
                    &JOIN_OF_STRING_LITERAL,
                    source_span(subject.expression, first.span),
                    "join() returns this string literal unchanged, so names inside the quotes stay text and the separator joins nothing; remove the call, or use format()",
                );
            }
        }
    }
}
