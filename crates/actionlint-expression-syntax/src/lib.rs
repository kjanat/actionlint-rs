mod first_slice_compatibility;
mod lexer;
mod parser;
mod syntax_errors;
mod syntax_tree;
mod template_scanner;
mod tokens;

#[cfg(test)]
mod first_slice_compatibility_tests;
#[cfg(test)]
mod lexer_tests;
#[cfg(test)]
mod parser_tests;
#[cfg(test)]
mod syntax_tree_tests;
#[cfg(test)]
mod template_scanner_tests;

pub use first_slice_compatibility::{
    COVERAGE, ExprDiagnostic, UNSUPPORTED, check_expression, expression_end,
};
pub use lexer::{LexedExpression, lex_expression};
pub use parser::{ParsedExpression, parse_expression};
pub use syntax_errors::{
    ExpectedCharacters, PARSER_NESTING_DEPTH_LIMIT, RUNNER_EXPRESSION_DEPTH_LIMIT, SyntaxError,
    SyntaxErrorKind, UnexpectedInput,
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
