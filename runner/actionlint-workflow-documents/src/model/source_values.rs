use actionlint_actions_expressions::runner_values::runner_text_of_yaml_number;
use actionlint_actions_expressions::syntax::Expression;
use actionlint_actions_expressions::syntax::SyntaxError;
use actionlint_diagnostics::source_text::Span;

use crate::model::text_source_map::TextSourceMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spanned<T> {
    pub value: T,
    pub span: Span,
    pub text_span: Option<Span>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Templated<T> {
    Literal(Spanned<T>),
    SingleExpression(Box<EmbeddedExpression>),
    Interpolated(InterpolatedText),
}

impl<T> Templated<T> {
    pub fn span(&self) -> Span {
        match self {
            Self::Literal(literal) => literal.span,
            Self::SingleExpression(expression) => expression.delimited_span,
            Self::Interpolated(interpolated) => interpolated.span,
        }
    }

    pub fn literal(&self) -> Option<&T> {
        match self {
            Self::Literal(literal) => Some(&literal.value),
            Self::SingleExpression(_) | Self::Interpolated(_) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpressionDelimiters {
    DollarDoubleBraces,
    Implicit,
    /// The text of a string literal is the expression, as in `if: ${{ 'success()' }}`. A quote in
    /// it is written twice.
    StringLiteralInDollarDoubleBraces,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EmbeddedExpression {
    pub delimiters: ExpressionDelimiters,
    pub delimited_span: Span,
    pub inner_span: Span,
    pub text: String,
    pub expression: Expression,
    pub syntax_errors: Vec<SyntaxError>,
    pub source_map: TextSourceMap,
}

impl EmbeddedExpression {
    pub fn source_span_of(&self, span_in_expression: Span) -> Option<Span> {
        self.source_map.source_span_of(span_in_expression)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct InterpolatedText {
    pub span: Span,
    pub segments: Vec<InterpolatedSegment>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum InterpolatedSegment {
    Text(Spanned<String>),
    Expression(EmbeddedExpression),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ScalarValue {
    Null,
    Boolean(bool),
    Number(f64),
    String(String),
}

/// A value of `with` on a step, or the default of an action input. GitHub gives the action a text,
/// and writes a plain YAML number in a spelling of its own.
///
/// ```yaml
/// with:
///   python-version: 3.10 # the action receives 3.1
/// ```
#[derive(Debug, Clone, PartialEq)]
pub enum LiteralActionInput {
    Text(String),
    Number {
        text_in_the_file: String,
        value: f64,
    },
}

impl LiteralActionInput {
    pub fn text_in_the_file(&self) -> &str {
        match self {
            Self::Text(text)
            | Self::Number {
                text_in_the_file: text,
                ..
            } => text,
        }
    }

    pub fn text_that_the_action_receives(&self) -> Option<String> {
        match self {
            Self::Text(text) => Some(text.clone()),
            Self::Number { value, .. } => runner_text_of_yaml_number(*value),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ComputedKey {
    SingleExpression(Box<EmbeddedExpression>),
    Interpolated(InterpolatedText),
}

#[derive(Debug, Clone, PartialEq)]
pub enum MappingKey {
    Literal(Spanned<String>),
    InsertDirective { delimited_span: Span },
    Computed(ComputedKey),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RawValue {
    pub span: Span,
    pub kind: RawValueKind,
}

impl RawValue {
    /// Whether the file spells out the whole value: every scalar, item, key and entry.
    pub fn holds_only_literal_values(&self) -> bool {
        match &self.kind {
            RawValueKind::Scalar(_) => true,
            RawValueKind::Sequence(items) => items.iter().all(Self::holds_only_literal_values),
            RawValueKind::Mapping(entries) => entries.iter().all(|entry| {
                matches!(entry.key, MappingKey::Literal(_))
                    && entry.value.holds_only_literal_values()
            }),
            RawValueKind::SingleExpression(_)
            | RawValueKind::Interpolated(_)
            | RawValueKind::Unavailable => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RawValueKind {
    Scalar(ScalarValue),
    SingleExpression(Box<EmbeddedExpression>),
    Interpolated(InterpolatedText),
    Sequence(Vec<RawValue>),
    Mapping(Vec<RawMappingEntry>),
    Unavailable,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RawMappingEntry {
    pub key: MappingKey,
    pub value: RawValue,
}

impl RawMappingEntry {
    /// The key when the file spells it out without an expression.
    pub fn literal_key(&self) -> Option<&str> {
        match &self.key {
            MappingKey::Literal(key) => Some(&key.value),
            MappingKey::InsertDirective { .. } | MappingKey::Computed(_) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TemplatedMapping<V> {
    pub span: Span,
    pub entries: Vec<TemplatedMappingEntry<V>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TemplatedMappingEntry<V> {
    Named {
        name: Spanned<String>,
        value: V,
    },
    ComputedName {
        name: ComputedKey,
        value: V,
    },
    Inserted {
        directive_span: Span,
        value: RawValue,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct DeclarationSection<T> {
    pub span: Span,
    pub declarations: Vec<T>,
}

/// GitHub reads `${{ 'text' }}` as `text`, so a condition in one string literal is `Implicit` or
/// `Empty` like the same text without the literal.
#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    Implicit(Box<EmbeddedExpression>),
    SingleExpression(Box<EmbeddedExpression>),
    Interpolated(InterpolatedText),
    Empty { span: Span },
}

impl Condition {
    pub fn span(&self) -> Span {
        match self {
            Self::Implicit(expression) | Self::SingleExpression(expression) => {
                expression.delimited_span
            }
            Self::Interpolated(text) => text.span,
            Self::Empty { span } => *span,
        }
    }
}
