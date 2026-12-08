mod go_messages;
mod go_string_quoting;

#[cfg(test)]
mod go_messages_tests;

use crate::parser::parse_expression_terminated_by_closing_braces;
use crate::syntax_tree::{Expression, ExpressionKind};
use crate::template_scanner::closing_braces_start;
use go_messages::go_message;
use go_string_quoting::{quote_like_go_string, quote_list_like_go};

pub const COVERAGE: &[&str] = &[
    "expression lexing and precedence parsing",
    "single quoted strings with doubled quote escapes and embedded delimiters",
    "UTF-8 byte offsets",
    "global context names",
    "builtin function names and argument counts",
    "case() argument parity",
];

pub const UNSUPPORTED: &[&str] = &[
    "expression type inference and operand or argument type validation",
    "object property schemas and dynamic matrix, needs, steps, inputs or jobs contexts",
    "context and special function availability at individual workflow keys",
    "format() placeholder validation and fromJSON() JSON validation",
    "configuration variable and secret declarations",
    "untrusted input and constant expression checks",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExprDiagnostic {
    pub offset: usize,
    pub message: String,
}

pub fn expression_end(source: &str) -> Option<usize> {
    closing_braces_start(source.as_bytes()).map(|start| start + 2)
}

pub fn check_expression(source: &str) -> Vec<ExprDiagnostic> {
    let parsed = parse_expression_terminated_by_closing_braces(source);
    if parsed.errors.is_empty() {
        return check_context_and_function_names(&parsed.expression);
    }
    parsed
        .errors
        .into_iter()
        .map(|error| ExprDiagnostic {
            offset: error.span.start().to_usize(),
            message: go_message(&error, source),
        })
        .collect()
}

const CONTEXTS: &[&str] = &[
    "env", "github", "inputs", "job", "matrix", "needs", "runner", "secrets", "steps", "strategy",
    "vars",
];

struct FunctionSignature {
    display: &'static str,
    parameter_count: usize,
    variadic: bool,
}

impl FunctionSignature {
    const fn fixed(display: &'static str, parameter_count: usize) -> Self {
        Self {
            display,
            parameter_count,
            variadic: false,
        }
    }

    const fn variadic(display: &'static str, parameter_count: usize) -> Self {
        Self {
            display,
            parameter_count,
            variadic: true,
        }
    }

    fn accepts(&self, argument_count: usize) -> bool {
        if self.variadic {
            argument_count >= self.parameter_count
        } else {
            argument_count == self.parameter_count
        }
    }
}

const FUNCTION_SIGNATURES: &[(&str, &[FunctionSignature])] = &[
    ("always", &[FunctionSignature::fixed("always() -> bool", 0)]),
    (
        "cancelled",
        &[FunctionSignature::fixed("cancelled() -> bool", 0)],
    ),
    (
        "case",
        &[FunctionSignature::variadic(
            "case(bool, any, any...) -> any",
            3,
        )],
    ),
    (
        "contains",
        &[
            FunctionSignature::fixed("contains(string, string) -> bool", 2),
            FunctionSignature::fixed("contains(array<any>, any) -> bool", 2),
        ],
    ),
    (
        "endswith",
        &[FunctionSignature::fixed(
            "endsWith(string, string) -> bool",
            2,
        )],
    ),
    (
        "failure",
        &[FunctionSignature::fixed("failure() -> bool", 0)],
    ),
    (
        "format",
        &[FunctionSignature::variadic(
            "format(string, any...) -> string",
            2,
        )],
    ),
    (
        "fromjson",
        &[FunctionSignature::fixed("fromJSON(string) -> any", 1)],
    ),
    (
        "hashfiles",
        &[FunctionSignature::variadic(
            "hashFiles(string...) -> string",
            1,
        )],
    ),
    (
        "join",
        &[
            FunctionSignature::fixed("join(array<string>, string) -> string", 2),
            FunctionSignature::fixed("join(array<string>) -> string", 1),
        ],
    ),
    (
        "startswith",
        &[FunctionSignature::fixed(
            "startsWith(string, string) -> bool",
            2,
        )],
    ),
    (
        "success",
        &[FunctionSignature::fixed("success() -> bool", 0)],
    ),
    (
        "tojson",
        &[FunctionSignature::fixed("toJSON(any) -> string", 1)],
    ),
];

enum PendingCheck<'tree> {
    Visit(&'tree Expression),
    CheckArgumentCount {
        lowercase_name: String,
        signatures: &'static [FunctionSignature],
        offset: usize,
        argument_count: usize,
    },
}

fn check_context_and_function_names(root: &Expression) -> Vec<ExprDiagnostic> {
    let mut diagnostics = Vec::new();
    let mut pending = vec![PendingCheck::Visit(root)];
    while let Some(check) = pending.pop() {
        match check {
            PendingCheck::Visit(expression) => match &expression.kind {
                ExpressionKind::ContextAccess(name) => {
                    if !CONTEXTS.contains(&name.case_insensitive_name().as_str()) {
                        diagnostics.push(ExprDiagnostic {
                            offset: name.span.start().to_usize(),
                            message: format!(
                                "undefined variable {}. available variables are {}",
                                quote_like_go_string(&name.spelling),
                                quote_list_like_go(CONTEXTS.iter().copied())
                            ),
                        });
                    }
                }
                ExpressionKind::FunctionCall {
                    function,
                    arguments,
                } => {
                    let lowercase_name = function.case_insensitive_name();
                    match FUNCTION_SIGNATURES
                        .iter()
                        .find(|(name, _)| *name == lowercase_name)
                    {
                        Some((_, signatures)) => {
                            pending.push(PendingCheck::CheckArgumentCount {
                                lowercase_name,
                                signatures,
                                offset: function.span.start().to_usize(),
                                argument_count: arguments.len(),
                            });
                            pending.extend(arguments.iter().rev().map(PendingCheck::Visit));
                        }
                        None => diagnostics.push(ExprDiagnostic {
                            offset: function.span.start().to_usize(),
                            message: format!(
                                "undefined function {}. available functions are {}",
                                quote_like_go_string(&function.spelling),
                                quote_list_like_go(
                                    FUNCTION_SIGNATURES.iter().map(|(name, _)| *name)
                                )
                            ),
                        }),
                    }
                }
                _ => pending.extend(
                    expression
                        .children()
                        .into_iter()
                        .rev()
                        .map(PendingCheck::Visit),
                ),
            },
            PendingCheck::CheckArgumentCount {
                lowercase_name,
                signatures,
                offset,
                argument_count,
            } => {
                if !signatures
                    .iter()
                    .any(|signature| signature.accepts(argument_count))
                {
                    for signature in signatures {
                        diagnostics.push(ExprDiagnostic {
                            offset,
                            message: format!(
                                "number of arguments is wrong. function {} takes {}{} parameters but {} arguments are given",
                                quote_like_go_string(signature.display),
                                if signature.variadic { "at least " } else { "" },
                                signature.parameter_count,
                                argument_count
                            ),
                        });
                    }
                } else if lowercase_name == "case" && argument_count % 2 == 0 {
                    diagnostics.push(ExprDiagnostic {
                        offset,
                        message: format!(
                            "case() requires an odd number of arguments (pred/value pairs + default) but got {argument_count}"
                        ),
                    });
                }
            }
        }
    }
    diagnostics
}
