use actionlint_diagnostic::DiagnosticWording;
use actionlint_diagnostic::Severity;
use actionlint_github_actions_expressions::runner_values::equals_ordinal_ignore_case;
use actionlint_github_actions_expressions::syntax::Expression as ExpressionNode;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_github_actions_expressions::value_types::ValueType;
use actionlint_project_model::StepSite;
use actionlint_project_model::typed_expressions::ExpressionMeaning;
use actionlint_project_model::typed_expressions::ExpressionOccurrence;
use actionlint_project_model::typed_expressions::ExpressionOwner;
use actionlint_project_model::typed_expressions::ExpressionPlacement;
use actionlint_rule_analysis::rule_interface::Reporter;
use actionlint_rule_analysis::rule_interface::Rule;
use actionlint_rule_analysis::rule_interface::RuleCode;
use actionlint_rule_analysis::rule_interface::RuleContext;
use actionlint_rule_analysis::rule_interface::RuleMetadata;
use actionlint_rule_analysis::subjects::Expression;
use actionlint_workflow_documents::model::Job;
use actionlint_workflow_documents::model::MappingKey;
use actionlint_workflow_documents::model::RawValue;
use actionlint_workflow_documents::model::RawValueKind;
use actionlint_workflow_documents::model::StepSequenceOwner;
use actionlint_workflow_documents::model_queries::MatrixDomains;
use actionlint_workflow_documents::model_queries::MatrixKeyValues;

use crate::expression_rule_support::quoted_part_of;
use crate::script_interpolation::reference_path;
use crate::source_text_edits::expression_wrapped_in_function_fix;
use crate::source_text_edits::report_with_fix_when_available;

pub struct ObjectRenderedAsText;

pub const OBJECT_OR_ARRAY_IN_TEXT: RuleCode =
    RuleCode::new("object-or-array-in-text", Severity::Warning);

const READ_A_PROPERTY_OR_CONVERT: &str = "use one of its fields, or toJSON() for all of it";

const READ_ONE_SECRET: &str = "use one secret, secrets.<name>";

impl Rule for ObjectRenderedAsText {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata::new(
        "object-rendered-as-text",
        "Report an object or an array that a ${{ }} inside text renders as the word Object or Array",
        &[&OBJECT_OR_ARRAY_IN_TEXT],
    );

    /// The runner converts an object or an array to the name of its kind.
    ///
    /// - [`EvaluationResult.cs`, line 153][evaluation-result]
    ///
    /// [evaluation-result]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/EvaluationResult.cs#L153
    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        if subject.placement != ExpressionPlacement::PartOfInterpolatedText {
            return;
        }
        let ExpressionMeaning::Analyzed(analysis) = &subject.meaning else {
            return;
        };
        let holds_every_secret =
            reference_path(&subject.expression.expression).as_deref() == Some("secrets");
        let (help, to_json) = if holds_every_secret {
            (READ_ONE_SECRET, None)
        } else {
            (
                READ_A_PROPERTY_OR_CONVERT,
                expression_wrapped_in_function_fix(context, subject.expression, "toJSON"),
            )
        };
        let rendered = match &analysis.value_type {
            ValueType::Object(_) => "Object",
            ValueType::Array(_) => "Array",
            ValueType::Any => {
                if let Some(rendered) = kind_rendered_in_some_matrix_combination(subject, context) {
                    report_with_fix_when_available(
                        report,
                        &OBJECT_OR_ARRAY_IN_TEXT,
                        subject.expression.delimited_span,
                        DiagnosticWording::stating(format!(
                            "in some matrix jobs {} is just the word \"{rendered}\"",
                            quoted_part_of(subject.expression, subject.expression.expression.span)
                        ))
                        .with_help(help),
                        to_json,
                    );
                }
                return;
            }
            ValueType::Null | ValueType::Boolean | ValueType::Number | ValueType::String => return,
        };
        report_with_fix_when_available(
            report,
            &OBJECT_OR_ARRAY_IN_TEXT,
            subject.expression.delimited_span,
            DiagnosticWording::stating(format!(
                "{} is an {}, this text will just say \"{rendered}\"",
                quoted_part_of(subject.expression, subject.expression.expression.span),
                rendered.to_ascii_lowercase()
            ))
            .with_help(help),
            to_json,
        );
    }
}

enum MatrixPathStep<'expression> {
    Property(&'expression str),
    Position(usize),
}

fn kind_rendered_in_some_matrix_combination<'project>(
    subject: &ExpressionOccurrence<'project>,
    context: &RuleContext<'project, Expression>,
) -> Option<&'static str> {
    let job = job_of(subject.owner)?;
    let mut steps = Vec::new();
    let key = matrix_path(&subject.expression.expression, &mut steps)?;
    let domains = context.matrix_domains_of(job);
    let MatrixDomains::Keys(keys) = domains.as_ref() else {
        return None;
    };
    let domain = keys
        .iter()
        .find(|domain| equals_ordinal_ignore_case(&domain.name, key))?;
    let MatrixKeyValues::Enumerated(values) = &domain.values else {
        return None;
    };
    values.iter().find_map(|value| {
        let reached = steps
            .iter()
            .try_fold(*value, |current, step| member(current, step))?;
        match &reached.kind {
            RawValueKind::Mapping(_) => Some("Object"),
            RawValueKind::Sequence(_) => Some("Array"),
            RawValueKind::Scalar(_)
            | RawValueKind::SingleExpression(_)
            | RawValueKind::Interpolated(_)
            | RawValueKind::Unavailable => None,
        }
    })
}

fn job_of(owner: ExpressionOwner<'_>) -> Option<&Job> {
    match owner {
        ExpressionOwner::Job { job, .. }
        | ExpressionOwner::Step(StepSite {
            owner: StepSequenceOwner::Job { job, .. },
            ..
        }) => Some(job),
        ExpressionOwner::Step(_)
        | ExpressionOwner::Workflow { .. }
        | ExpressionOwner::ActionManifest { .. } => None,
    }
}

fn matrix_path<'expression>(
    expression: &'expression ExpressionNode,
    steps: &mut Vec<MatrixPathStep<'expression>>,
) -> Option<&'expression str> {
    let (receiver, step) = match &expression.kind {
        ExpressionKind::Grouping { inner } => return matrix_path(inner, steps),
        ExpressionKind::PropertyDereference { receiver, property } => (
            receiver,
            MatrixPathStep::Property(property.spelling.as_str()),
        ),
        ExpressionKind::IndexAccess { operand, index } => match &index.kind {
            ExpressionKind::StringLiteral(key) => (operand, MatrixPathStep::Property(key.as_str())),
            ExpressionKind::IntegerLiteral(position) => (
                operand,
                MatrixPathStep::Position(usize::try_from(*position).ok()?),
            ),
            ExpressionKind::NullLiteral
            | ExpressionKind::BooleanLiteral(_)
            | ExpressionKind::FloatLiteral(_)
            | ExpressionKind::ContextAccess(_)
            | ExpressionKind::PropertyDereference { .. }
            | ExpressionKind::IndexAccess { .. }
            | ExpressionKind::ObjectFilter { .. }
            | ExpressionKind::FunctionCall { .. }
            | ExpressionKind::LogicalNot { .. }
            | ExpressionKind::Comparison { .. }
            | ExpressionKind::LogicalChain { .. }
            | ExpressionKind::Grouping { .. }
            | ExpressionKind::MissingAfterSyntaxError => return None,
        },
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
        | ExpressionKind::MissingAfterSyntaxError => return None,
    };
    if let ExpressionKind::ContextAccess(context) = &receiver.kind {
        let MatrixPathStep::Property(key) = step else {
            return None;
        };
        return (context.case_insensitive_name() == "matrix").then_some(key);
    }
    let key = matrix_path(receiver, steps)?;
    steps.push(step);
    Some(key)
}

fn member<'value>(value: &'value RawValue, step: &MatrixPathStep<'_>) -> Option<&'value RawValue> {
    match (&value.kind, step) {
        (RawValueKind::Mapping(entries), MatrixPathStep::Property(name)) => entries
            .iter()
            .find(|entry| {
                matches!(&entry.key, MappingKey::Literal(key) if equals_ordinal_ignore_case(&key.value, name))
            })
            .map(|entry| &entry.value),
        (RawValueKind::Sequence(items), MatrixPathStep::Position(position)) => items.get(*position),
        _ => None,
    }
}
