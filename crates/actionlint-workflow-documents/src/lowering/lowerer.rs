use std::borrow::Cow;

use actionlint_source_text::{ByteOffset, Span};
use actionlint_yaml_syntax::CoreSchemaScalarKind;

use crate::file_dialects::FileDialect;
use crate::lowering::embedded_values::{
    delimited_expression, expression_in_a_string_literal, implicit_expression, interpolated_text,
    literal_scalar_value, literal_text, number_of,
};
use crate::lowering::problems::{
    ExpectedShape, ExpressionUsage, FoundShape, LoweringProblem, LoweringProblemKind,
};
use crate::model::{
    Condition, RawValue, RawValueKind, Spanned, Templated, UnrecognizedContent, UsesOccurrenceIndex,
};
use crate::template_tree::{
    TemplateNode, TemplateNodeKind, TemplateScalar, without_whitespace_at_the_ends,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Expressions {
    Allowed,
    Forbidden,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConditionPlace {
    WorkflowJob,
    WorkflowStep,
    CompositeActionStep,
    JobSnapshot,
    ActionPreOrPostStage,
}

impl ConditionPlace {
    fn expressions(self) -> Expressions {
        match self {
            Self::WorkflowJob
            | Self::WorkflowStep
            | Self::CompositeActionStep
            | Self::JobSnapshot => Expressions::Allowed,
            Self::ActionPreOrPostStage => Expressions::Forbidden,
        }
    }

    /// ```yaml
    /// if: "${{ false }} "  # runs 51732406199 and 51735184960 skipped the step and the job
    /// if: " ${{ false }}"  # run 51735185057 skipped the step
    /// if: |                # run 51735185138 skipped the step
    ///   ${{ false }}
    /// if: "${{ true }} "   # run 51735185473 ran the step
    /// if: "${{ false }} "  # run 51735185167 ran the step of a composite action
    /// ```
    ///
    /// The published sources disagree. The language service says that GitHub trims `if`:
    /// [`validate.ts`, line 789][trimmed-fields]. The template reader keeps the whitespace as text
    /// and reads `" ${{ 'false' }} "` as a true string: [`TemplateReader.cs`, lines 582 to
    /// 627][format-call]. The runs above agree with the language service.
    ///
    /// No run measured whitespace other than one space or one line feed, whitespace around one
    /// string literal, or the `if` of a snapshot, `pre-if` or `post-if`.
    ///
    /// [trimmed-fields]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/languageservice/src/validate.ts#L789
    /// [format-call]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Sdk/WorkflowParser/ObjectTemplating/TemplateReader.cs#L582-L627
    fn github_ignores_whitespace_at_the_ends(self) -> bool {
        match self {
            Self::WorkflowJob | Self::WorkflowStep => true,
            Self::CompositeActionStep | Self::JobSnapshot | Self::ActionPreOrPostStage => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Emptiness {
    Allowed,
    Forbidden,
}

pub(crate) struct Fields<'tree, 'yaml> {
    pub(crate) span: Span,
    pub(crate) values: Vec<(&'static str, Span, &'tree TemplateNode<'yaml>)>,
    pub(crate) inserted_values: Vec<RawValue>,
}

impl<'tree, 'yaml> Fields<'tree, 'yaml> {
    pub(crate) fn entry(&self, key: &str) -> Option<(Span, &'tree TemplateNode<'yaml>)> {
        self.values
            .iter()
            .find(|(name, _, _)| *name == key)
            .map(|(_, key_span, node)| (*key_span, *node))
    }

    pub(crate) fn value(&self, key: &str) -> Option<&'tree TemplateNode<'yaml>> {
        self.values
            .iter()
            .find(|(name, _, _)| *name == key)
            .map(|(_, _, node)| *node)
    }
}

pub(crate) struct Lowerer {
    pub(crate) dialect: &'static FileDialect,
    pub(crate) problems: Vec<LoweringProblem>,
    pub(crate) unrecognized: UnrecognizedContent,
    pub(crate) colons_inside_flow_plain_scalars: Vec<ByteOffset>,
    uses_occurrences: u32,
}

fn found_shape(node: &TemplateNode<'_>) -> Option<FoundShape> {
    match &node.kind {
        TemplateNodeKind::Scalar(TemplateScalar::Literal(literal)) => {
            Some(match literal.core_schema_kind {
                CoreSchemaScalarKind::Null => FoundShape::Null,
                CoreSchemaScalarKind::Boolean => FoundShape::Boolean,
                CoreSchemaScalarKind::Integer | CoreSchemaScalarKind::FloatingPoint => {
                    FoundShape::Number
                }
                CoreSchemaScalarKind::String => FoundShape::String,
            })
        }
        TemplateNodeKind::Scalar(TemplateScalar::ExpressionStringLiteral(_)) => {
            Some(FoundShape::String)
        }
        TemplateNodeKind::Sequence(_) => Some(FoundShape::Sequence),
        TemplateNodeKind::Mapping(_) => Some(FoundShape::Mapping),
        TemplateNodeKind::Scalar(
            TemplateScalar::SingleExpression(_)
            | TemplateScalar::Interpolated(_)
            | TemplateScalar::InsertDirective(_),
        )
        | TemplateNodeKind::Unavailable(_) => None,
    }
}

impl Lowerer {
    pub(crate) fn new(dialect: &'static FileDialect) -> Self {
        Self {
            dialect,
            problems: Vec::new(),
            unrecognized: UnrecognizedContent::default(),
            colons_inside_flow_plain_scalars: Vec::new(),
            uses_occurrences: 0,
        }
    }

    pub(crate) fn next_uses_occurrence(&mut self) -> UsesOccurrenceIndex {
        let occurrence = UsesOccurrenceIndex::new(self.uses_occurrences);
        self.uses_occurrences += 1;
        occurrence
    }

    pub(crate) fn report(&mut self, span: Span, kind: LoweringProblemKind) {
        self.problems.push(LoweringProblem { span, kind });
    }

    pub(crate) fn value_the_runner_never_reads<T>(
        &mut self,
        read: impl FnOnce(&mut Self) -> Option<T>,
    ) -> Option<T> {
        let reported_before = self.problems.len();
        let value = read(self);
        for problem in self.problems.iter_mut().skip(reported_before) {
            if let LoweringProblemKind::WrongValueShape { expected, found } = problem.kind {
                problem.kind =
                    LoweringProblemKind::WrongShapeOfAValueTheRunnerNeverReads { expected, found };
            }
        }
        value
    }

    /// A shape reader receives an expression only where the schema allows none, and the template
    /// reader rejects an expression there.
    ///
    /// - [`TemplateReader.cs`, line 475][expression-not-allowed]
    ///
    /// [expression-not-allowed]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/ObjectTemplating/TemplateReader.cs#L475
    pub(crate) fn wrong_shape(
        &mut self,
        node: &TemplateNode<'_>,
        expected: &'static [ExpectedShape],
    ) {
        if let Some(found) = found_shape(node) {
            self.report(
                node.problem_span(),
                LoweringProblemKind::WrongValueShape { expected, found },
            );
            return;
        }
        match &node.kind {
            TemplateNodeKind::Scalar(
                TemplateScalar::SingleExpression(_) | TemplateScalar::Interpolated(_),
            ) => self.check_expression(
                node.problem_span(),
                Expressions::Forbidden,
                ExpressionUsage::Value,
            ),
            TemplateNodeKind::Scalar(
                TemplateScalar::Literal(_)
                | TemplateScalar::ExpressionStringLiteral(_)
                | TemplateScalar::InsertDirective(_),
            )
            | TemplateNodeKind::Sequence(_)
            | TemplateNodeKind::Mapping(_)
            | TemplateNodeKind::Unavailable(_) => {}
        }
    }

    fn check_expression(&mut self, span: Span, expressions: Expressions, usage: ExpressionUsage) {
        if expressions == Expressions::Forbidden {
            self.report(span, LoweringProblemKind::ExpressionNotAllowed { usage });
        }
    }

    pub(crate) fn text_expecting(
        &mut self,
        node: &TemplateNode<'_>,
        emptiness: Emptiness,
        expected: &'static [ExpectedShape],
    ) -> Option<String> {
        let text = match &node.kind {
            TemplateNodeKind::Scalar(TemplateScalar::Literal(literal)) => literal_text(literal),
            TemplateNodeKind::Scalar(TemplateScalar::ExpressionStringLiteral(literal)) => {
                literal.value.clone()
            }
            TemplateNodeKind::Scalar(_)
            | TemplateNodeKind::Sequence(_)
            | TemplateNodeKind::Mapping(_)
            | TemplateNodeKind::Unavailable(_) => {
                self.wrong_shape(node, expected);
                return None;
            }
        };
        if emptiness == Emptiness::Forbidden && text.is_empty() {
            self.report(node.problem_span(), LoweringProblemKind::EmptyString);
        }
        Some(text)
    }

    pub(crate) fn text(&mut self, node: &TemplateNode<'_>, emptiness: Emptiness) -> Option<String> {
        self.text_expecting(node, emptiness, &[ExpectedShape::String])
    }

    pub(crate) fn boolean(&mut self, node: &TemplateNode<'_>) -> Option<bool> {
        match &node.kind {
            TemplateNodeKind::Scalar(TemplateScalar::Literal(literal))
                if literal.core_schema_kind == CoreSchemaScalarKind::Boolean =>
            {
                Some(literal.value.eq_ignore_ascii_case("true"))
            }
            TemplateNodeKind::Scalar(_)
            | TemplateNodeKind::Sequence(_)
            | TemplateNodeKind::Mapping(_)
            | TemplateNodeKind::Unavailable(_) => {
                self.wrong_shape(node, &[ExpectedShape::Boolean]);
                None
            }
        }
    }

    pub(crate) fn number(&mut self, node: &TemplateNode<'_>) -> Option<f64> {
        match &node.kind {
            TemplateNodeKind::Scalar(TemplateScalar::Literal(literal))
                if matches!(
                    literal.core_schema_kind,
                    CoreSchemaScalarKind::Integer | CoreSchemaScalarKind::FloatingPoint
                ) =>
            {
                Some(number_of(literal.value))
            }
            TemplateNodeKind::Scalar(_)
            | TemplateNodeKind::Sequence(_)
            | TemplateNodeKind::Mapping(_)
            | TemplateNodeKind::Unavailable(_) => {
                self.wrong_shape(node, &[ExpectedShape::Number]);
                None
            }
        }
    }

    pub(crate) fn plain<'tree, 'yaml, T>(
        &mut self,
        node: &'tree TemplateNode<'yaml>,
        read: impl FnOnce(&mut Self, &'tree TemplateNode<'yaml>) -> Option<T>,
    ) -> Option<Spanned<T>> {
        if let Some(TemplateScalar::SingleExpression(_) | TemplateScalar::Interpolated(_)) =
            node.as_scalar()
        {
            self.check_expression(
                node.problem_span(),
                Expressions::Forbidden,
                ExpressionUsage::Value,
            );
            return None;
        }
        read(self, node).map(|value| Spanned {
            value,
            span: node.span,
        })
    }

    pub(crate) fn plain_text(
        &mut self,
        node: &TemplateNode<'_>,
        emptiness: Emptiness,
    ) -> Option<Spanned<String>> {
        self.plain(node, |lowerer, node| lowerer.text(node, emptiness))
    }

    pub(crate) fn templated<'tree, 'yaml, T>(
        &mut self,
        node: &'tree TemplateNode<'yaml>,
        expressions: Expressions,
        read: impl FnOnce(&mut Self, &'tree TemplateNode<'yaml>) -> Option<T>,
    ) -> Option<Templated<T>> {
        match node.as_scalar() {
            Some(TemplateScalar::SingleExpression(expression)) => {
                self.check_expression(node.problem_span(), expressions, ExpressionUsage::Value);
                Some(Templated::SingleExpression(Box::new(delimited_expression(
                    expression,
                ))))
            }
            Some(TemplateScalar::Interpolated(interpolated)) => {
                self.check_expression(node.problem_span(), expressions, ExpressionUsage::Value);
                Some(Templated::Interpolated(interpolated_text(
                    node,
                    interpolated,
                )))
            }
            _ => read(self, node).map(|value| {
                Templated::Literal(Spanned {
                    value,
                    span: node.span,
                })
            }),
        }
    }

    pub(crate) fn templated_text(
        &mut self,
        node: &TemplateNode<'_>,
        expressions: Expressions,
        emptiness: Emptiness,
    ) -> Option<Templated<String>> {
        self.templated(node, expressions, |lowerer, node| {
            lowerer.text(node, emptiness)
        })
    }

    pub(crate) fn templated_boolean(
        &mut self,
        node: &TemplateNode<'_>,
        expressions: Expressions,
    ) -> Option<Templated<bool>> {
        self.templated(node, expressions, Self::boolean)
    }

    pub(crate) fn templated_number(
        &mut self,
        node: &TemplateNode<'_>,
        expressions: Expressions,
    ) -> Option<Templated<f64>> {
        self.templated(node, expressions, Self::number)
    }

    /// GitHub parses the text of a condition in one string literal as an expression, and a blank
    /// text is an absent condition.
    ///
    /// ```yaml
    /// if: ${{ 'false' }}  # run 51732406224 skipped the job, run 51732406146 the composite step
    /// if: ${{ 'text' }}   # run 51732396033: "Unrecognized named-value: 'text'" at load
    /// if: ${{ '' }}       # run 51732406270 ran the job, run 51732406325 the composite step
    /// if: ${{ ' ' }}      # run 51735184886 ran the step
    /// ```
    pub(crate) fn condition(
        &mut self,
        node: &TemplateNode<'_>,
        place: ConditionPlace,
    ) -> Option<Condition> {
        let scalar = match node.as_scalar() {
            Some(TemplateScalar::Interpolated(interpolated))
                if place.github_ignores_whitespace_at_the_ends() =>
            {
                Cow::Owned(without_whitespace_at_the_ends(interpolated))
            }
            Some(scalar) => Cow::Borrowed(scalar),
            None => {
                self.wrong_shape(node, &[ExpectedShape::String]);
                return None;
            }
        };
        match scalar.as_ref() {
            TemplateScalar::Literal(literal) => {
                let text = literal_text(literal);
                Some(if text.trim().is_empty() {
                    Condition::Empty { span: node.span }
                } else {
                    Condition::Implicit(Box::new(implicit_expression(node, text)))
                })
            }
            TemplateScalar::ExpressionStringLiteral(literal) => {
                Some(if literal.value.trim().is_empty() {
                    Condition::Empty {
                        span: literal.expression.delimited_span,
                    }
                } else {
                    Condition::Implicit(Box::new(expression_in_a_string_literal(literal)))
                })
            }
            TemplateScalar::SingleExpression(expression) => {
                self.check_expression(
                    node.problem_span(),
                    place.expressions(),
                    ExpressionUsage::Value,
                );
                Some(Condition::SingleExpression(Box::new(delimited_expression(
                    expression,
                ))))
            }
            TemplateScalar::Interpolated(interpolated) => {
                self.check_expression(
                    node.problem_span(),
                    place.expressions(),
                    ExpressionUsage::Value,
                );
                Some(Condition::Interpolated(interpolated_text(
                    node,
                    interpolated,
                )))
            }
            TemplateScalar::InsertDirective(_) => {
                self.wrong_shape(node, &[ExpectedShape::String]);
                None
            }
        }
    }

    pub(crate) fn sequence<'tree, 'yaml, T>(
        &mut self,
        node: &'tree TemplateNode<'yaml>,
        mut item: impl FnMut(&mut Self, &'tree TemplateNode<'yaml>) -> Option<T>,
    ) -> Option<Vec<T>> {
        let Some(sequence) = node.as_sequence() else {
            self.wrong_shape(node, &[ExpectedShape::Sequence]);
            return None;
        };
        Some(
            sequence
                .items
                .iter()
                .filter_map(|node| item(self, node))
                .collect(),
        )
    }

    pub(crate) fn texts_or_text(
        &mut self,
        node: &TemplateNode<'_>,
    ) -> Option<Vec<Spanned<String>>> {
        if node.as_sequence().is_some() {
            return self.sequence(node, |lowerer, item| {
                lowerer.plain_text(item, Emptiness::Forbidden)
            });
        }
        self.plain(node, |lowerer, node| {
            lowerer.text_expecting(
                node,
                Emptiness::Forbidden,
                &[ExpectedShape::String, ExpectedShape::Sequence],
            )
        })
        .map(|text| vec![text])
    }

    pub(crate) fn raw_value(
        &mut self,
        node: &TemplateNode<'_>,
        expressions: Expressions,
    ) -> RawValue {
        let kind = match &node.kind {
            TemplateNodeKind::Scalar(TemplateScalar::Literal(literal)) => {
                RawValueKind::Scalar(literal_scalar_value(literal))
            }
            TemplateNodeKind::Scalar(TemplateScalar::ExpressionStringLiteral(literal)) => {
                RawValueKind::Scalar(crate::model::ScalarValue::String(literal.value.clone()))
            }
            TemplateNodeKind::Scalar(TemplateScalar::SingleExpression(expression)) => {
                self.check_expression(node.problem_span(), expressions, ExpressionUsage::Value);
                RawValueKind::SingleExpression(Box::new(delimited_expression(expression)))
            }
            TemplateNodeKind::Scalar(TemplateScalar::Interpolated(interpolated)) => {
                self.check_expression(node.problem_span(), expressions, ExpressionUsage::Value);
                RawValueKind::Interpolated(interpolated_text(node, interpolated))
            }
            TemplateNodeKind::Sequence(sequence) => RawValueKind::Sequence(
                sequence
                    .items
                    .iter()
                    .map(|item| self.raw_value(item, expressions))
                    .collect(),
            ),
            TemplateNodeKind::Mapping(mapping) => {
                RawValueKind::Mapping(self.raw_mapping_entries(node.span, mapping, expressions))
            }
            TemplateNodeKind::Scalar(TemplateScalar::InsertDirective(_))
            | TemplateNodeKind::Unavailable(_) => RawValueKind::Unavailable,
        };
        RawValue {
            span: node.span,
            kind,
        }
    }
}
