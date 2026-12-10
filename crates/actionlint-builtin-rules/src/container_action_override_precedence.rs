use actionlint_diagnostic::{DiagnosticWording, Severity};
use actionlint_project_model::ActionContract;
use actionlint_rule_api::{
    GithubRunEffect, ReportedTextTag, Reporter, Resolution, Rule, RuleCode, RuleContext,
    RuleMetadata, StepWith, StepWithView,
};
use actionlint_workflow_model::{ActionExecution, Templated, TemplatedMappingEntry};

pub struct ContainerActionOverridePrecedence;

pub const MANIFEST_COMMAND_OVERRIDES_INPUT: RuleCode = RuleCode {
    name: "manifest-command-overrides-input",
    default_severity: Severity::Information,
    reported_text_tags: &[ReportedTextTag::UnusedOrIgnored],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for ContainerActionOverridePrecedence {
    type Subject = StepWith;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "container-action-override-precedence",
        description: "Report entrypoint and args inputs that the container action manifest overrides",
        codes: &[&MANIFEST_COMMAND_OVERRIDES_INPUT],
        code_families: &[],
    };

    /// The runner prefers a nonempty `runs.entrypoint` and any `runs.args`.
    ///
    /// - `runs.entrypoint`: [`ContainerActionHandler.cs`, line 105][manifest-entrypoint]
    /// - `runs.args`: [`ContainerActionHandler.cs`, line 139][manifest-args]
    ///
    /// [manifest-entrypoint]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ContainerActionHandler.cs#L105
    /// [manifest-args]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/Handlers/ContainerActionHandler.cs#L139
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
        let Some(ActionExecution::Container(container)) =
            manifest.runs.as_ref().map(|runs| &runs.execution)
        else {
            return;
        };
        let Templated::Literal(inputs) = subject.inputs else {
            return;
        };
        let declared = |name: &str| {
            manifest
                .inputs
                .iter()
                .flat_map(|inputs| &inputs.declarations)
                .any(|declaration| declaration.id.value.eq_ignore_ascii_case(name))
        };
        for entry in &inputs.value.entries {
            let TemplatedMappingEntry::Named { name, .. } = entry else {
                continue;
            };
            let field = name.value.to_ascii_lowercase();
            let manifest_selects = match field.as_str() {
                "entrypoint" => container
                    .entrypoint
                    .as_ref()
                    .is_some_and(|entrypoint| !entrypoint.value.is_empty()),
                "args" => container.arguments.is_some(),
                _ => false,
            };
            if manifest_selects && !declared(&field) {
                report.report(
                    &MANIFEST_COMMAND_OVERRIDES_INPUT,
                    name.span,
                    DiagnosticWording::stating(format!(
                        "the runner takes runs.{field} from the manifest of \"{}\" and ignores with.{}",
                        subject.uses.text.value, name.value
                    ))
                    .with_help("set the command through the inputs the manifest reads"),
                );
            }
        }
    }
}
