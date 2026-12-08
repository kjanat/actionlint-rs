use actionlint_diagnostic::Severity;
use actionlint_expression_semantics::ValueType;
use actionlint_rule_api::{Expression, Reporter, Rule, RuleCode, RuleContext, RuleMetadata};
use actionlint_semantic_facts::{ExpressionMeaning, ExpressionOccurrence, ExpressionPlacement};

pub struct ObjectRenderedAsText;

pub const OBJECT_OR_ARRAY_IN_TEXT: RuleCode = RuleCode {
    name: "object-or-array-in-text",
    default_severity: Severity::Warning,
};

impl Rule for ObjectRenderedAsText {
    type Subject = Expression;

    const METADATA: RuleMetadata = RuleMetadata {
        id: "object-rendered-as-text",
        description: "Report an object or an array that a ${{ }} inside text renders as the word Object or Array",
        codes: &[&OBJECT_OR_ARRAY_IN_TEXT],
    };

    // The runner converts an object or an array to the name of its kind at upstream/actions-runner src/Sdk/DTExpressions2/Expressions2/EvaluationResult.cs:152.
    fn check<'project>(
        &self,
        subject: &ExpressionOccurrence<'project>,
        _context: &RuleContext<'project, Expression>,
        report: &mut Reporter,
    ) {
        if subject.placement != ExpressionPlacement::PartOfInterpolatedText {
            return;
        }
        let ExpressionMeaning::Analyzed(analysis) = &subject.meaning else {
            return;
        };
        let rendered = match &analysis.value_type {
            ValueType::Object(_) => "Object",
            ValueType::Array(_) => "Array",
            ValueType::Any
            | ValueType::Null
            | ValueType::Boolean
            | ValueType::Number
            | ValueType::String => return,
        };
        report.report(
            &OBJECT_OR_ARRAY_IN_TEXT,
            subject.expression.delimited_span,
            format!(
                "this ${{{{ }}}} yields a value of type {}, and the runner writes it into the text as the word \"{rendered}\"; read a property of it, or pass it through toJSON()",
                analysis.value_type
            ),
        );
    }
}
