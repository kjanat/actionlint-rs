use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::runner_values::equals_ordinal_ignore_case;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Resolution;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::StepWith;
use actionlint_rule_analysis::subjects::StepWithView;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::TemplatedMappingEntry;

pub struct DeprecatedInput;

pub const DEPRECATED_INPUT_SUPPLIED: RuleCode =
    RuleCode::new("deprecated-input-supplied", Severity::Warning).reporting_deprecated_text();

impl Rule for DeprecatedInput {
    type Subject = StepWith;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "deprecated-input",
        "Report step inputs that the called action marks as deprecated",
        &[&DEPRECATED_INPUT_SUPPLIED],
    );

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
        let Some(manifest) = context.project().manifest_of_action(action) else {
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
                "input \"{}\" of action \"{}\" is deprecated",
                name.value, subject.uses.text.value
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
