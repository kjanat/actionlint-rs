use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::constant_evaluation::ConstantValue;
use actionlint_github_actions_expressions::constant_evaluation::evaluate_constant;
use actionlint_github_actions_expressions::expression_sites::ExpressionSite;
use actionlint_github_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_project_model::typed_expressions::ExpressionPlacement;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Expression;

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
pub const EMPTY_KEY_IN_INSERTED_MAPPING: RuleCode =
    RuleCode::new("empty-key-in-inserted-mapping", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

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
            "the job fails"
        } else if subject.site == ExpressionSite::JobStepEnvironmentVariables {
            "the step fails"
        } else {
            return;
        };
        if !subject.expression.syntax_errors.is_empty() {
            return;
        }
        let ConstantValue::Known(RunnerExpressionValue::Object(entries)) =
            evaluate_constant(&subject.expression.expression)
        else {
            return;
        };
        if entries.contains_key("") {
            report.report(
                &EMPTY_KEY_IN_INSERTED_MAPPING,
                subject.expression.delimited_span,
                DiagnosticWording::stating(format!(
                    "the inserted mapping has an empty key, and {failure}"
                )),
            );
        }
    }
}
