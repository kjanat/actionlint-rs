use actionlint_diagnostic::GithubRejection;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::runner_values::ValuesByName;
use actionlint_github_actions_expressions::syntax::Expression;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::WorkflowCallInterface;
use actionlint_source_text::Span;
use actionlint_source_text::positions_between;
use actionlint_workflow_documents::model::EmbeddedExpression;
use actionlint_workflow_documents::model::InterpolatedSegment;
use actionlint_workflow_documents::model::ScalarValue;
use actionlint_workflow_documents::model::Templated;
use actionlint_workflow_documents::model::WorkflowCallConfiguration;
use actionlint_workflow_documents::model::WorkflowCallInput;
use actionlint_workflow_documents::model::WorkflowCallInputType;

pub struct WorkflowCallInterfaceCheck;

pub const DEFAULT_DOES_NOT_MATCH_INPUT_TYPE: RuleCode =
    RuleCode::new("default-does-not-match-input-type", Severity::Error)
        .rejected_by_github(GithubRejection::WhereGithubEvaluatesThePlace);

pub const DEFAULT_OF_REQUIRED_INPUT: RuleCode =
    RuleCode::new("default-of-required-input", Severity::Warning);

pub const DEFAULT_READS_UNSET_INPUT: RuleCode =
    RuleCode::new("default-reads-unset-input", Severity::Warning);

impl Rule for WorkflowCallInterfaceCheck {
    type Subject = WorkflowCallInterface;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "workflow-call-interface",
        "Check that workflow_call input defaults match their type and take effect",
        &[
            &DEFAULT_DOES_NOT_MATCH_INPUT_TYPE,
            &DEFAULT_OF_REQUIRED_INPUT,
            &DEFAULT_READS_UNSET_INPUT,
        ],
    );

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
        let positions = declarations
            .iter()
            .enumerate()
            .map(|(position, input)| (input.name.value.as_str(), position))
            .collect();
        for (position, input) in declarations.iter().enumerate() {
            let Some(default) = &input.default else {
                continue;
            };
            report_reads_of_unset_inputs(declarations, &positions, position, default, report);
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
                    format!("the default of required input \"{name}\" is never used"),
                );
            }
            let (Some(input_type), Templated::Literal(value)) = (&input.input_type, default) else {
                continue;
            };
            // GitHub fails the calling run at startup on a default whose literal type differs from
            // the input type, such as `default: '5'` on a number input or `default: 'true'` on a
            // boolean input.
            // The runner converts a default with the caller-value conversion.
            //
            // - the conversion of a default:
            //   [`WorkflowTemplateConverter.cs`, line 2142][default-conversion]
            //
            // [default-conversion]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/WorkflowTemplateConverter.cs#L2142
            if !literal_matches_input_type(input_type.value, &value.value) {
                let expected = expected_value_of_input_type(input_type.value);
                report.report(
                    &DEFAULT_DOES_NOT_MATCH_INPUT_TYPE,
                    value.span,
                    format!("default of input \"{name}\" must be {expected}"),
                );
            }
        }
    }
}

/// GitHub fails a call that passes a quoted number or boolean and runs one that passes 5.5 to a
/// number input.
///
/// ```yaml
/// uses: ./.github/workflows/callee.yml
/// with:
///   qty: '5'
/// ```
///
/// The run failed at startup. `flag: 'true'` for a boolean input fails the same way.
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

/// The position of the first input with this name that is declared at `earliest` or later.
fn first_position_from(
    positions: &ValuesByName<usize>,
    name: &str,
    earliest: usize,
) -> Option<usize> {
    let of_the_name = positions.all(name);
    positions_between(of_the_name, |position| *position < earliest, |_| false)
        .next()
        .map(|index| of_the_name[index])
}

/// GitHub gives an empty value to a default that reads a later input or itself.
///
/// ```yaml
/// inputs:
///   first:
///     type: string
///     default: ${{ format('[{0}]', inputs.second) }}
///   second:
///     type: string
///     default: second-default
/// ```
///
/// The workflow ran, and `inputs.second` read as empty in the default of `first`.
fn report_reads_of_unset_inputs(
    declarations: &[WorkflowCallInput],
    positions: &ValuesByName<usize>,
    position_of_the_input: usize,
    default: &Templated<ScalarValue>,
    report: &mut Reporter,
) {
    let input = &declarations[position_of_the_input];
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
            let Some((name, name_span)) = input_reference(node) else {
                continue;
            };
            let reads = match first_position_from(positions, name, position_of_the_input) {
                Some(position) if position == position_of_the_input => {
                    "the input itself".to_owned()
                }
                Some(position) => format!(
                    "input \"{}\", which is declared after it",
                    declarations[position].name.value
                ),
                None => continue,
            };
            report.report(
                &DEFAULT_READS_UNSET_INPUT,
                expression
                    .source_span_of(name_span)
                    .unwrap_or(expression.delimited_span),
                format!(
                    "the default of input \"{}\" reads {reads}, which is empty there",
                    input.name.value
                ),
            );
        }
    }
}

fn input_reference(expression: &Expression) -> Option<(&str, Span)> {
    let (receiver, name, name_span) = match &expression.kind {
        ExpressionKind::PropertyDereference { receiver, property } => {
            (receiver, property.spelling.as_str(), property.span)
        }
        ExpressionKind::IndexAccess { operand, index } => {
            let ExpressionKind::StringLiteral(name) = &index.kind else {
                return None;
            };
            (operand, name.as_str(), index.span)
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
    (context.case_insensitive_name() == "inputs").then_some((name, name_span))
}
