use crate::github_probe_runs;
use actionlint_diagnostic::Severity;
use actionlint_expression_syntax::{Expression, ExpressionKind};
use actionlint_github_runner_compatibility::equals_ordinal_ignore_case;
use actionlint_rule_api::{
    GithubRunEffect, Reporter, Rule, RuleCode, RuleContext, RuleMetadata, RunEffectEvidence,
    WorkflowCallInterface,
};
use actionlint_workflow_model::{
    EmbeddedExpression, InterpolatedSegment, ScalarValue, Templated, WorkflowCallConfiguration,
    WorkflowCallInput, WorkflowCallInputType,
};

pub struct WorkflowCallInterfaceCheck;

pub const DEFAULT_DOES_NOT_MATCH_INPUT_TYPE: RuleCode = RuleCode {
    name: "default-does-not-match-input-type",
    default_severity: Severity::Error,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::RunFailsAtLoadOrStartup(
        RunEffectEvidence::MeasuredOnGithub {
            measurements: &[
                github_probe_runs::BOOLEAN_INPUT_DEFAULT_IS_A_STRING_LITERAL_PROBE,
                github_probe_runs::NUMBER_INPUT_DEFAULT_IS_A_STRING_LITERAL_PROBE,
                github_probe_runs::BOOLEAN_INPUT_DEFAULT_IS_A_QUOTED_TRUE_PROBE,
                github_probe_runs::NUMBER_INPUT_DEFAULT_IS_A_QUOTED_FIVE_PROBE,
            ],
        },
    ),
};

pub const DEFAULT_OF_REQUIRED_INPUT: RuleCode = RuleCode {
    name: "default-of-required-input",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
    effect_on_github_run: GithubRunEffect::NoEffectOnTheRun,
};

pub const DEFAULT_READS_UNSET_INPUT: RuleCode = RuleCode {
    name: "default-reads-unset-input",
    default_severity: Severity::Warning,
    reported_text_tags: &[],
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
        code_families: &[],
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
                // A caller must pass a required input whatever its default.
                //
                // - [`inputs.ts`, line 27][required-input]
                //
                // [required-input]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/model/converter/job/inputs.ts#L27
                report.report(
                    &DEFAULT_OF_REQUIRED_INPUT,
                    default.span(),
                    format!("input \"{name}\" is required, and GitHub uses the value of the caller instead of this default"),
                );
            }
            let (Some(input_type), Templated::Literal(value)) = (&input.input_type, default) else {
                continue;
            };
            // GitHub fails the calling run on a default whose literal type differs from the input
            // type.
            // The runner converts a default with the caller-value conversion.
            //
            // - the conversion of a default:
            //   [`WorkflowTemplateConverter.cs`, line 2142][default-conversion]
            // - boolean input, `default: not-a-boolean`: the run failed at startup
            //   ([probe file][boolean-input-default-is-a-string-literal],
            //   [run][boolean-input-default-is-a-string-literal-run])
            // - number input, `default: not-a-number`: the run failed at startup
            //   ([probe file][number-input-default-is-a-string-literal],
            //   [run][number-input-default-is-a-string-literal-run])
            // - boolean input, `default: 'true'`: the run failed at startup
            //   ([probe file][boolean-input-default-is-a-quoted-true],
            //   [run][boolean-input-default-is-a-quoted-true-run])
            // - number input, `default: '5'`: the run failed at startup
            //   ([probe file][number-input-default-is-a-quoted-five],
            //   [run][number-input-default-is-a-quoted-five-run])
            //
            // [boolean-input-default-is-a-string-literal]: https://github.com/kjanat/actionlint-rs/blob/296d47b3499ddb6cd7ae144d87998a13aced184d/.github/workflows/probe-boolean-input-default-is-a-string-literal.yml
            // [boolean-input-default-is-a-string-literal-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48099231572
            // [number-input-default-is-a-string-literal]: https://github.com/kjanat/actionlint-rs/blob/296d47b3499ddb6cd7ae144d87998a13aced184d/.github/workflows/probe-number-input-default-is-a-string-literal.yml
            // [number-input-default-is-a-string-literal-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48099231498
            // [boolean-input-default-is-a-quoted-true]: https://github.com/kjanat/action-ref-lab/blob/eefba0a5943a24565a450baa74a961efada53c18/.github/workflows/probe-boolean-input-default-is-a-quoted-true.yml
            // [boolean-input-default-is-a-quoted-true-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48149228053
            // [number-input-default-is-a-quoted-five]: https://github.com/kjanat/action-ref-lab/blob/eefba0a5943a24565a450baa74a961efada53c18/.github/workflows/probe-number-input-default-is-a-quoted-five.yml
            // [number-input-default-is-a-quoted-five-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48149228044
            // [default-conversion]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L2142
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

/// GitHub fails a call that passes a quoted number or boolean and runs one that passes 5.5 to a
/// number input.
///
/// - `qty: '5'`: the run failed at startup ([probe file][number-input-given-quoted-five],
///   [run][number-input-given-quoted-five-run])
/// - `flag: 'true'`: the run failed at startup ([probe file][boolean-input-given-quoted-true],
///   [run][boolean-input-given-quoted-true-run])
/// - `qty: 5.5`: the workflow ran ([probe file][number-input-given-five-point-five],
///   [run][number-input-given-five-point-five-run])
///
/// [number-input-given-quoted-five]: https://github.com/kjanat/action-ref-lab/blob/5fbd7fb3b1e3acf7bc89a049d78fb9f403de99b5/.github/workflows/probe-number-input-given-quoted-five.yml
/// [number-input-given-quoted-five-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48144514241
/// [boolean-input-given-quoted-true]: https://github.com/kjanat/action-ref-lab/blob/5fbd7fb3b1e3acf7bc89a049d78fb9f403de99b5/.github/workflows/probe-boolean-input-given-quoted-true.yml
/// [boolean-input-given-quoted-true-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48144514075
/// [number-input-given-five-point-five]: https://github.com/kjanat/action-ref-lab/blob/5fbd7fb3b1e3acf7bc89a049d78fb9f403de99b5/.github/workflows/probe-number-input-given-five-point-five.yml
/// [number-input-given-five-point-five-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48144514489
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

/// GitHub gives an empty value to a default that reads a later input or itself.
///
/// - default reads a later input: the workflow ran
///   ([probe file][input-default-reads-a-later-input],
///   [run][input-default-reads-a-later-input-run])
/// - default reads itself: the workflow ran ([probe file][input-default-reads-itself],
///   [run][input-default-reads-itself-run])
///
/// [input-default-reads-a-later-input]: https://github.com/kjanat/actionlint-rs/blob/e5d324183b4376aea15bb68a6114701164723a64/.github/workflows/probe-input-default-reads-a-later-input.yml
/// [input-default-reads-a-later-input-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48098935442
/// [input-default-reads-itself]: https://github.com/kjanat/actionlint-rs/blob/e5d324183b4376aea15bb68a6114701164723a64/.github/workflows/probe-input-default-reads-itself.yml
/// [input-default-reads-itself-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48098935325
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
        ExpressionKind::IndexAccess { operand, index } => {
            let ExpressionKind::StringLiteral(name) = &index.kind else {
                return None;
            };
            (operand, name.as_str())
        }
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::Grouping { .. }
        | ExpressionKind::MissingAfterSyntaxError => return None,
    };
    let ExpressionKind::ContextAccess(context) = &receiver.kind else {
        return None;
    };
    (context.case_insensitive_name() == "inputs").then_some(name)
}
