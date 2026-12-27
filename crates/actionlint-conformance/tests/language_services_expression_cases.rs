use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fs;

use actionlint_conformance_testing::upstream_checkouts;
use actionlint_github_actions_expressions::builtin_functions::BuiltinFunction;
use actionlint_github_actions_expressions::constant_evaluation::ConstantValue;
use actionlint_github_actions_expressions::constant_evaluation::evaluate_constant;
use actionlint_github_actions_expressions::context_names::ContextName;
use actionlint_github_actions_expressions::expression_problems::ExpressionProblemKind;
use actionlint_github_actions_expressions::expression_sites::SiteAvailability;
use actionlint_github_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_github_actions_expressions::syntax::Expression;
use actionlint_github_actions_expressions::syntax::ExpressionKind;
use actionlint_github_actions_expressions::syntax::parse_expression;
use actionlint_github_actions_expressions::type_inference::ContextTypes;
use actionlint_github_actions_expressions::type_inference::ExpressionEnvironment;
use actionlint_github_actions_expressions::type_inference::analyze_expression;
use serde_json::Value;

const EXPRESSION_TEST_DATA_DIRECTORY: &str = "expressions/testdata";

struct ExpressionCase {
    file: String,
    expression: String,
    supplied_contexts: Vec<String>,
    expectation: CaseExpectation,
}

const EVERY_CONTEXT_AND_FUNCTION: SiteAvailability = SiteAvailability::new(&ContextName::ALL);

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
    let paths: Vec<_> = upstream_checkouts::read_pinned_upstream_directory(&directory)
        .unwrap_or_else(|error| panic!("{error}"))
        .into_iter()
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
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

fn reference_value(result: &Value) -> Option<RunnerExpressionValue> {
    match (result["kind"].as_str()?, &result["value"]) {
        ("Null", _) => Some(RunnerExpressionValue::Null),
        ("Boolean", Value::Bool(value)) => Some(RunnerExpressionValue::Boolean(*value)),
        ("String", Value::String(value)) => Some(RunnerExpressionValue::String(value.clone())),
        ("Number", Value::Number(value)) => value.as_f64().map(RunnerExpressionValue::Number),
        ("Number", Value::String(text)) => match text.as_str() {
            "NaN" => Some(RunnerExpressionValue::Number(f64::NAN)),
            "Infinity" => Some(RunnerExpressionValue::Number(f64::INFINITY)),
            "-Infinity" => Some(RunnerExpressionValue::Number(f64::NEG_INFINITY)),
            _ => None,
        },
        _ => None,
    }
}

fn same_value(left: &RunnerExpressionValue, right: &RunnerExpressionValue) -> bool {
    match (left, right) {
        (RunnerExpressionValue::Number(left), RunnerExpressionValue::Number(right)) => {
            left == right || (left.is_nan() && right.is_nan())
        }
        _ => left == right,
    }
}

struct ReferenceComparison {
    case_count: usize,
    folded_count: usize,
    parse_disagreements: BTreeSet<(String, String, &'static str)>,
    value_disagreements: Vec<(String, String, RunnerExpressionValue, RunnerExpressionValue)>,
}

fn comparison_with_the_reference() -> ReferenceComparison {
    let cases = expression_cases();
    let mut comparison = ReferenceComparison {
        case_count: cases.len(),
        folded_count: 0,
        parse_disagreements: BTreeSet::new(),
        value_disagreements: Vec::new(),
    };
    for case in cases {
        let parsed = parse_expression(&case.expression);
        let rejected = !parsed.errors.is_empty()
            || rejected_by_name_or_arity(&parsed.expression, &case.supplied_contexts);
        let disagreement = match &case.expectation {
            CaseExpectation::RejectedWhileParsing => (!rejected).then_some("accepted"),
            CaseExpectation::ParsedWithEvaluationError | CaseExpectation::ParsedWithResult(_)
                if rejected =>
            {
                Some("rejected")
            }
            CaseExpectation::ParsedWithEvaluationError => None,
            CaseExpectation::ParsedWithResult(result) => {
                if let (ConstantValue::Known(value), Some(expected)) = (
                    evaluate_constant(&parsed.expression),
                    reference_value(result),
                ) {
                    comparison.folded_count += 1;
                    if !same_value(&value, &expected) {
                        comparison.value_disagreements.push((
                            case.file.clone(),
                            case.expression.clone(),
                            value,
                            expected,
                        ));
                    }
                }
                None
            }
        };
        if let Some(verdict) = disagreement {
            comparison
                .parse_disagreements
                .insert((case.file, case.expression, verdict));
        }
    }
    comparison
}

#[test]
fn language_service_expression_cases_parse_and_fold_like_the_reference() {
    let comparison = comparison_with_the_reference();
    let recorded: BTreeSet<(String, String, &'static str)> = RECORDED_PARSE_DIFFERENCES
        .iter()
        .map(|(file, expression, verdict)| ((*file).to_owned(), (*expression).to_owned(), *verdict))
        .collect();
    similar_asserts::assert_eq!(
        actual: (comparison.parse_disagreements, comparison.value_disagreements),
        expected: (recorded, Vec::new()),
    );
}

#[test]
#[ignore = "mise run test:compatibility counts the expression cases of upstream/actions-languageservices"]
fn the_pinned_language_services_hold_1020_expression_cases_and_646_fold_to_constants() {
    let comparison = comparison_with_the_reference();
    similar_asserts::assert_eq!(
        actual: (comparison.case_count, comparison.folded_count),
        expected: (1020, 646),
    );
}
