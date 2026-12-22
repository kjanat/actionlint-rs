mod lexer;
mod parser;
mod syntax_errors;
mod syntax_tree;
mod template_scanner;
mod tokens;

#[cfg(test)]
mod lexer_tests;
#[cfg(test)]
mod parser_tests;
#[cfg(test)]
mod syntax_tree_tests;
#[cfg(test)]
mod template_scanner_tests;

pub use lexer::{LexedExpression, lex_expression};
pub use parser::{
    ParsedExpression, parse_expression, parse_expression_terminated_by_closing_braces,
};
pub use syntax_errors::{
    ExpectedCharacters, PARSER_NESTING_DEPTH_LIMIT, RUNNER_EXPRESSION_DEPTH_LIMIT,
    RUNNER_EXPRESSION_LENGTH_LIMIT, SyntaxError, SyntaxErrorKind, UnexpectedInput,
    runner_expression_length, runner_position_in_expression,
};
pub use syntax_tree::{
    ComparisonOperator, Expression, ExpressionKind, Identifier, LogicalOperator,
    PreorderExpressionIterator,
};
pub use template_scanner::{
    TemplateExpressionLocation, TemplateExpressionScan, UnterminatedTemplateExpression,
    scan_template_expressions,
};
pub use tokens::{Token, TokenKind};
