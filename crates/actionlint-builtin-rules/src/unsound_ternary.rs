use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_syntax::{Expression as ExpressionNode, ExpressionKind, LogicalOperator};
use actionlint_rule_api::{
    Expression, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_semantic_facts::ExpressionOccurrence;

use crate::expression_rule_support::{source_span, subexpressions};

pub struct UnsoundTernary;

pub const FALSY_MIDDLE_OPERAND: RuleCode = RuleCode {
    name: "falsy-middle-operand",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Truthiness {
    Truthy,
    Falsy,
    Unknown,
}

impl Truthiness {
    fn of_bool(truthy: bool) -> Self {
        if truthy { Self::Truthy } else { Self::Falsy }
    }
}

impl Rule for UnsoundTernary {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "unsound-ternary",
        description: "Report a && b || c expressions whose b is always falsy",
        codes: &[&FALSY_MIDDLE_OPERAND],
        code_families: &[],
    };

    /// `&&` returns its first falsy operand and `||` its first truthy one in the runner.
    ///
    /// - `&&`: [`And.cs`, lines 41 to 47][and]
    /// - `||`: [`Or.cs`, lines 41 to 50][or]
    ///
    /// [and]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/And.cs#L41-L47
    /// [or]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/Or.cs#L41-L50
    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        for node in subexpressions(&subject.expression.expression) {
            let ExpressionKind::LogicalChain {
                operator: LogicalOperator::Or,
                operands,
            } = &node.kind
            else {
                continue;
            };
            let Some(ExpressionKind::LogicalChain {
                operator: LogicalOperator::And,
                operands: conjunction,
            }) = operands.first().map(|first| &unwrapped(first).kind)
            else {
                continue;
            };
            let Some(middle) = conjunction.last() else {
                continue;
            };
            if conjunction.len() >= 2 && truthiness(middle) == Truthiness::Falsy {
                report.report(
                    &FALSY_MIDDLE_OPERAND,
                    source_span(subject.expression, middle.span),
                    DiagnosticWording::stating(
                        "the middle operand of a && b || c is always falsy, so the expression always yields the fallback c",
                    )
                    .with_help("use case(), or give b a truthy value"),
                );
            }
        }
    }
}

fn unwrapped(mut expression: &ExpressionNode) -> &ExpressionNode {
    while let ExpressionKind::Grouping { inner } = &expression.kind {
        expression = inner;
    }
    expression
}

fn truthiness(expression: &ExpressionNode) -> Truthiness {
    match &expression.kind {
        ExpressionKind::NullLiteral => Truthiness::Falsy,
        ExpressionKind::BooleanLiteral(value) => Truthiness::of_bool(*value),
        ExpressionKind::IntegerLiteral(value) => Truthiness::of_bool(*value != 0),
        ExpressionKind::FloatLiteral(value) => {
            Truthiness::of_bool(*value != 0.0 && !value.is_nan())
        }
        ExpressionKind::StringLiteral(text) => Truthiness::of_bool(!text.is_empty()),
        ExpressionKind::Grouping { inner } => truthiness(inner),
        ExpressionKind::LogicalNot { operand } => match truthiness(operand) {
            Truthiness::Truthy => Truthiness::Falsy,
            Truthiness::Falsy => Truthiness::Truthy,
            Truthiness::Unknown => Truthiness::Unknown,
        },
        ExpressionKind::LogicalChain { operator, operands } => {
            let short_circuit = match operator {
                LogicalOperator::And => Truthiness::Falsy,
                LogicalOperator::Or => Truthiness::Truthy,
            };
            let mut all_known = true;
            let mut last = Truthiness::Unknown;
            for operand in operands {
                last = truthiness(operand);
                if last == short_circuit {
                    return if all_known {
                        short_circuit
                    } else {
                        Truthiness::Unknown
                    };
                }
                all_known &= last != Truthiness::Unknown;
            }
            if all_known { last } else { Truthiness::Unknown }
        }
        ExpressionKind::ContextAccess(_)
        | ExpressionKind::PropertyDereference { .. }
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::MissingAfterSyntaxError => Truthiness::Unknown,
    }
}
