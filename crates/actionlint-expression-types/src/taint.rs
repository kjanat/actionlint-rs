use actionlint_expression_syntax::{Expression, ExpressionKind, LogicalOperator};
use actionlint_source_text::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaintSource {
    UntrustedEventInput { paths: Vec<String> },
    Secret { name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueShape {
    Text,
    ListOfText,
    Container,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaintedValue {
    pub span: Span,
    pub source: TaintSource,
    pub shape: ValueShape,
}

#[derive(Debug)]
struct UntrustedProperty {
    name: &'static str,
    children: &'static [UntrustedProperty],
}

const ARRAY_ELEMENT: &str = "*";

const fn leaf(name: &'static str) -> UntrustedProperty {
    UntrustedProperty {
        name,
        children: &[],
    }
}

const fn node(name: &'static str, children: &'static [UntrustedProperty]) -> UntrustedProperty {
    UntrustedProperty { name, children }
}

const NAME_AND_EMAIL: &[UntrustedProperty] = &[leaf("name"), leaf("email")];

const COMMIT: &[UntrustedProperty] = &[
    leaf("message"),
    node("committer", NAME_AND_EMAIL),
    node("author", NAME_AND_EMAIL),
];

/// The table follows `BuiltinUntrustedInputs` in the Go implementation, without
/// `github.event.review_comment.body` and
/// `github.event.workflow_run.head_repository.{default_branch,homepage}`. Neither event payload
/// catalogue lists these paths on any event payload.
///
/// - `BuiltinUntrustedInputs`: [`script-injection-inputs.go`, line 91][untrusted-inputs]
/// - The catalogue of the Go implementation: [`payload_catalogue.json`][go-catalogue]
/// - The catalogue of the language services: [`webhooks.json`][languageservices-catalogue]
///
/// [untrusted-inputs]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/security/script-injection-inputs.go#L91
/// [go-catalogue]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/contexts/events/payload_catalogue.json
/// [languageservices-catalogue]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/languageservice/src/context-providers/events/webhooks.json
const UNTRUSTED_GITHUB_CONTEXT: UntrustedProperty = node(
    "github",
    &[
        node(
            "event",
            &[
                node("issue", &[leaf("title"), leaf("body")]),
                node(
                    "pull_request",
                    &[
                        leaf("title"),
                        leaf("body"),
                        node(
                            "head",
                            &[
                                leaf("ref"),
                                leaf("label"),
                                node("repo", &[leaf("default_branch")]),
                            ],
                        ),
                    ],
                ),
                node("comment", &[leaf("body")]),
                node("review", &[leaf("body")]),
                node(
                    "pages",
                    &[node(
                        ARRAY_ELEMENT,
                        &[leaf("page_name"), leaf("title"), leaf("summary")],
                    )],
                ),
                node("commits", &[node(ARRAY_ELEMENT, COMMIT)]),
                node("head_commit", COMMIT),
                node("discussion", &[leaf("title"), leaf("body")]),
                node("workflow", &[leaf("name"), leaf("path")]),
                node(
                    "workflow_run",
                    &[
                        node("actor", NAME_AND_EMAIL),
                        node("triggering_actor", NAME_AND_EMAIL),
                        node(
                            "head_repository",
                            &[leaf("description"), node("owner", NAME_AND_EMAIL)],
                        ),
                        leaf("head_branch"),
                        leaf("name"),
                        leaf("path"),
                        node(
                            "referenced_workflows",
                            &[node(ARRAY_ELEMENT, &[leaf("ref"), leaf("path")])],
                        ),
                        node(
                            "pull_requests",
                            &[node(ARRAY_ELEMENT, &[node("head", &[leaf("ref")])])],
                        ),
                        leaf("display_title"),
                        node("head_commit", COMMIT),
                    ],
                ),
            ],
        ),
        leaf("head_ref"),
    ],
);

#[derive(Debug, Clone)]
struct Position {
    path: Vec<&'static str>,
    property: &'static UntrustedProperty,
}

impl Position {
    fn child(&self, name: &str) -> Option<Self> {
        self.property
            .children
            .iter()
            .find(|child| child.name.eq_ignore_ascii_case(name))
            .map(|child| self.descend(child))
    }

    fn array_element(&self) -> Option<Self> {
        self.child(ARRAY_ELEMENT)
    }

    fn descend(&self, child: &'static UntrustedProperty) -> Self {
        let mut path = self.path.clone();
        path.push(child.name);
        Self {
            path,
            property: child,
        }
    }

    fn is_leaf(&self) -> bool {
        self.property.children.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filtering {
    Element,
    FilteredList,
}

#[derive(Debug, Clone)]
enum AccessValue {
    Untrusted {
        positions: Vec<Position>,
        filtering: Filtering,
    },
    SecretsContext,
    Secret {
        name: String,
    },
    GithubContext,
    Untainted,
}

fn access_value(expression: &Expression) -> Option<AccessValue> {
    match &expression.kind {
        ExpressionKind::ContextAccess(name) => Some(match name.case_insensitive_name().as_str() {
            "github" => AccessValue::GithubContext,
            "secrets" => AccessValue::SecretsContext,
            _ => AccessValue::Untainted,
        }),
        ExpressionKind::PropertyDereference { receiver, property } => {
            Some(property_access(access_value(receiver)?, &property.spelling))
        }
        ExpressionKind::IndexAccess { operand, index } => {
            let operand = access_value(operand)?;
            Some(if let ExpressionKind::StringLiteral(key) = &index.kind {
                property_access(operand, key)
            } else {
                element_access(operand)
            })
        }
        ExpressionKind::ObjectFilter { receiver } => Some(object_filter(access_value(receiver)?)),
        ExpressionKind::Grouping { inner } => access_value(inner),
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::MissingAfterSyntaxError => None,
    }
}

fn github_root() -> Position {
    Position {
        path: vec![UNTRUSTED_GITHUB_CONTEXT.name],
        property: &UNTRUSTED_GITHUB_CONTEXT,
    }
}

fn property_access(value: AccessValue, property: &str) -> AccessValue {
    match value {
        AccessValue::GithubContext if property.eq_ignore_ascii_case("token") => {
            AccessValue::Secret {
                name: "github.token".to_owned(),
            }
        }
        AccessValue::GithubContext => untrusted(
            github_root().child(property).into_iter().collect(),
            Filtering::Element,
        ),
        AccessValue::SecretsContext => AccessValue::Secret {
            name: format!("secrets.{property}"),
        },
        AccessValue::Untrusted {
            positions,
            filtering,
        } => untrusted(
            positions
                .iter()
                .filter_map(|position| position.child(property))
                .collect(),
            filtering,
        ),
        AccessValue::Secret { .. } | AccessValue::Untainted => AccessValue::Untainted,
    }
}

fn element_access(value: AccessValue) -> AccessValue {
    match value {
        AccessValue::Untrusted {
            positions,
            filtering: Filtering::FilteredList,
        } => untrusted(positions, Filtering::Element),
        AccessValue::Untrusted {
            positions,
            filtering: Filtering::Element,
        } => untrusted(
            positions
                .iter()
                .filter_map(Position::array_element)
                .collect(),
            Filtering::Element,
        ),
        AccessValue::SecretsContext => AccessValue::Secret {
            name: "secrets".to_owned(),
        },
        AccessValue::GithubContext | AccessValue::Secret { .. } | AccessValue::Untainted => {
            AccessValue::Untainted
        }
    }
}

fn object_filter(value: AccessValue) -> AccessValue {
    let positions = match value {
        AccessValue::GithubContext => vec![github_root()],
        AccessValue::Untrusted { positions, .. } => positions,
        AccessValue::SecretsContext | AccessValue::Secret { .. } | AccessValue::Untainted => {
            return AccessValue::Untainted;
        }
    };
    let mut filtered = Vec::new();
    for position in &positions {
        match position.array_element() {
            Some(element) => filtered.push(element),
            None => filtered.extend(
                position
                    .property
                    .children
                    .iter()
                    .map(|child| position.descend(child)),
            ),
        }
    }
    untrusted(filtered, Filtering::FilteredList)
}

fn untrusted(positions: Vec<Position>, filtering: Filtering) -> AccessValue {
    if positions.is_empty() {
        AccessValue::Untainted
    } else {
        AccessValue::Untrusted {
            positions,
            filtering,
        }
    }
}

fn tainted_values_of_access(expression: &Expression, value: AccessValue) -> Vec<TaintedValue> {
    match value {
        AccessValue::Untrusted {
            positions,
            filtering,
        } => {
            let leaves: Vec<String> = positions
                .iter()
                .filter(|position| position.is_leaf())
                .map(|position| position.path.join("."))
                .collect();
            let (paths, shape) = match (leaves.is_empty(), filtering) {
                (false, Filtering::Element) => (leaves, ValueShape::Text),
                (false, Filtering::FilteredList) => (leaves, ValueShape::ListOfText),
                (true, _) => (
                    positions
                        .iter()
                        .map(|position| position.path.join("."))
                        .collect(),
                    ValueShape::Container,
                ),
            };
            vec![TaintedValue {
                span: expression.span,
                source: TaintSource::UntrustedEventInput { paths },
                shape,
            }]
        }
        AccessValue::Secret { name } => vec![TaintedValue {
            span: expression.span,
            source: TaintSource::Secret { name },
            shape: ValueShape::Text,
        }],
        AccessValue::SecretsContext => vec![TaintedValue {
            span: expression.span,
            source: TaintSource::Secret {
                name: "secrets".to_owned(),
            },
            shape: ValueShape::Container,
        }],
        AccessValue::GithubContext => vec![TaintedValue {
            span: expression.span,
            source: TaintSource::UntrustedEventInput {
                paths: vec!["github".to_owned()],
            },
            shape: ValueShape::Container,
        }],
        AccessValue::Untainted => Vec::new(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConstantTruthiness {
    Truthy,
    Falsy,
    Unknown,
}

fn constant_truthiness(expression: &Expression) -> ConstantTruthiness {
    match &expression.kind {
        ExpressionKind::NullLiteral | ExpressionKind::BooleanLiteral(false) => {
            ConstantTruthiness::Falsy
        }
        ExpressionKind::BooleanLiteral(true) => ConstantTruthiness::Truthy,
        ExpressionKind::IntegerLiteral(value) if *value == 0 => ConstantTruthiness::Falsy,
        ExpressionKind::IntegerLiteral(_) => ConstantTruthiness::Truthy,
        ExpressionKind::FloatLiteral(value) if *value == 0.0 || value.is_nan() => {
            ConstantTruthiness::Falsy
        }
        ExpressionKind::FloatLiteral(_) => ConstantTruthiness::Truthy,
        ExpressionKind::StringLiteral(text) if text.is_empty() => ConstantTruthiness::Falsy,
        ExpressionKind::StringLiteral(_) => ConstantTruthiness::Truthy,
        ExpressionKind::Grouping { inner } => constant_truthiness(inner),
        ExpressionKind::ContextAccess(_)
        | ExpressionKind::PropertyDereference { .. }
        | ExpressionKind::IndexAccess { .. }
        | ExpressionKind::ObjectFilter { .. }
        | ExpressionKind::FunctionCall { .. }
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::LogicalChain { .. }
        | ExpressionKind::MissingAfterSyntaxError => ConstantTruthiness::Unknown,
    }
}

fn rendered_as_text(values: Vec<TaintedValue>) -> Vec<TaintedValue> {
    values
        .into_iter()
        .filter(|value| value.shape == ValueShape::Text)
        .collect()
}

fn as_text(values: Vec<TaintedValue>) -> Vec<TaintedValue> {
    values
        .into_iter()
        .map(|value| TaintedValue {
            shape: ValueShape::Text,
            ..value
        })
        .collect()
}

/// Each case follows the runner function of the same name, and an object or array becomes the text
/// `Object` or `Array`.
///
/// - The functions: [`Functions` directory][functions]
/// - The text of an object or array: [`EvaluationResult.cs`, lines 137 to 159][convert-to-string]
///
/// [functions]: https://github.com/actions/runner/tree/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Functions
/// [convert-to-string]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/EvaluationResult.cs#L137-L159
fn function_result(name: &str, arguments: &[Expression]) -> Vec<TaintedValue> {
    match name.to_ascii_lowercase().as_str() {
        "contains" | "startswith" | "endswith" | "hashfiles" | "success" | "always" | "failure"
        | "cancelled" => Vec::new(),
        "format" => arguments
            .iter()
            .flat_map(|argument| rendered_as_text(tainted_values_reaching_result(argument)))
            .collect(),
        "join" => arguments
            .iter()
            .enumerate()
            .flat_map(|(index, argument)| {
                tainted_values_reaching_result(argument)
                    .into_iter()
                    .filter(move |value| {
                        value.shape == ValueShape::Text
                            || index == 0 && value.shape == ValueShape::ListOfText
                    })
            })
            .map(|value| TaintedValue {
                shape: ValueShape::Text,
                ..value
            })
            .collect(),
        "tojson" | "fromjson" => as_text(
            arguments
                .iter()
                .flat_map(tainted_values_reaching_result)
                .collect(),
        ),
        "case" => {
            let mut values = Vec::new();
            let (pairs, remainder) = arguments.as_chunks::<2>();
            for [condition, value] in pairs {
                match constant_truthiness(condition) {
                    ConstantTruthiness::Falsy => continue,
                    ConstantTruthiness::Truthy => {
                        values.extend(tainted_values_reaching_result(value));
                        return values;
                    }
                    ConstantTruthiness::Unknown => {
                        values.extend(tainted_values_reaching_result(value));
                    }
                }
            }
            for default in remainder {
                values.extend(tainted_values_reaching_result(default));
            }
            values
        }
        _ => arguments
            .iter()
            .flat_map(tainted_values_reaching_result)
            .collect(),
    }
}

pub fn tainted_values_reaching_result(expression: &Expression) -> Vec<TaintedValue> {
    if let Some(value) = access_value(expression) {
        return tainted_values_of_access(expression, value);
    }
    match &expression.kind {
        ExpressionKind::FunctionCall {
            function,
            arguments,
        } => function_result(&function.spelling, arguments),
        // The runner returns the first truthy operand of `||` and the first falsy operand of `&&`.
        //
        // - `||`: [`Or.cs`, line 41][or]
        // - `&&`: [`And.cs`, line 41][and]
        //
        // [or]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/Or.cs#L41
        // [and]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Operators/And.cs#L41
        ExpressionKind::LogicalChain {
            operator: LogicalOperator::Or,
            operands,
        } => {
            let mut values = Vec::new();
            for operand in operands {
                values.extend(tainted_values_reaching_result(operand));
                if constant_truthiness(operand) == ConstantTruthiness::Truthy {
                    break;
                }
            }
            values
        }
        ExpressionKind::LogicalChain {
            operator: LogicalOperator::And,
            operands,
        } => {
            if operands
                .iter()
                .any(|operand| constant_truthiness(operand) == ConstantTruthiness::Falsy)
            {
                return Vec::new();
            }
            operands
                .last()
                .map(tainted_values_reaching_result)
                .unwrap_or_default()
        }
        ExpressionKind::Grouping { inner } => tainted_values_reaching_result(inner),
        ExpressionKind::PropertyDereference { receiver, .. }
        | ExpressionKind::ObjectFilter { receiver } => computed_receiver_values(receiver),
        ExpressionKind::IndexAccess { operand, .. } => computed_receiver_values(operand),
        ExpressionKind::NullLiteral
        | ExpressionKind::BooleanLiteral(_)
        | ExpressionKind::IntegerLiteral(_)
        | ExpressionKind::FloatLiteral(_)
        | ExpressionKind::StringLiteral(_)
        | ExpressionKind::ContextAccess(_)
        | ExpressionKind::LogicalNot { .. }
        | ExpressionKind::Comparison { .. }
        | ExpressionKind::MissingAfterSyntaxError => Vec::new(),
    }
}

/// An access into a computed value, such as a property of a `fromJSON()` result, carries the
/// untrusted inputs of that value, as the Go implementation reports every untrusted access inside
/// a function call when it leaves the call.
///
/// - [`script-injection-inputs.go`, lines 494 to 504][leave-function-call]
///
/// [leave-function-call]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/security/script-injection-inputs.go#L494-L504
fn computed_receiver_values(receiver: &Expression) -> Vec<TaintedValue> {
    tainted_values_reaching_result(receiver)
}

pub fn tainted_values_in_rendered_text(expression: &Expression) -> Vec<TaintedValue> {
    rendered_as_text(tainted_values_reaching_result(expression))
}
