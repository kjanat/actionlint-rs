use actionlint_diagnostic::Severity;
use actionlint_expression_syntax::{Expression, ExpressionKind};
use actionlint_github_runner_compatibility::equals_ordinal_ignore_case;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, WorkflowCallInterface,
};
use actionlint_workflow_model::{
    EmbeddedExpression, InterpolatedSegment, ScalarValue, Templated, WorkflowCallConfiguration,
    WorkflowCallInput, WorkflowCallInputType,
};

pub struct WorkflowCallInterfaceCheck;

pub const DEFAULT_DOES_NOT_MATCH_INPUT_TYPE: RuleCode = RuleCode {
    name: "default-does-not-match-input-type",
    default_severity: Severity::Error,
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup,
};

pub const DEFAULT_OF_REQUIRED_INPUT: RuleCode = RuleCode {
    name: "default-of-required-input",
    default_severity: Severity::Warning,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const DEFAULT_READS_UNSET_INPUT: RuleCode = RuleCode {
    name: "default-reads-unset-input",
    default_severity: Severity::Warning,
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

impl Rule for WorkflowCallInterfaceCheck {
    type Subject = WorkflowCallInterface;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "workflow-call-interface",
        description: "Check that workflow_call input defaults match their type and take effect",
        codes: &[
            &DEFAULT_DOES_NOT_MATCH_INPUT_TYPE,
            &DEFAULT_OF_REQUIRED_INPUT,
            &DEFAULT_READS_UNSET_INPUT,
        ],
    };

    fn check<'project>(
        &self,
        subject: &&'project WorkflowCallConfiguration,
        _context: &RuleContext<'project, WorkflowCallInterface>,
        report: &mut Reporter,
    ) {
        let declarations: &[WorkflowCallInput] = subject
            .inputs
            .as_ref()
            .map_or(&[], |inputs| inputs.declarations.as_slice());
        for (position, input) in declarations.iter().enumerate() {
            let Some(default) = &input.default else {
                continue;
            };
            report_reads_of_unset_inputs(input, default, &declarations[position + 1..], report);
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
                    format!("input \"{name}\" is required, and GitHub uses the value of the caller instead of this default"),
                );
            }
            let (Some(input_type), Templated::Literal(value)) = (&input.input_type, default) else {
                continue;
            };
            // GitHub failed the calling run for a string literal default on a boolean input in run 48099231572 and on a number input in run 48099231498, and for quoted 'true' and '5' defaults in runs 48149228053 and 48149228044, and the runner converts a default with the caller-value conversion at upstream/actions-runner src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs:2142.
            if !literal_matches_input_type(input_type.value, &value.value) {
                let expected = expected_value_of_input_type(input_type.value);
                report.report(
                    &DEFAULT_DOES_NOT_MATCH_INPUT_TYPE,
                    value.span,
                    format!(
                        "default of input \"{name}\" must be {expected}, the type the input declares, and GitHub fails the run that calls this workflow"
                    ),
                );
            }
        }
    }
}

// GitHub failed to start calls that passed '5' to a number input and 'true' to a boolean input in runs 48144514241 and 48144514075, and ran a call that passed 5.5 to a number input in run 48144514489.
pub(crate) fn literal_matches_input_type(
    input_type: WorkflowCallInputType,
    value: &ScalarValue,
) -> bool {
    match (input_type, value) {
        (WorkflowCallInputType::Number, ScalarValue::Number(_))
        | (WorkflowCallInputType::Boolean, ScalarValue::Boolean(_))
        | (WorkflowCallInputType::String, _) => true,
        (WorkflowCallInputType::Number | WorkflowCallInputType::Boolean, _) => false,
    }
}

pub(crate) fn expected_value_of_input_type(input_type: WorkflowCallInputType) -> &'static str {
    match input_type {
        WorkflowCallInputType::Number => "a number",
        WorkflowCallInputType::Boolean => "true or false",
        WorkflowCallInputType::String => "a string",
    }
}

// GitHub gave an empty value to a default that reads a later input in run 48098935442 and to one that reads itself in run 48098935325.
fn report_reads_of_unset_inputs(
    input: &WorkflowCallInput,
    default: &Templated<ScalarValue>,
    later: &[WorkflowCallInput],
    report: &mut Reporter,
) {
    let embedded: Vec<&EmbeddedExpression> = match default {
        Templated::Literal(_) => Vec::new(),
        Templated::SingleExpression(expression) => vec![expression],
        Templated::Interpolated(text) => text
            .segments
            .iter()
            .filter_map(|segment| match segment {
                InterpolatedSegment::Expression(expression) => Some(expression),
                InterpolatedSegment::Text(_) => None,
            })
            .collect(),
    };
    for expression in embedded {
        for node in expression.expression.self_and_descendants_in_preorder() {
            let Some(name) = input_reference(node) else {
                continue;
            };
            let reads = if equals_ordinal_ignore_case(name, &input.name.value) {
                "the input itself".to_owned()
            } else if let Some(later_input) = later
                .iter()
                .find(|later_input| equals_ordinal_ignore_case(name, &later_input.name.value))
            {
                format!(
                    "input \"{}\", which is declared after it",
                    later_input.name.value
                )
            } else {
                continue;
            };
            report.report(
                &DEFAULT_READS_UNSET_INPUT,
                expression
                    .source_span_of(node.span)
                    .unwrap_or(expression.delimited_span),
                format!(
                    "the default of input \"{}\" reads {reads}, and GitHub gives an empty value there",
                    input.name.value
                ),
            );
        }
    }
}

fn input_reference(expression: &Expression) -> Option<&str> {
    let (receiver, name) = match &expression.kind {
        ExpressionKind::PropertyDereference { receiver, property } => {
            (receiver, property.spelling.as_str())
        }
        ExpressionKind::IndexAccess { operand, index } => match &index.kind {
            ExpressionKind::StringLiteral(name) => (operand, name.as_str()),
            _ => return None,
        },
        _ => return None,
    };
    match &receiver.kind {
        ExpressionKind::ContextAccess(context) if context.case_insensitive_name() == "inputs" => {
            Some(name)
        }
        _ => None,
    }
}
