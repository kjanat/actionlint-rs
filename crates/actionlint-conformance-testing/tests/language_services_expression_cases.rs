use std::collections::BTreeMap;
use std::fs;

use actionlint_conformance_testing::upstream_checkouts;
use actionlint_expression_semantics::{
    BuiltinFunction, ConstantValue, ContextName, ContextTypes, ExpressionEnvironment,
    ExpressionProblemKind, SiteAvailability, analyze_expression, evaluate_constant,
};
use actionlint_expression_syntax::{Expression, ExpressionKind, parse_expression};
use actionlint_github_runner_compatibility::LooseJsonValue;
use serde_json::Value;

const EXPRESSION_TEST_DATA_DIRECTORY: &str = "expressions/testdata";

struct ExpressionCase {
    file: String,
    expression: String,
    supplied_contexts: Vec<String>,
    expectation: CaseExpectation,
}

const EVERY_CONTEXT_AND_FUNCTION: SiteAvailability = SiteAvailability {
    contexts: &ContextName::ALL,
    special_functions: &[],
};

/// The workflow template reader rejects an empty expression, as a test case of the language
/// services expects.
///
/// - the empty expression: [`errors-empty-expression.yml`, line 8][empty-expression]
/// - the expected error: [`errors-empty-expression.yml`, line 13][expected-error]
///
/// [empty-expression]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/testdata/reader/errors-empty-expression.yml#L8
/// [expected-error]: https://github.com/actions/languageservices/blob/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/testdata/reader/errors-empty-expression.yml#L13
const RECORDED_PARSE_DIFFERENCES: [(&str, &str, &str); 1] = [("basic.json", "", "rejected")];

fn rejected_by_name_or_arity(expression: &Expression, supplied_contexts: &[String]) -> bool {
    let unknown_context =
        expression
            .self_and_descendants_in_preorder()
            .any(|node| match &node.kind {
                ExpressionKind::ContextAccess(name) => !supplied_contexts
                    .iter()
                    .any(|context| context.eq_ignore_ascii_case(&name.spelling)),
                ExpressionKind::NullLiteral
                | ExpressionKind::BooleanLiteral(_)
                | ExpressionKind::IntegerLiteral(_)
                | ExpressionKind::FloatLiteral(_)
                | ExpressionKind::StringLiteral(_)
                | ExpressionKind::PropertyDereference { .. }
                | ExpressionKind::IndexAccess { .. }
                | ExpressionKind::ObjectFilter { .. }
                | ExpressionKind::FunctionCall { .. }
                | ExpressionKind::LogicalNot { .. }
                | ExpressionKind::Comparison { .. }
                | ExpressionKind::LogicalChain { .. }
                | ExpressionKind::Grouping { .. }
                | ExpressionKind::MissingAfterSyntaxError => false,
            });
    let context_types = ContextTypes::new();
    let analysis = analyze_expression(
        expression,
        &ExpressionEnvironment {
            availability: EVERY_CONTEXT_AND_FUNCTION,
            context_types: &context_types,
        },
    );
    let rejected_call = analysis.problems.iter().any(|problem| {
        matches!(
            problem.kind,
            ExpressionProblemKind::UnknownFunction { .. }
                | ExpressionProblemKind::WrongArgumentCount { .. }
                | ExpressionProblemKind::EvenArgumentCountForCase { .. }
                | ExpressionProblemKind::SpecialFunctionNotAvailable {
                    function: BuiltinFunction::HashFiles
                        | BuiltinFunction::Success
                        | BuiltinFunction::Always
                        | BuiltinFunction::Cancelled
                        | BuiltinFunction::Failure,
                    ..
                }
        )
    });
    unknown_context || rejected_call
}

enum CaseExpectation {
    RejectedWhileParsing,
    ParsedWithResult(Value),
    ParsedWithEvaluationError,
}

fn expression_cases() -> Vec<ExpressionCase> {
    let directory =
        upstream_checkouts::actions_languageservices().join(EXPRESSION_TEST_DATA_DIRECTORY);
    let mut paths: Vec<_> = fs::read_dir(&directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    paths.sort();
    let mut cases = Vec::new();
    for path in paths {
        let file = path.file_name().unwrap().to_string_lossy().into_owned();
        let groups: BTreeMap<String, Vec<Value>> =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        for case in groups.into_values().flatten() {
            let expression = case["expr"].as_str().unwrap().to_owned();
            let expectation = match case["err"]["kind"].as_str() {
                Some("lexing" | "parsing") => CaseExpectation::RejectedWhileParsing,
                Some("evaluation") => CaseExpectation::ParsedWithEvaluationError,
                Some(other) => panic!("{file}: unknown error kind {other}"),
                None => CaseExpectation::ParsedWithResult(case["result"].clone()),
            };
            let supplied_contexts = case["contexts"]
                .as_object()
                .map(|contexts| contexts.keys().cloned().collect())
                .unwrap_or_default();
            cases.push(ExpressionCase {
                file: file.clone(),
                expression,
                supplied_contexts,
                expectation,
            });
        }
    }
    cases
}

fn reference_value(result: &Value) -> Option<LooseJsonValue> {
    match (result["kind"].as_str()?, &result["value"]) {
        ("Null", _) => Some(LooseJsonValue::Null),
        ("Boolean", Value::Bool(value)) => Some(LooseJsonValue::Boolean(*value)),
        ("String", Value::String(value)) => Some(LooseJsonValue::String(value.clone())),
        ("Number", Value::Number(value)) => value.as_f64().map(LooseJsonValue::Number),
        ("Number", Value::String(text)) => match text.as_str() {
            "NaN" => Some(LooseJsonValue::Number(f64::NAN)),
            "Infinity" => Some(LooseJsonValue::Number(f64::INFINITY)),
            "-Infinity" => Some(LooseJsonValue::Number(f64::NEG_INFINITY)),
            _ => None,
        },
        _ => None,
    }
}

fn same_value(left: &LooseJsonValue, right: &LooseJsonValue) -> bool {
    match (left, right) {
        (LooseJsonValue::Number(left), LooseJsonValue::Number(right)) => {
            left == right || (left.is_nan() && right.is_nan())
        }
        _ => left == right,
    }
}

#[test]
fn language_service_expression_cases_parse_and_fold_like_the_reference() {
    let cases = expression_cases();
    assert_eq!(
        cases.len(),
        1020,
        "the case inventory of the pinned checkout changed"
    );
    let mut parse_disagreements = Vec::new();
    let mut value_disagreements = Vec::new();
    let mut folded = 0;
    for case in &cases {
        let parsed = parse_expression(&case.expression);
        let rejected = !parsed.errors.is_empty()
            || rejected_by_name_or_arity(&parsed.expression, &case.supplied_contexts);
        match &case.expectation {
            CaseExpectation::RejectedWhileParsing => {
                if !rejected {
                    parse_disagreements.push((&case.file, &case.expression, "accepted"));
                }
            }
            CaseExpectation::ParsedWithEvaluationError => {
                if rejected {
                    parse_disagreements.push((&case.file, &case.expression, "rejected"));
                }
            }
            CaseExpectation::ParsedWithResult(result) => {
                if rejected {
                    parse_disagreements.push((&case.file, &case.expression, "rejected"));
                    continue;
                }
                let (ConstantValue::Known(value), Some(expected)) = (
                    evaluate_constant(&parsed.expression),
                    reference_value(result),
                ) else {
                    continue;
                };
                folded += 1;
                if !same_value(&value, &expected) {
                    value_disagreements.push((&case.file, &case.expression, value, expected));
                }
            }
        }
    }
    let recorded: Vec<(&String, &String, &str)> = parse_disagreements
        .iter()
        .copied()
        .filter(|(file, expression, verdict)| {
            RECORDED_PARSE_DIFFERENCES.contains(&(file.as_str(), expression.as_str(), verdict))
        })
        .collect();
    assert_eq!(
        recorded.len(),
        RECORDED_PARSE_DIFFERENCES.len(),
        "a recorded difference is gone"
    );
    parse_disagreements.retain(|disagreement| !recorded.contains(disagreement));
    assert_eq!(parse_disagreements, [], "parse verdicts differ");
    assert_eq!(value_disagreements, [], "constant values differ");
    assert!(folded > 400, "only {folded} cases folded to constants");
}
