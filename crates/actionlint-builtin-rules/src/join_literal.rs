use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::FixApplicability;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_rule_analysis::rule_interface::ProposedEdit;
use actionlint_rule_analysis::rule_interface::ProposedFix;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Expression;

use crate::expression_rule_support::evaluated_subexpressions;
use crate::expression_rule_support::quoted_part_of;
use crate::expression_rule_support::source_span;
use crate::expression_rule_support::verbatim_expression_text;

const JOIN_LITERAL_HELP: &str = "format() puts values into a string";

/// The Go implementation ships this rule disabled.
///
/// - [`rules.md`, line 691][join-literal-disabled]
///
/// [join-literal-disabled]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/rules.md#L691
pub struct JoinLiteral;

pub const JOIN_OF_STRING_LITERAL: RuleCode =
    RuleCode::new("join-of-string-literal", Severity::Information);

impl Rule for JoinLiteral {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "join-literal",
        "Report join() calls whose first argument is a string literal",
        &[&JOIN_OF_STRING_LITERAL],
    )
    .disabled_until_the_configuration_enables_it();

    /// In the runner, `join()` returns a string argument unchanged.
    ///
    /// - [`Join.cs`, lines 65 to 67][join-primitive]
    ///
    /// [join-primitive]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Functions/Join.cs#L65-L67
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
                let span = source_span(subject.expression, first.span);
                let call = verbatim_expression_text(subject.expression, node.span);
                let literal = verbatim_expression_text(subject.expression, first.span);
                let wording = DiagnosticWording::stating(format!(
                    "join() does nothing here, {} is already one string",
                    quoted_part_of(subject.expression, first.span)
                ))
                .with_help(JOIN_LITERAL_HELP);
                match call.zip(literal) {
                    Some((call, literal)) => report.report_with_fix(
                        &JOIN_OF_STRING_LITERAL,
                        span,
                        wording,
                        ProposedFix {
                            title: "Replace the join() call with its string literal".to_owned(),
                            applicability: FixApplicability::Safe,
                            edits: vec![ProposedEdit {
                                span: call.source_span,
                                replacement: literal.text.to_owned(),
                            }],
                        },
                    ),
                    None => report.report(&JOIN_OF_STRING_LITERAL, span, wording),
                }
            }
        }
    }
}
