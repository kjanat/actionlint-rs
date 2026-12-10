use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_github_runner_compatibility::equals_ordinal_ignore_case;
use actionlint_project_model::ActionContract;
use actionlint_rule_api::{
    GithubRunEffect, ReportedTextTag, Reporter, Resolution, Rule, RuleCode, RuleContext,
    RuleMetadata, StepWith, StepWithView,
};
use actionlint_workflow_model::{Templated, TemplatedMappingEntry};

pub struct DeprecatedInput;

pub const DEPRECATED_INPUT_SUPPLIED: RuleCode = RuleCode {
    name: "deprecated-input-supplied",
    default_severity: Severity::Warning,
    reported_text_tags: &[ReportedTextTag::Deprecated],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for DeprecatedInput {
    type Subject = StepWith;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "deprecated-input",
        description: "Report step inputs that the called action marks as deprecated",
        codes: &[&DEPRECATED_INPUT_SUPPLIED],
        code_families: &[],
    };

    /// The runner warns about each supplied input that has a `deprecationMessage`.
    ///
    /// - [`ActionRunner.cs`, lines 192 to 194][deprecated-input-warning]
    ///
    /// [deprecated-input-warning]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionRunner.cs#L192-L194
    fn check<'project>(
        &self,
        subject: &StepWithView<'project>,
        context: &RuleContext<'project, StepWith>,
        report: &mut Reporter,
    ) {
        let Resolution::Resolved(action) = context.callee() else {
            return;
        };
        let ActionContract::Declared { manifest } = context.project().action_contract(action)
        else {
            return;
        };
        let Templated::Literal(inputs) = subject.inputs else {
            return;
        };
        let declarations = manifest
            .inputs
            .iter()
            .flat_map(|inputs| &inputs.declarations);
        for entry in &inputs.value.entries {
            let TemplatedMappingEntry::Named { name, .. } = entry else {
                continue;
            };
            let Some(message) = declarations
                .clone()
                .find(|declaration| equals_ordinal_ignore_case(&declaration.id.value, &name.value))
                .and_then(|declaration| declaration.deprecation_message.as_ref())
            else {
                continue;
            };
            let reason = message
                .value
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let reason = reason.trim_end_matches(['.', ' ']);
            let statement = DiagnosticWording::stating(format!(
                "action \"{}\" deprecates input \"{}\", and the runner warns when a step supplies it",
                subject.uses.text.value, name.value
            ));
            let wording = if reason.is_empty() {
                statement
            } else {
                statement.with_help(reason)
            };
            report.report(&DEPRECATED_INPUT_SUPPLIED, name.span, wording);
        }
    }
}
