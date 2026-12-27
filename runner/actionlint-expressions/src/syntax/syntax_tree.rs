use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Identifier {
    pub spelling: String,
    pub span: Span,
}

impl Identifier {
    pub fn case_insensitive_name(&self) -> String {
        self.spelling.to_ascii_lowercase()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ComparisonOperator {
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    Equal,
    NotEqual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LogicalOperator {
    And,
    Or,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Expression {
    pub span: Span,
    pub kind: ExpressionKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExpressionKind {
    NullLiteral,
    BooleanLiteral(bool),
    IntegerLiteral(i32),
    FloatLiteral(f64),
    StringLiteral(String),
    ContextAccess(Identifier),
    PropertyDereference {
        receiver: Box<Expression>,
        property: Identifier,
    },
    IndexAccess {
        operand: Box<Expression>,
        index: Box<Expression>,
    },
    ObjectFilter {
        receiver: Box<Expression>,
    },
    FunctionCall {
        function: Identifier,
        arguments: Vec<Expression>,
    },
    LogicalNot {
        operand: Box<Expression>,
    },
    Comparison {
        operator: ComparisonOperator,
        left: Box<Expression>,
        right: Box<Expression>,
    },
    LogicalChain {
        operator: LogicalOperator,
        operands: Vec<Expression>,
    },
    Grouping {
        inner: Box<Expression>,
    },
    MissingAfterSyntaxError,
}

impl Expression {
    pub fn children(&self) -> Vec<&Expression> {
        match &self.kind {
            ExpressionKind::NullLiteral
            | ExpressionKind::BooleanLiteral(_)
            | ExpressionKind::IntegerLiteral(_)
            | ExpressionKind::FloatLiteral(_)
            | ExpressionKind::StringLiteral(_)
            | ExpressionKind::ContextAccess(_)
            | ExpressionKind::MissingAfterSyntaxError => Vec::new(),
            ExpressionKind::PropertyDereference { receiver, .. }
            | ExpressionKind::ObjectFilter { receiver } => vec![receiver],
            ExpressionKind::IndexAccess { operand, index } => vec![operand, index],
            ExpressionKind::FunctionCall { arguments, .. } => arguments.iter().collect(),
            ExpressionKind::LogicalNot { operand } => vec![operand],
            ExpressionKind::Comparison { left, right, .. } => vec![left, right],
            ExpressionKind::LogicalChain { operands, .. } => operands.iter().collect(),
            ExpressionKind::Grouping { inner } => vec![inner],
        }
    }

    pub fn self_and_descendants_in_preorder(&self) -> PreorderExpressionIterator<'_> {
        PreorderExpressionIterator {
            pending: vec![self],
        }
    }

    /// The expression inside all parentheses that enclose it.
    ///
    /// `((a))` gives `a`. An expression without enclosing parentheses, such as `(a) == b`, gives
    /// itself.
    pub fn without_enclosing_parentheses(&self) -> &Expression {
        let mut expression = self;
        while let ExpressionKind::Grouping { inner } = &expression.kind {
            expression = inner;
        }
        expression
    }

    pub fn leading_token_span(&self) -> Span {
        let mut expression = self;
        loop {
            match &expression.kind {
                ExpressionKind::PropertyDereference { receiver, .. }
                | ExpressionKind::ObjectFilter { receiver } => expression = receiver,
                ExpressionKind::IndexAccess { operand, .. } => expression = operand,
                ExpressionKind::Comparison { left, .. } => expression = left,
                ExpressionKind::Grouping { inner } => expression = inner,
                ExpressionKind::LogicalChain { operands, .. } => match operands.first() {
                    Some(first_operand) => expression = first_operand,
                    None => return expression.span,
                },
                ExpressionKind::FunctionCall { function, .. } => return function.span,
                ExpressionKind::LogicalNot { .. } => {
                    let start = expression.span.start();
                    let end = ByteOffset::new(start.to_u32().saturating_add(1));
                    return Span::empty_at(start).cover(Span::empty_at(end));
                }
                ExpressionKind::NullLiteral
                | ExpressionKind::BooleanLiteral(_)
                | ExpressionKind::IntegerLiteral(_)
                | ExpressionKind::FloatLiteral(_)
                | ExpressionKind::StringLiteral(_)
                | ExpressionKind::ContextAccess(_)
                | ExpressionKind::MissingAfterSyntaxError => return expression.span,
            }
        }
    }
}

pub struct PreorderExpressionIterator<'tree> {
    pending: Vec<&'tree Expression>,
}

impl<'tree> Iterator for PreorderExpressionIterator<'tree> {
    type Item = &'tree Expression;

    fn next(&mut self) -> Option<Self::Item> {
        let expression = self.pending.pop()?;
        self.pending.extend(expression.children().into_iter().rev());
        Some(expression)
    }
}
