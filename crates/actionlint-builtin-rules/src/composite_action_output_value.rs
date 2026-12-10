use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_rule_api::{
    ActionOutputDeclaration, GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata,
    ScopeOwner,
};
use actionlint_workflow_model::{ActionExecution, ActionOutput, ActionOutputValue};

pub struct CompositeActionOutputValue;

pub const COMPOSITE_OUTPUT_WITHOUT_VALUE: RuleCode = RuleCode {
    name: "composite-output-without-value",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for CompositeActionOutputValue {
    type Subject = ActionOutputDeclaration;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "composite-action-output-value",
        description: "Report composite action outputs that lack a \"value\" key",
        codes: &[&COMPOSITE_OUTPUT_WITHOUT_VALUE],
        code_families: &[],
    };

    /// The runner sets a composite output only from its `value` entry.
    ///
    /// - [`CompositeActionHandler.cs`, line 220][composite-output-value]
    ///
    /// [composite-output-value]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/CompositeActionHandler.cs#L220
    fn check<'project>(
        &self,
        subject: &&'project ActionOutput,
        context: &RuleContext<'project, ActionOutputDeclaration>,
        report: &mut Reporter,
    ) {
        let ScopeOwner::ActionManifest { manifest } = context.scope().owner else {
            return;
        };
        let composite = manifest
            .runs
            .as_ref()
            .is_some_and(|runs| matches!(runs.execution, ActionExecution::Composite(_)));
        if composite && matches!(subject.value, ActionOutputValue::Absent) {
            report.report(
                &COMPOSITE_OUTPUT_WITHOUT_VALUE,
                subject.id.span,
                DiagnosticWording::stating(format!(
                    "composite action output \"{}\" lacks a \"value\" key, and the runner leaves the output empty",
                    subject.id.value
                ))
                .with_help("add a \"value\" key with the expression that produces it"),
            );
        }
    }
}
