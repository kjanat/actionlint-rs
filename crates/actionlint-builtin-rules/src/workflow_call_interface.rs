use actionlint_diagnostic::Severity;
use actionlint_rule_api::{
    Reporter, Rule, RuleCode, RuleContext, RuleMetadata, WorkflowCallInterface,
};
use actionlint_workflow_model::{
    ScalarValue, Templated, WorkflowCallConfiguration, WorkflowCallInputType,
};

pub struct WorkflowCallInterfaceCheck;

pub const DEFAULT_DOES_NOT_MATCH_INPUT_TYPE: RuleCode = RuleCode {
    name: "default-does-not-match-input-type",
    default_severity: Severity::Error,
};

pub const DEFAULT_OF_REQUIRED_INPUT: RuleCode = RuleCode {
    name: "default-of-required-input",
    default_severity: Severity::Warning,
};

impl Rule for WorkflowCallInterfaceCheck {
    type Subject = WorkflowCallInterface;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "workflow-call-interface",
        description: "Check that workflow_call input defaults match their type and take effect",
        codes: &[
            &DEFAULT_DOES_NOT_MATCH_INPUT_TYPE,
            &DEFAULT_OF_REQUIRED_INPUT,
        ],
    };

    fn check<'project>(
        &self,
        subject: &&'project WorkflowCallConfiguration,
        _context: &RuleContext<'project, WorkflowCallInterface>,
        report: &mut Reporter,
    ) {
        for input in subject
            .inputs
            .iter()
            .flat_map(|inputs| &inputs.declarations)
        {
            let Some(default) = &input.default else {
                continue;
            };
            let name = &input.name.value;
            if input
                .required
                .as_ref()
                .is_some_and(|required| required.value)
            {
                // A caller must pass a required input whatever its default: upstream/actions-languageservices workflow-parser/src/model/converter/job/inputs.ts:27.
                report.report(
                    &DEFAULT_OF_REQUIRED_INPUT,
                    default.span(),
                    format!("input \"{name}\" is required, so every caller passes a value and its default never takes effect"),
                );
            }
            let (Some(input_type), Templated::Literal(value)) = (&input.input_type, default) else {
                continue;
            };
            let matches = match (input_type.value, &value.value) {
                (WorkflowCallInputType::Number, ScalarValue::Number(_))
                | (WorkflowCallInputType::Boolean, ScalarValue::Boolean(_))
                | (WorkflowCallInputType::String, _) => true,
                (WorkflowCallInputType::Number, ScalarValue::String(text)) => {
                    text.trim().parse::<f64>().is_ok()
                }
                (WorkflowCallInputType::Boolean, ScalarValue::String(text)) => {
                    text.eq_ignore_ascii_case("true") || text.eq_ignore_ascii_case("false")
                }
                (WorkflowCallInputType::Number | WorkflowCallInputType::Boolean, _) => false,
            };
            if !matches {
                let expected = match input_type.value {
                    WorkflowCallInputType::Number => "a number",
                    WorkflowCallInputType::Boolean => "true or false",
                    WorkflowCallInputType::String => "a string",
                };
                report.report(
                    &DEFAULT_DOES_NOT_MATCH_INPUT_TYPE,
                    value.span,
                    format!(
                        "default of input \"{name}\" is not {expected}, the type the input declares"
                    ),
                );
            }
        }
    }
}
