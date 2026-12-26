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

pub use parser::ParsedExpression;
pub use parser::parse_expression;
pub use syntax_errors::PARSER_NESTING_DEPTH_LIMIT;
pub use syntax_errors::RUNNER_EXPRESSION_DEPTH_LIMIT;
pub use syntax_errors::RUNNER_EXPRESSION_LENGTH_LIMIT;
pub use syntax_errors::SyntaxError;
pub use syntax_errors::SyntaxErrorKind;
pub use syntax_errors::UnexpectedInput;
pub use syntax_errors::runner_expression_length;
pub use syntax_tree::ComparisonOperator;
pub use syntax_tree::Expression;
pub use syntax_tree::ExpressionKind;
pub use syntax_tree::Identifier;
pub use syntax_tree::LogicalOperator;
pub use syntax_tree::PreorderExpressionIterator;
pub use template_scanner::TemplateExpressionLocation;
pub use template_scanner::TemplateExpressionScan;
pub use template_scanner::UnterminatedTemplateExpression;
pub use template_scanner::scan_template_expressions;
pub use tokens::TokenKind;
