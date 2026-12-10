use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_semantics::BuiltinFunction;
use actionlint_expression_syntax::{
    ComparisonOperator, Expression as ExpressionTree, ExpressionKind,
};
use actionlint_rule_api::{
    Expression, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_semantic_facts::{ExpressionMeaning, ExpressionOccurrence};

use crate::expression_rule_support::{source_span, subexpressions};
use crate::suspicious_expression_support::{
    ConditionField, condition_field, static_reference_path,
};

pub struct CaseInsensitiveConditions;

pub const CASE_INSENSITIVE_IDENTITY_COMPARISON: RuleCode = RuleCode {
    name: "case-insensitive-identity-comparison",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

const IDENTITY_REFERENCES: [&str; 11] = [
    "github.ref",
    "github.ref_name",
    "github.head_ref",
    "github.base_ref",
    "github.actor",
    "github.triggering_actor",
    "github.event.sender.login",
    "github.event.deployment.environment",
    "github.event.label.name",
    "github.event.pull_request.head.ref",
    "github.event.pull_request.base.ref",
];

impl Rule for CaseInsensitiveConditions {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "case-insensitive-conditions",
        description: "Report a workflow if condition that compares a ref, an identity, a label or \
                      an environment with a string literal",
        codes: &[&CASE_INSENSITIVE_IDENTITY_COMPARISON],
        code_families: &[],
    };

    /// The runner compares strings without case.
    ///
    /// - `==`: [`EvaluationResult.cs`, line 256][equality-ignores-case]
    /// - `startsWith`: [`StartsWith.cs`, line 23][starts-with-ignores-case]
    ///
    /// [equality-ignores-case]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/EvaluationResult.cs#L256
    /// [starts-with-ignores-case]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/Sdk/Functions/StartsWith.cs#L23
    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        match condition_field(subject.site) {
            ConditionField::WorkflowCondition => {}
            ConditionField::CompositeStepCondition | ConditionField::OtherField => return,
        }
        let ExpressionMeaning::Analyzed(_) = &subject.meaning else {
            return;
        };
        for expression in subexpressions(&subject.expression.expression) {
            let Some((left, right)) = compared_operands(expression) else {
                continue;
            };
            if identity_meets_literal(left, right) {
                report.report(
                    &CASE_INSENSITIVE_IDENTITY_COMPARISON,
                    source_span(subject.expression, expression.span),
                    DiagnosticWording::stating(
                        "the comparison ignores case, so case variants of this ref, identity, label or environment also match",
                    )
                    .with_help("compare a value that differs in more than case"),
                );
            }
        }
    }
}

fn compared_operands(expression: &ExpressionTree) -> Option<(&ExpressionTree, &ExpressionTree)> {
    if let ExpressionKind::Comparison {
        operator: ComparisonOperator::Equal | ComparisonOperator::NotEqual,
        left,
        right,
    } = &expression.kind
    {
        return Some((left, right));
    }
    let ExpressionKind::FunctionCall {
        function,
        arguments,
    } = &expression.kind
    else {
        return None;
    };
    let string_function = matches!(
        BuiltinFunction::from_spelling(&function.spelling),
        Some(BuiltinFunction::Contains | BuiltinFunction::StartsWith | BuiltinFunction::EndsWith)
    );
    if string_function && let [first, second] = &arguments[..] {
        return Some((first, second));
    }
    None
}

fn identity_meets_literal(left: &ExpressionTree, right: &ExpressionTree) -> bool {
    let is_identity = |operand: &ExpressionTree| {
        static_reference_path(operand)
            .is_some_and(|path| IDENTITY_REFERENCES.contains(&path.as_str()))
    };
    let is_literal =
        |operand: &ExpressionTree| matches!(operand.kind, ExpressionKind::StringLiteral(_));
    is_identity(left) && is_literal(right) || is_identity(right) && is_literal(left)
}
