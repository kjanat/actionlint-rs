use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Resolution;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::StepWith;
use actionlint_rule_analysis::subjects::StepWithView;
use actionlint_workflow_documents::model::ActionExecution;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;

pub struct ContainerActionOverridePrecedence;

pub const MANIFEST_COMMAND_OVERRIDES_INPUT: RuleCode =
    RuleCode::new("manifest-command-overrides-input", Severity::Information)
        .reporting_text_without_effect();

impl Rule for ContainerActionOverridePrecedence {
    type Subject = StepWith;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "container-action-override-precedence",
        "Report entrypoint and args inputs that the container action manifest overrides",
        &[&MANIFEST_COMMAND_OVERRIDES_INPUT],
    );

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
        let Some(manifest) = context.project().manifest_of_action(action) else {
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
                        "with.{} is ignored, action \"{}\" sets its own {field}",
                        name.value, subject.uses.text.value
                    ))
                    .with_help("use the action's other inputs to change what it runs"),
                );
            }
        }
    }
}
