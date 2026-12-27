use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::expression_sites::ExpressionSite;
use actionlint_github_actions_expressions::taint::TaintSource;
use actionlint_github_actions_expressions::taint::tainted_values_in_rendered_text;
use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_project_model::typed_expressions::ExpressionMeaning;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_project_model::typed_expressions::ExpressionOwner;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Expression;
use actionlint_source_text::Span;
use actionlint_workflow_documents::model::StepExecution;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;

use crate::expression_reference::reported_reference_spans;
use crate::expression_rule_support::quoted_list;
use crate::expression_rule_support::source_span;
use crate::expression_rule_support::subexpressions;
use crate::repository_name_references::RepositoryNames;
use crate::script_interpolation::ReaderOfTheScriptText;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScriptInjection {
    pub repository_secrets: RepositoryNames,
}

pub const UNTRUSTED_INTERPOLATION: RuleCode =
    RuleCode::new("untrusted-interpolation", Severity::Error);

pub const SECRET_INTERPOLATION: RuleCode = RuleCode::new("secret-interpolation", Severity::Error)
    .disabled_until_the_configuration_enables_it();

pub(crate) const GITHUB_SCRIPT_ACTION_PREFIX: &str = "actions/github-script@";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScriptPlacement {
    ScriptText,
    OtherValue,
}

impl Rule for ScriptInjection {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "script-injection",
        "Report untrusted input and secrets that the runner pastes into script text",
        &[&UNTRUSTED_INTERPOLATION, &SECRET_INTERPOLATION],
    );

    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        if script_placement(subject) != ScriptPlacement::ScriptText {
            return;
        }
        let reported_references = reported_reference_spans(subject, &self.repository_secrets);
        for value in tainted_values_in_rendered_text(&subject.expression.expression) {
            let span = source_span(subject.expression, value.span);
            match &value.source {
                TaintSource::UntrustedEventInput { paths } => {
                    let reader = ReaderOfTheScriptText::of(subject, context);
                    let paths = quoted_list(paths.iter().map(String::as_str));
                    let statement = reader.how_a_value_runs_as_code(&paths);
                    report.report(
                        &UNTRUSTED_INTERPOLATION,
                        span,
                        DiagnosticWording::stating(statement)
                            .with_help(reader.how_to_pass_a_value_as_data()),
                    );
                }
                TaintSource::Secret { .. }
                    if reported_references
                        .iter()
                        .any(|reported| reported.overlaps(span))
                        || inside_a_null_value(subject, value.span) => {}
                TaintSource::Secret { name } => report.report(
                    &SECRET_INTERPOLATION,
                    span,
                    DiagnosticWording::stating(format!(
                        "GitHub inserts secret \"{name}\" into the script, so error messages and process lists can show it"
                    ))
                    .with_help(
                        ReaderOfTheScriptText::of(subject, context).how_to_pass_a_value_as_data(),
                    ),
                ),
            }
        }
    }
}

/// An array or object index gives null, as in `secrets[github]`, and no secret reaches the text.
fn inside_a_null_value(subject: &ExpressionOccurrence<'_>, span: Span) -> bool {
    let ExpressionMeaning::Analyzed(analysis) = &subject.meaning else {
        return false;
    };
    subexpressions(&subject.expression.expression)
        .into_iter()
        .any(|subexpression| {
            subexpression.span.contains_span(span)
                && analysis.type_of_subexpression(subexpression) == Some(&ValueType::Null)
        })
}

pub(crate) fn script_placement(subject: &ExpressionOccurrence<'_>) -> ScriptPlacement {
    match subject.site {
        ExpressionSite::JobStepRunScript | ExpressionSite::CompositeStepRunScript => {
            ScriptPlacement::ScriptText
        }
        ExpressionSite::JobStepInputs | ExpressionSite::CompositeStepInputs => {
            github_script_placement(subject)
        }
        ExpressionSite::WorkflowRunName
        | ExpressionSite::WorkflowEnvironmentVariables
        | ExpressionSite::WorkflowConcurrency
        | ExpressionSite::WorkflowCallInputDefault
        | ExpressionSite::WorkflowCallOutputValue
        | ExpressionSite::JobName
        | ExpressionSite::JobCondition
        | ExpressionSite::JobStrategy
        | ExpressionSite::JobRunsOn
        | ExpressionSite::JobTimeoutMinutes
        | ExpressionSite::JobCancelTimeoutMinutes
        | ExpressionSite::JobContinueOnError
        | ExpressionSite::JobContainer
        | ExpressionSite::JobContainerEnvironmentVariables
        | ExpressionSite::JobContainerCredentials
        | ExpressionSite::JobServices
        | ExpressionSite::JobServiceEnvironmentVariables
        | ExpressionSite::JobServiceCredentials
        | ExpressionSite::JobEnvironmentVariables
        | ExpressionSite::JobDeploymentEnvironment
        | ExpressionSite::JobDeploymentEnvironmentName
        | ExpressionSite::JobDeploymentEnvironmentUrl
        | ExpressionSite::JobConcurrency
        | ExpressionSite::JobOutputValue
        | ExpressionSite::JobDefaultsRun
        | ExpressionSite::JobSnapshotImageName
        | ExpressionSite::JobSnapshotCondition
        | ExpressionSite::ReusableWorkflowCallInput
        | ExpressionSite::ReusableWorkflowCallSecret
        | ExpressionSite::JobStepName
        | ExpressionSite::JobStepCondition
        | ExpressionSite::JobStepContinueOnError
        | ExpressionSite::JobStepTimeoutMinutes
        | ExpressionSite::JobStepWorkingDirectory
        | ExpressionSite::JobStepEnvironmentVariables
        | ExpressionSite::JobStepWaitTargets
        | ExpressionSite::JobStepCancelTarget
        | ExpressionSite::ActionInputDefault
        | ExpressionSite::ActionOutputValue
        | ExpressionSite::ContainerActionArgument
        | ExpressionSite::ContainerActionEnvironmentVariables
        | ExpressionSite::ActionLifecycleCondition
        | ExpressionSite::CompositeStepName
        | ExpressionSite::CompositeStepCondition
        | ExpressionSite::CompositeStepContinueOnError
        | ExpressionSite::CompositeStepWorkingDirectory
        | ExpressionSite::CompositeStepShell
        | ExpressionSite::CompositeStepEnvironmentVariables => ScriptPlacement::OtherValue,
    }
}

/// The script input of `actions/github-script` runs as JavaScript, as Go treats it.
///
/// - [`fields.go`, line 110][github-script]
///
/// [github-script]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/expressions/fields.go#L110
fn github_script_placement(subject: &ExpressionOccurrence<'_>) -> ScriptPlacement {
    let ExpressionOwner::Step(site) = subject.owner else {
        return ScriptPlacement::OtherValue;
    };
    let StepExecution::UsesAction(uses_step) = &site.step.execution else {
        return ScriptPlacement::OtherValue;
    };
    let calls_github_script = uses_step.uses.as_ref().is_some_and(|uses| {
        uses.text
            .value
            .to_ascii_lowercase()
            .starts_with(GITHUB_SCRIPT_ACTION_PREFIX)
    });
    let Some(Templated::Literal(inputs)) = &uses_step.inputs else {
        return ScriptPlacement::OtherValue;
    };
    let inside_script_input = inputs.value.entries.iter().any(|entry| match entry {
        TemplatedMappingEntry::Named { name, value } => {
            name.value.eq_ignore_ascii_case("script")
                && value
                    .span()
                    .contains_span(subject.expression.delimited_span)
        }
        TemplatedMappingEntry::ComputedName { .. } | TemplatedMappingEntry::Inserted { .. } => {
            false
        }
    });
    if calls_github_script && inside_script_input {
        ScriptPlacement::ScriptText
    } else {
        ScriptPlacement::OtherValue
    }
}
