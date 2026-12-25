use actionlint_source_text::Span;

use crate::runner_values::parse_runner_number;
use crate::syntax::lexer::{ExpressionTermination, Lexer};
use crate::syntax::syntax_errors::{
    PARSER_NESTING_DEPTH_LIMIT, RUNNER_EXPRESSION_DEPTH_LIMIT, SyntaxError, SyntaxErrorKind,
};
use crate::syntax::syntax_tree::{
    ComparisonOperator, Expression, ExpressionKind, Identifier, LogicalOperator,
};
use crate::syntax::tokens::{Token, TokenKind};

#[derive(Clone, Debug, PartialEq)]
pub struct ParsedExpression {
    pub expression: Expression,
    pub errors: Vec<SyntaxError>,
}

pub fn parse_expression(text: &str) -> ParsedExpression {
    Parser::new(text, ExpressionTermination::EndOfText).parse()
}

pub fn parse_expression_terminated_by_closing_braces(text: &str) -> ParsedExpression {
    Parser::new(text, ExpressionTermination::ClosingBraces).parse()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ComparisonLevel {
    Equality,
    Relational,
}

struct Subtree {
    expression: Expression,
    height: usize,
}

impl Subtree {
    fn leaf(span: Span, kind: ExpressionKind) -> Self {
        Self {
            expression: Expression { span, kind },
            height: 1,
        }
    }

    fn end(&self) -> usize {
        self.expression.span.end().to_usize()
    }
}

struct Parser<'text> {
    text: &'text str,
    lexer: Lexer<'text>,
    current: Token,
    previous: Option<Token>,
    first_parser_error: Option<SyntaxError>,
}

impl<'text> Parser<'text> {
    fn new(text: &'text str, termination: ExpressionTermination) -> Self {
        let mut lexer = Lexer::new(text, termination);
        let current = lexer.next_token();
        Self {
            text,
            lexer,
            current,
            previous: None,
            first_parser_error: None,
        }
    }

    fn parse(mut self) -> ParsedExpression {
        let root = self.parse_logical_or(0);
        let error = self
            .lexer
            .take_first_error()
            .or_else(|| self.first_parser_error.take())
            .or_else(|| self.tokens_after_expression_error())
            .or_else(|| runner_depth_error(&root.expression));
        ParsedExpression {
            expression: root.expression,
            errors: error.into_iter().collect(),
        }
    }

    fn tokens_after_expression_error(&mut self) -> Option<SyntaxError> {
        if self.current.kind == TokenKind::EndOfExpression {
            return None;
        }
        let first_remaining = self.current;
        let mut remaining = vec![first_remaining.kind];
        loop {
            let token = self.lexer.next_token();
            if token.kind == TokenKind::EndOfExpression {
                break;
            }
            remaining.push(token.kind);
        }
        Some(SyntaxError {
            kind: SyntaxErrorKind::TokensAfterExpression { remaining },
            span: first_remaining.span,
        })
    }

    fn advance(&mut self) -> Token {
        let previous = self.current;
        self.current = self.lexer.next_token();
        self.previous = Some(previous);
        previous
    }

    fn has_failed(&self) -> bool {
        self.first_parser_error.is_some()
    }

    /// GitHub names the last token of an expression that ends too early: "Unexpected end of
    /// expression: '=='. Located at position 3 within expression: 1 ==".
    fn fail(&mut self, kind: SyntaxErrorKind) {
        if self.first_parser_error.is_some() {
            return;
        }
        let span = match (self.current.kind, self.previous) {
            (TokenKind::EndOfExpression, Some(previous)) => previous.span,
            _ => self.current.span,
        };
        self.first_parser_error = Some(SyntaxError { kind, span });
    }

    fn missing_operand(&self) -> Subtree {
        Subtree::leaf(
            Span::empty_at(self.current.span.start()),
            ExpressionKind::MissingAfterSyntaxError,
        )
    }

    fn token_text(&self, token: Token) -> &'text str {
        self.text
            .get(token.span.start().to_usize()..token.span.end().to_usize())
            .unwrap_or_default()
    }

    fn parse_logical_or(&mut self, depth: usize) -> Subtree {
        self.parse_logical_chain(depth, TokenKind::Or, LogicalOperator::Or)
    }

    fn parse_logical_and(&mut self, depth: usize) -> Subtree {
        self.parse_logical_chain(depth, TokenKind::And, LogicalOperator::And)
    }

    fn parse_logical_chain(
        &mut self,
        depth: usize,
        operator_token: TokenKind,
        operator: LogicalOperator,
    ) -> Subtree {
        let parse_operand = |parser: &mut Self| match operator {
            LogicalOperator::Or => parser.parse_logical_and(depth),
            LogicalOperator::And => parser.parse_comparison(depth),
        };
        let first = parse_operand(self);
        if self.current.kind != operator_token || self.has_failed() {
            return first;
        }
        let start = first.expression.span.start().to_usize();
        let mut height = first.height;
        let mut operands = vec![first.expression];
        while self.current.kind == operator_token && !self.has_failed() {
            self.advance();
            let operand = parse_operand(self);
            height = height.max(operand.height);
            operands.push(operand.expression);
        }
        let end = operands
            .last()
            .map_or(start, |operand| operand.span.end().to_usize());
        Subtree {
            expression: Expression {
                span: Span::between_offsets_saturating(start, end),
                kind: ExpressionKind::LogicalChain { operator, operands },
            },
            height: height + 1,
        }
    }

    /// Relational operators bind tighter than equality operators, and both associate to the left.
    ///
    /// - Precedence: [`Token.cs`, lines 94 to 101][precedence]
    /// - Associativity: [`Token.cs`, line 48][associativity]
    ///
    /// [precedence]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Tokens/Token.cs#L94-L101
    /// [associativity]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Tokens/Token.cs#L48
    fn parse_comparison(&mut self, depth: usize) -> Subtree {
        self.parse_comparison_level(depth, ComparisonLevel::Equality)
    }

    fn parse_comparison_level(&mut self, depth: usize, level: ComparisonLevel) -> Subtree {
        let parse_operand = |parser: &mut Self| match level {
            ComparisonLevel::Equality => {
                parser.parse_comparison_level(depth, ComparisonLevel::Relational)
            }
            ComparisonLevel::Relational => parser.parse_logical_not(depth),
        };
        let mut left = parse_operand(self);
        loop {
            let operator = match (level, self.current.kind) {
                (ComparisonLevel::Relational, TokenKind::Less) => ComparisonOperator::Less,
                (ComparisonLevel::Relational, TokenKind::LessOrEqual) => {
                    ComparisonOperator::LessOrEqual
                }
                (ComparisonLevel::Relational, TokenKind::Greater) => ComparisonOperator::Greater,
                (ComparisonLevel::Relational, TokenKind::GreaterOrEqual) => {
                    ComparisonOperator::GreaterOrEqual
                }
                (ComparisonLevel::Equality, TokenKind::Equal) => ComparisonOperator::Equal,
                (ComparisonLevel::Equality, TokenKind::NotEqual) => ComparisonOperator::NotEqual,
                _ => return left,
            };
            if self.has_failed() {
                return left;
            }
            if left.height >= PARSER_NESTING_DEPTH_LIMIT {
                self.fail(SyntaxErrorKind::NestingDepthExceedsParserLimit {
                    limit: PARSER_NESTING_DEPTH_LIMIT,
                });
                return left;
            }
            self.advance();
            let right = parse_operand(self);
            left = Subtree {
                expression: Expression {
                    span: Span::between_offsets_saturating(
                        left.expression.span.start().to_usize(),
                        right.end(),
                    ),
                    kind: ExpressionKind::Comparison {
                        operator,
                        left: Box::new(left.expression),
                        right: Box::new(right.expression),
                    },
                },
                height: left.height.max(right.height) + 1,
            };
        }
    }

    fn parse_logical_not(&mut self, depth: usize) -> Subtree {
        if depth > PARSER_NESTING_DEPTH_LIMIT {
            self.fail(SyntaxErrorKind::NestingDepthExceedsParserLimit {
                limit: PARSER_NESTING_DEPTH_LIMIT,
            });
            return self.missing_operand();
        }
        if self.current.kind != TokenKind::Not {
            return self.parse_postfix(depth);
        }
        let operator = self.advance();
        let operand = self.parse_logical_not(depth + 1);
        Subtree {
            expression: Expression {
                span: Span::between_offsets_saturating(
                    operator.span.start().to_usize(),
                    operand.end(),
                ),
                kind: ExpressionKind::LogicalNot {
                    operand: Box::new(operand.expression),
                },
            },
            height: operand.height + 1,
        }
    }

    fn parse_postfix(&mut self, depth: usize) -> Subtree {
        let mut receiver = self.parse_primary(depth);
        let start = receiver.expression.span.start().to_usize();
        while matches!(self.current.kind, TokenKind::Dot | TokenKind::LeftBracket)
            && !self.has_failed()
        {
            if receiver.height >= PARSER_NESTING_DEPTH_LIMIT {
                self.fail(SyntaxErrorKind::NestingDepthExceedsParserLimit {
                    limit: PARSER_NESTING_DEPTH_LIMIT,
                });
                break;
            }
            let receiver_height = receiver.height;
            let (kind, end) = if self.advance().kind == TokenKind::Dot {
                match self.current.kind {
                    TokenKind::Star => {
                        let star = self.advance();
                        let kind = ExpressionKind::ObjectFilter {
                            receiver: Box::new(receiver.expression),
                        };
                        (kind, star.span.end().to_usize())
                    }
                    TokenKind::Identifier => {
                        let name = self.advance();
                        let property = Identifier {
                            spelling: self.token_text(name).to_owned(),
                            span: name.span,
                        };
                        let kind = ExpressionKind::PropertyDereference {
                            receiver: Box::new(receiver.expression),
                            property,
                        };
                        (kind, name.span.end().to_usize())
                    }
                    found @ (TokenKind::EndOfExpression
                    | TokenKind::StringLiteral
                    | TokenKind::IntegerLiteral
                    | TokenKind::FloatLiteral
                    | TokenKind::LeftParenthesis
                    | TokenKind::RightParenthesis
                    | TokenKind::LeftBracket
                    | TokenKind::RightBracket
                    | TokenKind::Dot
                    | TokenKind::Not
                    | TokenKind::Less
                    | TokenKind::LessOrEqual
                    | TokenKind::Greater
                    | TokenKind::GreaterOrEqual
                    | TokenKind::Equal
                    | TokenKind::NotEqual
                    | TokenKind::And
                    | TokenKind::Or
                    | TokenKind::Comma) => {
                        self.fail(SyntaxErrorKind::UnexpectedTokenAfterDot { found });
                        break;
                    }
                }
            } else if self.current.kind == TokenKind::Star {
                self.advance();
                if self.current.kind != TokenKind::RightBracket {
                    self.fail(SyntaxErrorKind::UnexpectedTokenInsteadOfClosingBracket {
                        found: self.current.kind,
                    });
                    break;
                }
                let closing = self.advance();
                let kind = ExpressionKind::ObjectFilter {
                    receiver: Box::new(receiver.expression),
                };
                (kind, closing.span.end().to_usize())
            } else {
                let index = self.parse_logical_or(depth + 1);
                let mut end = index.end();
                if !self.has_failed() {
                    if self.current.kind == TokenKind::RightBracket {
                        end = self.advance().span.end().to_usize();
                    } else {
                        self.fail(SyntaxErrorKind::UnexpectedTokenInsteadOfClosingBracket {
                            found: self.current.kind,
                        });
                    }
                }
                let height = receiver_height.max(index.height);
                let kind = ExpressionKind::IndexAccess {
                    operand: Box::new(receiver.expression),
                    index: Box::new(index.expression),
                };
                receiver = Subtree {
                    expression: Expression {
                        span: Span::between_offsets_saturating(start, end),
                        kind,
                    },
                    height: height + 1,
                };
                continue;
            };
            receiver = Subtree {
                expression: Expression {
                    span: Span::between_offsets_saturating(start, end),
                    kind,
                },
                height: receiver_height + 1,
            };
        }
        receiver
    }

    fn parse_primary(&mut self, depth: usize) -> Subtree {
        let token = self.current;
        match token.kind {
            TokenKind::Identifier => self.parse_identifier(depth),
            TokenKind::LeftParenthesis => self.parse_grouping(depth),
            TokenKind::IntegerLiteral | TokenKind::FloatLiteral => {
                let literal = self.token_text(token);
                let kind = match parse_integer_literal(literal) {
                    Some(value) if token.kind == TokenKind::IntegerLiteral => {
                        ExpressionKind::IntegerLiteral(value)
                    }
                    Some(_) | None => ExpressionKind::FloatLiteral(parse_runner_number(literal)),
                };
                self.advance();
                Subtree::leaf(token.span, kind)
            }
            TokenKind::StringLiteral => {
                self.advance();
                let value = unescape_string_literal(self.token_text(token));
                Subtree::leaf(token.span, ExpressionKind::StringLiteral(value))
            }
            found @ (TokenKind::EndOfExpression
            | TokenKind::RightParenthesis
            | TokenKind::LeftBracket
            | TokenKind::RightBracket
            | TokenKind::Dot
            | TokenKind::Not
            | TokenKind::Less
            | TokenKind::LessOrEqual
            | TokenKind::Greater
            | TokenKind::GreaterOrEqual
            | TokenKind::Equal
            | TokenKind::NotEqual
            | TokenKind::And
            | TokenKind::Or
            | TokenKind::Star
            | TokenKind::Comma) => {
                self.fail(SyntaxErrorKind::UnexpectedTokenInsteadOfOperand { found });
                self.missing_operand()
            }
        }
    }

    fn parse_identifier(&mut self, depth: usize) -> Subtree {
        let name = self.advance();
        let spelling = self.token_text(name);
        if self.current.kind != TokenKind::LeftParenthesis {
            let kind = match spelling {
                "null" => ExpressionKind::NullLiteral,
                "true" => ExpressionKind::BooleanLiteral(true),
                "false" => ExpressionKind::BooleanLiteral(false),
                "NaN" => ExpressionKind::FloatLiteral(f64::NAN),
                "Infinity" => ExpressionKind::FloatLiteral(f64::INFINITY),
                _ => ExpressionKind::ContextAccess(Identifier {
                    spelling: spelling.to_owned(),
                    span: name.span,
                }),
            };
            return Subtree::leaf(name.span, kind);
        }
        let function = Identifier {
            spelling: spelling.to_owned(),
            span: name.span,
        };
        self.advance();
        let mut end;
        let mut arguments = Vec::new();
        let mut height = 0;
        if self.current.kind == TokenKind::RightParenthesis {
            end = self.advance().span.end().to_usize();
        } else {
            loop {
                let argument = self.parse_logical_or(depth + 1);
                end = argument.end();
                height = height.max(argument.height);
                arguments.push(argument.expression);
                if self.has_failed() {
                    break;
                }
                match self.current.kind {
                    TokenKind::RightParenthesis => {
                        end = self.advance().span.end().to_usize();
                        break;
                    }
                    TokenKind::Comma => {
                        self.advance();
                    }
                    found @ (TokenKind::EndOfExpression
                    | TokenKind::Identifier
                    | TokenKind::StringLiteral
                    | TokenKind::IntegerLiteral
                    | TokenKind::FloatLiteral
                    | TokenKind::LeftParenthesis
                    | TokenKind::LeftBracket
                    | TokenKind::RightBracket
                    | TokenKind::Dot
                    | TokenKind::Not
                    | TokenKind::Less
                    | TokenKind::LessOrEqual
                    | TokenKind::Greater
                    | TokenKind::GreaterOrEqual
                    | TokenKind::Equal
                    | TokenKind::NotEqual
                    | TokenKind::And
                    | TokenKind::Or
                    | TokenKind::Star) => {
                        self.fail(SyntaxErrorKind::UnexpectedTokenInFunctionArguments { found });
                        break;
                    }
                }
            }
        }
        Subtree {
            expression: Expression {
                span: Span::between_offsets_saturating(name.span.start().to_usize(), end),
                kind: ExpressionKind::FunctionCall {
                    function,
                    arguments,
                },
            },
            height: height + 1,
        }
    }

    fn parse_grouping(&mut self, depth: usize) -> Subtree {
        let opening = self.advance();
        let inner = self.parse_logical_or(depth + 1);
        let mut end = inner.end();
        if !self.has_failed() {
            if self.current.kind == TokenKind::RightParenthesis {
                end = self.advance().span.end().to_usize();
            } else {
                self.fail(
                    SyntaxErrorKind::UnexpectedTokenInsteadOfClosingParenthesis {
                        found: self.current.kind,
                    },
                );
            }
        }
        Subtree {
            expression: Expression {
                span: Span::between_offsets_saturating(opening.span.start().to_usize(), end),
                kind: ExpressionKind::Grouping {
                    inner: Box::new(inner.expression),
                },
            },
            height: inner.height + 1,
        }
    }
}

pub(crate) fn parse_integer_literal(literal: &str) -> Option<i32> {
    literal.parse::<i32>().ok()
}

fn unescape_string_literal(literal: &str) -> String {
    literal
        .strip_prefix('\'')
        .and_then(|rest| rest.strip_suffix('\''))
        .unwrap_or_default()
        .replace("''", "'")
}

fn runner_depth_error(root: &Expression) -> Option<SyntaxError> {
    let mut pending = vec![(root.without_enclosing_parentheses(), 1)];
    while let Some((expression, depth)) = pending.pop() {
        if depth > RUNNER_EXPRESSION_DEPTH_LIMIT {
            return Some(SyntaxError {
                kind: SyntaxErrorKind::ExpressionDepthExceedsRunnerLimit {
                    limit: RUNNER_EXPRESSION_DEPTH_LIMIT,
                },
                span: expression.leading_token_span(),
            });
        }
        for child in expression.children() {
            let child = child.without_enclosing_parentheses();
            let same_logical_operator = matches!(
                (&expression.kind, &child.kind),
                (
                    ExpressionKind::LogicalChain { operator: parent, .. },
                    ExpressionKind::LogicalChain { operator: nested, .. },
                ) if parent == nested
            );
            let child_depth = if same_logical_operator {
                depth
            } else {
                depth + 1
            };
            pending.push((child, child_depth));
        }
    }
    None
}
