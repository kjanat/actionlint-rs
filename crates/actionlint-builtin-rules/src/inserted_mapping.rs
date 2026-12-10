use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_expression_semantics::{ConstantValue, ExpressionSite, evaluate_constant};
use actionlint_github_runner_compatibility::LooseJsonValue;
use actionlint_rule_api::{
    Expression, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
};
use actionlint_semantic_facts::{ExpressionOccurrence, ExpressionPlacement};

pub struct InsertedMapping;

/// GitHub loads an inserted mapping with an empty key and fails where it evaluates the env.
///
/// ```yaml
/// env:
///   ${{ insert }}: ${{ fromJSON('{"":"x"}') }}
/// ```
///
/// In a workflow or job `env` the job failed before its steps ran, and in a step `env` the step
/// failed. GitHub said "Unexpected value ''" each time.
pub const EMPTY_KEY_IN_INSERTED_MAPPING: RuleCode = RuleCode::new(
    "empty-key-in-inserted-mapping",
    Severity::Error,
    GithubRunEffect::StepOrJobFailsWhenReached,
)
.measured_on_github();

impl Rule for InsertedMapping {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "inserted-mapping",
        "Report the value of a ${{ insert }} key that GitHub cannot insert",
        &[&EMPTY_KEY_IN_INSERTED_MAPPING],
    );

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        match subject.placement {
            ExpressionPlacement::InsertedMappingValue => {}
            ExpressionPlacement::WholeValue
            | ExpressionPlacement::PartOfInterpolatedText
            | ExpressionPlacement::ImplicitCondition
            | ExpressionPlacement::MappingKey => return,
        }
        let failure = if subject.site == ExpressionSite::WorkflowEnvironmentVariables
            || subject.site == ExpressionSite::JobEnvironmentVariables
        {
            "GitHub fails the job when it sets the job up"
        } else if subject.site == ExpressionSite::JobStepEnvironmentVariables {
            "GitHub fails the step"
        } else {
            return;
        };
        if !subject.expression.syntax_errors.is_empty() {
            return;
        }
        let ConstantValue::Known(LooseJsonValue::Object(entries)) =
            evaluate_constant(&subject.expression.expression)
        else {
            return;
        };
        if entries.contains_key("") {
            report.report(
                &EMPTY_KEY_IN_INSERTED_MAPPING,
                subject.expression.delimited_span,
                DiagnosticWording::stating(format!(
                    "the inserted mapping holds an empty key, and {failure}"
                ))
                .with_help("give every key of the inserted mapping a name"),
            );
        }
    }
}
