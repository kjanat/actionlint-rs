mod taint;

use actionlint_github_actions_expressions::builtin_functions::ArgumentCountRange;
use actionlint_github_actions_expressions::builtin_functions::BuiltinFunction;
use actionlint_github_actions_expressions::builtin_functions::ParameterType;
use actionlint_github_actions_expressions::constant_condition_truth::ConditionTruth;
use actionlint_github_actions_expressions::constant_condition_truth::constant_condition_truth;
use actionlint_github_actions_expressions::constant_condition_truth::constant_truth_of_a_whole_condition;
use actionlint_github_actions_expressions::constant_evaluation::ConstantValue;
use actionlint_github_actions_expressions::constant_evaluation::evaluate_constant;
use actionlint_github_actions_expressions::context_names::ContextName;
use actionlint_github_actions_expressions::expression_problems::ConfigurationVariableNameDefect;
use actionlint_github_actions_expressions::expression_problems::ExpressionProblemKind;
use actionlint_github_actions_expressions::expression_problems::JsonArgumentDefect;
use actionlint_github_actions_expressions::expression_sites::ExpressionSite;
use actionlint_github_actions_expressions::format_strings::FormatStringScan;
use actionlint_github_actions_expressions::format_strings::scan_format_string;
use actionlint_github_actions_expressions::runner_values::LooseJsonReadFailure;
use actionlint_github_actions_expressions::runner_values::RunnerExpressionValue;
use actionlint_github_actions_expressions::runner_values::read_loose_json;
use actionlint_github_actions_expressions::syntax::parse_expression;
use actionlint_github_actions_expressions::type_inference::ContextTypes;
use actionlint_github_actions_expressions::type_inference::ExpressionEnvironment;
use actionlint_github_actions_expressions::type_inference::analyze_expression;
use actionlint_github_actions_expressions::value_types::ArrayOrigin;
use actionlint_github_actions_expressions::value_types::ObjectType;
use actionlint_github_actions_expressions::value_types::OtherProperties;
use actionlint_github_actions_expressions::value_types::ValueType;

fn context_types() -> ContextTypes {
    ContextTypes::new()
        .with_context(
            ContextName::Github,
            ObjectType::strict()
                .with_property("ref", ValueType::String)
                .with_property("event", ObjectType::loose().into_value_type())
                .into_value_type(),
        )
        .with_context(
            ContextName::Matrix,
            ObjectType::strict()
                .with_property(
                    "shapes",
                    ValueType::array_of(
                        ObjectType::strict()
                            .with_property("Size", ValueType::Number)
                            .into_value_type(),
                    ),
                )
                .with_property("names", ValueType::array_of(ValueType::String))
                .into_value_type(),
        )
        .with_context(
            ContextName::Env,
            ObjectType::map_of(ValueType::String).into_value_type(),
        )
        .with_context(
            ContextName::Vars,
            ObjectType::map_of(ValueType::String).into_value_type(),
        )
}

fn analyze_at(text: &str, site: ExpressionSite) -> (ValueType, Vec<ExpressionProblemKind>) {
    let parsed = parse_expression(text);
    similar_asserts::assert_eq!(actual: parsed.errors, expected: [], "{text}");
    let types = context_types();
    let analysis = analyze_expression(
        &parsed.expression,
        &ExpressionEnvironment {
            availability: site.availability(),
            context_types: &types,
        },
    );
    (
        analysis.value_type,
        analysis
            .problems
            .into_iter()
            .map(|problem| problem.kind)
            .collect(),
    )
}

fn syntax_defect_from_the_loose_json_reader(json: &str) -> JsonArgumentDefect {
    match read_loose_json(json) {
        Err(LooseJsonReadFailure::Syntax(error)) => JsonArgumentDefect::Syntax {
            reason: error.reason,
            byte_offset: error.byte_offset,
        },
        other => panic!("{other:?}"),
    }
}

fn analyze(text: &str) -> (ValueType, Vec<ExpressionProblemKind>) {
    analyze_at(text, ExpressionSite::JobStepRunScript)
}

fn value_type(text: &str) -> ValueType {
    let (value_type, problems) = analyze(text);
    similar_asserts::assert_eq!(actual: problems, expected: [], "{text}");
    value_type
}

#[test]
fn literals_operators_and_functions_have_their_runner_types() {
    for (text, expected) in [
        ("null", "null"),
        ("true", "bool"),
        ("1", "number"),
        ("1.5", "number"),
        ("NaN", "number"),
        ("'text'", "string"),
        ("!github.ref", "bool"),
        ("github.ref == 'x'", "bool"),
        ("github.ref || 'x'", "string"),
        ("github.ref && 1", "any"),
        ("(github.ref)", "string"),
        ("contains('a', 'b')", "bool"),
        ("format('{0}', 1)", "string"),
        ("join(matrix.names)", "string"),
        ("toJSON(github)", "string"),
        ("fromJSON(github.ref)", "any"),
        (
            "fromJSON('{\"a\": [1, 2], \"b\": null}')",
            "{a: array<number>; b: null}",
        ),
        ("fromJSON('[]')", "array<any>"),
        ("case(true, 'a', false, 'b', 'c')", "string"),
        ("case(true, 'a', 1)", "any"),
        ("hashFiles('a')", "string"),
        ("github.event", "object"),
        ("env", "{string => string}"),
        ("matrix.shapes", "array<{Size: number}>"),
        ("matrix.shapes.*.size", "array<number>"),
        ("matrix.shapes[0].SIZE", "number"),
        ("matrix.names.*", "array<string>"),
        ("github.*", "array<any>"),
        ("env.*", "array<string>"),
        ("github.event.*.x", "array<any>"),
        ("github.event.anything", "any"),
        ("github['REF']", "string"),
        ("github[github.ref]", "any"),
        ("env[github.ref]", "string"),
        ("inputs.anything", "any"),
    ] {
        similar_asserts::assert_eq!(actual: value_type(text).to_string(), expected: expected, "{text}");
    }
    similar_asserts::assert_eq!(
        actual: analyze_at("success() && always()", ExpressionSite::JobStepCondition).0,
        expected: ValueType::Boolean
    );
}

#[test]
fn contexts_and_functions_resolve_without_case() {
    similar_asserts::assert_eq!(actual: value_type("GITHUB.Ref"), expected: ValueType::String);
    similar_asserts::assert_eq!(actual: value_type("Contains('a', 'b')"), expected: ValueType::Boolean);
    similar_asserts::assert_eq!(
        actual: ContextName::from_spelling("STEPS"),
        expected: Some(ContextName::Steps)
    );
    similar_asserts::assert_eq!(
        actual: BuiltinFunction::from_spelling("TOjson"),
        expected: Some(BuiltinFunction::ToJson)
    );
    similar_asserts::assert_eq!(actual: BuiltinFunction::from_spelling("nope"), expected: None);
}

#[test]
fn names_that_do_not_resolve_are_problems() {
    let (_, problems) = analyze("unknown.x || success || nope(1) || github.nope");
    similar_asserts::assert_eq!(
        actual: problems,
        expected: [
            ExpressionProblemKind::UnknownContext {
                spelling: "unknown".to_owned()
            },
            ExpressionProblemKind::FunctionNameWithoutCall {
                function: BuiltinFunction::Success,
                spelling: "success".to_owned()
            },
            ExpressionProblemKind::UnknownFunction {
                spelling: "nope".to_owned()
            },
            ExpressionProblemKind::UnknownProperty {
                property: "nope".to_owned(),
                receiver: context_types().type_of(ContextName::Github),
            },
        ]
    );
}

/// The runner schema gives `snapshot-if` the contexts and functions of `step-if`:
/// [`workflow-v1.0.json`, line 2192][snapshot-if]. GitHub run 49587902321 accepted `env` in
/// `snapshot.if` at load.
///
/// [snapshot-if]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Sdk/WorkflowParser/workflow-v1.0.json#L2192
#[test]
fn a_snapshot_condition_takes_the_contexts_and_functions_of_a_step_condition() {
    similar_asserts::assert_eq!(
        actual: ExpressionSite::JobSnapshotCondition.availability(),
        expected: ExpressionSite::JobStepCondition.availability()
    );
    let (_, problems) = analyze_at(
        "env.X && runner.os && steps.a.outcome && job.status && success() && hashFiles('a')",
        ExpressionSite::JobSnapshotCondition,
    );
    similar_asserts::assert_eq!(actual: problems, expected: []);
}

#[test]
fn a_context_unavailable_at_the_site_has_no_properties_to_check() {
    similar_asserts::assert_eq!(
        actual: analyze_at("matrix.nope", ExpressionSite::WorkflowRunName),
        expected: (
            ValueType::Any,
            vec![ExpressionProblemKind::ContextNotAvailable {
                context: ContextName::Matrix,
                spelling: "matrix".to_owned(),
                available: ExpressionSite::WorkflowRunName.availability().contexts,
            }]
        )
    );
    similar_asserts::assert_eq!(
        actual: analyze_at("matrix.nope", ExpressionSite::JobStepRunScript),
        expected: (
            ValueType::Any,
            vec![ExpressionProblemKind::UnknownProperty {
                property: "nope".to_owned(),
                receiver: context_types().type_of(ContextName::Matrix),
            }]
        )
    );
}

#[test]
fn availability_comes_from_the_site() {
    let (_, problems) = analyze_at(
        "env.X || hashFiles('a') || success()",
        ExpressionSite::JobCondition,
    );
    similar_asserts::assert_eq!(
        actual: problems,
        expected: [
            ExpressionProblemKind::ContextNotAvailable {
                context: ContextName::Env,
                spelling: "env".to_owned(),
                available: ExpressionSite::JobCondition.availability().contexts,
            },
            ExpressionProblemKind::SpecialFunctionNotAvailable {
                function: BuiltinFunction::HashFiles,
                spelling: "hashFiles".to_owned()
            },
        ]
    );
    let (_, problems) = analyze_at("success('build', 'test')", ExpressionSite::JobCondition);
    similar_asserts::assert_eq!(actual: problems, expected: []);
    let (_, problems) = analyze_at("success('build')", ExpressionSite::JobStepCondition);
    similar_asserts::assert_eq!(
        actual: problems,
        expected: [ExpressionProblemKind::WrongArgumentCount {
            function: BuiltinFunction::Success,
            given: 1,
            accepted: ArgumentCountRange::between(0, 0)
        }]
    );
    let (_, problems) = analyze_at("always(1)", ExpressionSite::WorkflowRunName);
    similar_asserts::assert_eq!(
        actual: problems,
        expected: [
            ExpressionProblemKind::SpecialFunctionNotAvailable {
                function: BuiltinFunction::Always,
                spelling: "always".to_owned()
            },
            ExpressionProblemKind::WrongArgumentCount {
                function: BuiltinFunction::Always,
                given: 1,
                accepted: ArgumentCountRange::between(0, 0)
            },
        ]
    );
}

#[test]
fn argument_counts_follow_the_runner_function_table() {
    for (text, function, given, accepted) in [
        (
            "join()",
            BuiltinFunction::Join,
            0,
            ArgumentCountRange::between(1, 2),
        ),
        (
            "format()",
            BuiltinFunction::Format,
            0,
            ArgumentCountRange::between(1, 255),
        ),
        (
            "toJSON(1, 2)",
            BuiltinFunction::ToJson,
            2,
            ArgumentCountRange::between(1, 1),
        ),
        (
            "case(true, 1)",
            BuiltinFunction::Case,
            2,
            ArgumentCountRange::between(3, 255),
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: analyze(text).1,
            expected: [ExpressionProblemKind::WrongArgumentCount {
                function,
                given,
                accepted
            }],
            "{text}"
        );
    }
    similar_asserts::assert_eq!(actual: analyze("format('x')").1, expected: []);
    similar_asserts::assert_eq!(
        actual: analyze("case(true, 1, false, 2)").1,
        expected: [ExpressionProblemKind::EvenArgumentCountForCase { given: 4 }]
    );
    assert!(ArgumentCountRange::at_least(1).accepts(1000));
    assert!(!ArgumentCountRange::at_least(1).accepts(0));
}

#[test]
fn argument_types_reject_values_the_runner_cannot_use() {
    for (text, function, argument_position, expected, found) in [
        (
            "startsWith(github, 'a')",
            BuiltinFunction::StartsWith,
            1,
            ParameterType::PrimitiveValue,
            "{event: object; ref: string}",
        ),
        (
            "contains(github, 'a')",
            BuiltinFunction::Contains,
            1,
            ParameterType::ArrayOrPrimitiveValue,
            "{event: object; ref: string}",
        ),
        (
            "join(matrix.names, matrix.names)",
            BuiltinFunction::Join,
            2,
            ParameterType::PrimitiveValue,
            "array<string>",
        ),
        (
            "case('yes', 1, 2)",
            BuiltinFunction::Case,
            1,
            ParameterType::BooleanValue,
            "string",
        ),
    ] {
        let (_, problems) = analyze(text);
        let [
            ExpressionProblemKind::ArgumentTypeMismatch {
                function: found_function,
                argument_position: found_position,
                expected: found_expected,
                found: found_type,
            },
        ] = problems.as_slice()
        else {
            panic!("{text}: {problems:?}");
        };
        similar_asserts::assert_eq!(
            actual: (
                *found_function,
                *found_position,
                *found_expected,
                found_type.to_string()
            ),
            expected: (function, argument_position, expected, found.to_owned()),
            "{text}"
        );
    }
    for text in [
        "contains(matrix.names, github)",
        "startsWith(null, true)",
        "join('a')",
        "toJSON(github)",
        "case(github.event.x, 1, 2)",
        "hashFiles(github.ref, 1)",
        "fromJSON(1)",
    ] {
        similar_asserts::assert_eq!(actual: analyze(text).1, expected: [], "{text}");
    }
    assert!(ParameterType::AnyValue.accepts(&ValueType::array_of(ValueType::Any)));
}

#[test]
fn format_strings_follow_the_runner_scanner() {
    for (format, count, expected) in [
        (
            "{0}{1}",
            2,
            FormatStringScan::Valid {
                referenced_arguments: vec![0, 1],
            },
        ),
        (
            "{{0}} }}{{",
            0,
            FormatStringScan::Valid {
                referenced_arguments: vec![],
            },
        ),
        (
            "{0:}",
            1,
            FormatStringScan::Valid {
                referenced_arguments: vec![0],
            },
        ),
        (
            "plain",
            0,
            FormatStringScan::Valid {
                referenced_arguments: vec![],
            },
        ),
        (
            "{2}",
            2,
            FormatStringScan::PlaceholderWithoutArgument { placeholder: 2 },
        ),
        ("{", 1, FormatStringScan::InvalidSyntax),
        ("}", 1, FormatStringScan::InvalidSyntax),
        ("{x}", 1, FormatStringScan::InvalidSyntax),
        ("{256}", 1, FormatStringScan::InvalidSyntax),
        ("{0", 1, FormatStringScan::InvalidSyntax),
        ("{0:x", 1, FormatStringScan::InvalidSyntax),
        ("{0 }", 1, FormatStringScan::InvalidSyntax),
        (
            "{0:a}}b}",
            1,
            FormatStringScan::UnsupportedFormatSpecifier {
                specifier: "a}b".to_owned(),
            },
        ),
        (
            "{1} {",
            1,
            FormatStringScan::PlaceholderWithoutArgument { placeholder: 1 },
        ),
        ("{ {1}", 1, FormatStringScan::InvalidSyntax),
    ] {
        similar_asserts::assert_eq!(actual: scan_format_string(format, count), expected: expected, "{format}");
    }
}

#[test]
fn constant_arguments_are_checked() {
    similar_asserts::assert_eq!(
        actual: analyze("format('{0}', 1, 2)").1,
        expected: [ExpressionProblemKind::FormatArgumentNotReferenced {
            format: "{0}".to_owned(),
            argument_index: 1
        }],
    );
    similar_asserts::assert_eq!(
        actual: analyze("format('{1}', 1)").1,
        expected: [ExpressionProblemKind::FormatPlaceholderWithoutArgument {
            format: "{1}".to_owned(),
            placeholder: 1,
            supplied_argument_count: 1
        }],
    );
    similar_asserts::assert_eq!(
        actual: analyze("format('{', 1)").1,
        expected: [ExpressionProblemKind::InvalidFormatString {
            format: "{".to_owned()
        }],
    );
    similar_asserts::assert_eq!(
        actual: analyze("format('{0:D}', 1)").1,
        expected: [ExpressionProblemKind::UnsupportedFormatSpecifier {
            format: "{0:D}".to_owned(),
            specifier: "D".to_owned()
        }],
    );
    similar_asserts::assert_eq!(
        actual: analyze("fromJSON('[1,')").1,
        expected: [ExpressionProblemKind::InvalidJsonArgument {
            defect: syntax_defect_from_the_loose_json_reader("[1,")
        }],
    );
    similar_asserts::assert_eq!(
        actual: analyze("fromJSON('new Date(1)')").1,
        expected: [ExpressionProblemKind::InvalidJsonArgument {
            defect: JsonArgumentDefect::UnsupportedConstructor
        }],
    );
    similar_asserts::assert_eq!(
        actual: analyze("fromJSON('{\"key\": 1, \"KEY\": 2}')").1,
        expected: [ExpressionProblemKind::JsonMemberCollision {
            first_spelling: "key".to_owned(),
            second_spelling: "KEY".to_owned()
        }],
    );
    similar_asserts::assert_eq!(
        actual: analyze("format(github.ref, 1)").1,
        expected: [],
    );
    similar_asserts::assert_eq!(
        actual: analyze("format(github, 1)").1,
        expected: [ExpressionProblemKind::ArgumentTypeMismatch {
            function: BuiltinFunction::Format,
            argument_position: 1,
            expected: ParameterType::PrimitiveValue,
            found: value_type("github"),
        }],
    );
}

#[test]
fn json_arguments_that_only_the_lenient_runner_reader_accepts_are_problems() {
    let go_table = "https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/expression-call-permissive-json_test.go";
    for (json, lenient) in [
        ("{\"value\":[1,true,null]}", false),
        (concat!(" \r\n", "[1]\t",), false),
        (
            "{\"url\":\"https://example.com/*ordinary string*/\"}",
            false,
        ),
        ("{/* comment */ \"value\":1}", true),
        ("{'value':1}", true),
        ("{value:1}", true),
        ("[1,] trailing text", true),
        ("[017,0x10,NaN]", true),
    ] {
        let expression = format!("fromJSON('{}')", json.replace('\'', "''"));
        let expected: &[ExpressionProblemKind] = if lenient {
            &[ExpressionProblemKind::LenientJsonArgument]
        } else {
            &[]
        };
        similar_asserts::assert_eq!(
            actual: analyze(&expression).1,
            expected: expected,
            "{go_table} {expression}"
        );
    }
    for (expression, expected) in [
        ("fromJSON(inputs.value)", Vec::new()),
        (
            "FrOmJsOn(format('[{0},]', 1))",
            vec![ExpressionProblemKind::LenientJsonArgument],
        ),
        (
            "fromJSON(format('[{0},', 1))",
            vec![ExpressionProblemKind::InvalidJsonArgument {
                defect: syntax_defect_from_the_loose_json_reader("[1,"),
            }],
        ),
        (
            "fromJSON(format('{{\"key\": 1, \"KEY\": {0}}}', 2))",
            vec![ExpressionProblemKind::JsonMemberCollision {
                first_spelling: "key".to_owned(),
                second_spelling: "KEY".to_owned(),
            }],
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: analyze(expression).1,
            expected: expected,
            "{go_table} {expression}"
        );
    }
}

#[test]
fn operand_types_that_always_give_null_are_problems() {
    for (text, expected) in [
        (
            "github.ref.length",
            ExpressionProblemKind::PropertyAccessOnNonObject {
                property: "length".to_owned(),
                found: ValueType::String,
            },
        ),
        (
            "matrix.names.length",
            ExpressionProblemKind::PropertyAccessOnNonObject {
                property: "length".to_owned(),
                found: ValueType::array_of(ValueType::String),
            },
        ),
        (
            "matrix.names.*.length",
            ExpressionProblemKind::PropertyFilterOnNonObjectElements {
                property: "length".to_owned(),
                element: ValueType::String,
            },
        ),
        (
            "matrix.shapes.*.depth",
            ExpressionProblemKind::UnknownProperty {
                property: "depth".to_owned(),
                receiver: ObjectType::strict()
                    .with_property("Size", ValueType::Number)
                    .into_value_type(),
            },
        ),
        (
            "github.ref.*",
            ExpressionProblemKind::ObjectFilterOnPrimitive {
                found: ValueType::String,
            },
        ),
        (
            "github['nope']",
            ExpressionProblemKind::UnknownProperty {
                property: "nope".to_owned(),
                receiver: context_types().type_of(ContextName::Github),
            },
        ),
    ] {
        similar_asserts::assert_eq!(actual: analyze(text).1, expected: [expected], "{text}");
    }
    similar_asserts::assert_eq!(actual: analyze("matrix.names['0']").1, expected: []);
}

/// An array or object index selects no element, and an index on a scalar selects nothing. The
/// runner gives null.
///
/// - [`Index.cs`, lines 51 to 213][runner-index]
///
/// [runner-index]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Sdk/DTExpressions2/Expressions2/Sdk/Operators/Index.cs#L51-L213
#[test]
fn an_index_that_selects_nothing_gives_null_without_a_problem() {
    for (text, expected) in [
        ("fromJSON(github.ref)[fromJSON('{}')]", ValueType::Any),
        ("fromJSON('[1]')[fromJSON('[0]')]", ValueType::Null),
        ("env[matrix.names]", ValueType::Null),
        ("github.ref[0]", ValueType::Null),
        ("fromJSON('false')[fromJSON('[]')]", ValueType::Null),
        (
            "matrix.shapes.*[fromJSON('{}')]",
            ValueType::filtered_array_of(
                ObjectType::strict()
                    .with_property("Size", ValueType::Number)
                    .into_value_type(),
            ),
        ),
    ] {
        similar_asserts::assert_eq!(actual: analyze(text), expected: (expected, Vec::new()), "{text}");
    }
}

#[test]
fn configuration_variable_names_follow_the_naming_rules() {
    similar_asserts::assert_eq!(actual: analyze("vars.Release_2").1, expected: []);
    similar_asserts::assert_eq!(
        actual: analyze("vars.github_token").1,
        expected: [ExpressionProblemKind::InvalidConfigurationVariableName {
            name: "github_token".to_owned(),
            defect: ConfigurationVariableNameDefect::ReservedGithubPrefix
        }]
    );
    similar_asserts::assert_eq!(
        actual: analyze("VARS['a-b']").1,
        expected: [ExpressionProblemKind::InvalidConfigurationVariableName {
            name: "a-b".to_owned(),
            defect: ConfigurationVariableNameDefect::CharacterOutsideLettersDigitsAndUnderscore {
                character: '-'
            }
        }]
    );
    similar_asserts::assert_eq!(actual: analyze("env['a-b']").1, expected: []);
}

#[test]
fn types_merge_display_and_derive_from_json() {
    let strict = ObjectType::strict()
        .with_property("a", ValueType::Number)
        .into_value_type();
    let loose = ObjectType::loose()
        .with_property("a", ValueType::String)
        .with_property("b", ValueType::Boolean)
        .into_value_type();
    similar_asserts::assert_eq!(
        actual: strict.merged_with(&loose).to_string(),
        expected: "{a: any; b: bool; string => any}"
    );
    similar_asserts::assert_eq!(
        actual: ValueType::array_of(ValueType::Number)
            .merged_with(&ValueType::filtered_array_of(ValueType::Number))
            .to_string(),
        expected: "array<number>"
    );
    let ValueType::Array(filtered) = ValueType::filtered_array_of(ValueType::Null)
        .merged_with(&ValueType::filtered_array_of(ValueType::Null))
    else {
        panic!("not an array");
    };
    similar_asserts::assert_eq!(actual: filtered.origin(), expected: ArrayOrigin::ObjectFilter);
    similar_asserts::assert_eq!(
        actual: ObjectType::map_of(ValueType::Number)
            .into_value_type()
            .merged_with(&ObjectType::map_of(ValueType::Number).into_value_type())
            .to_string(),
        expected: "{string => number}"
    );
    similar_asserts::assert_eq!(
        actual: ValueType::Null.merged_with(&ValueType::Null),
        expected: ValueType::Null
    );
    similar_asserts::assert_eq!(
        actual: ValueType::Null.merged_with(&ValueType::String),
        expected: ValueType::Any
    );
    similar_asserts::assert_eq!(
        actual: ValueType::of_json_value(&RunnerExpressionValue::Array(vec![
            RunnerExpressionValue::Boolean(true),
            RunnerExpressionValue::Boolean(false)
        ]))
        .to_string(),
        expected: "array<bool>"
    );
}

/// The runner counts 26 bytes for each text of the result and 2 bytes for each UTF-16 code unit,
/// and has 1,048,576 bytes.
#[test]
fn a_format_result_that_the_runner_has_no_memory_for_stays_unknown() {
    let length_of_result = |format: &str, argument: &str| {
        let text = format!("format('{format}', '{argument}')");
        match evaluate_constant(&parse_expression(&text).expression) {
            ConstantValue::Known(RunnerExpressionValue::String(text)) => {
                Some(text.encode_utf16().count())
            }
            ConstantValue::Known(_) | ConstantValue::DependsOnRuntime => None,
        }
    };
    let once = |argument: String| length_of_result("{0}", &argument);
    let repeated =
        |repetitions: usize| length_of_result(&"{0}".repeat(repetitions), &"x".repeat(1_024));
    let between_texts = |length: usize| length_of_result("a{{b{0}c", &"x".repeat(length));
    similar_asserts::assert_eq!(
        actual: [
            once("x".repeat(524_275)),
            once("x".repeat(524_276)),
            once("\u{1f600}".repeat(262_137)),
            once("\u{1f600}".repeat(262_138)),
            repeated(505),
            repeated(506),
            between_texts(524_232),
            between_texts(524_233),
        ],
        expected: [
            Some(524_275),
            None,
            Some(524_274),
            None,
            Some(517_120),
            None,
            Some(524_236),
            None,
        ]
    );
}

#[test]
fn constants_fold_with_runner_coercions() {
    for (text, expected) in [
        ("true", RunnerExpressionValue::Boolean(true)),
        ("!null", RunnerExpressionValue::Boolean(true)),
        ("'0x10' == 16", RunnerExpressionValue::Boolean(true)),
        ("'abc' == 'ABC'", RunnerExpressionValue::Boolean(true)),
        (
            "1 < 2 && 'last'",
            RunnerExpressionValue::String("last".to_owned()),
        ),
        ("0 && 'never'", RunnerExpressionValue::Number(0.0)),
        ("'' || null", RunnerExpressionValue::Null),
        (
            "'' || 'first' || 'second'",
            RunnerExpressionValue::String("first".to_owned()),
        ),
        ("(1.5)", RunnerExpressionValue::Number(1.5)),
        ("Infinity > 1", RunnerExpressionValue::Boolean(true)),
        ("fromJSON('null')", RunnerExpressionValue::Null),
        (
            "FROMjson(('[1]'))",
            RunnerExpressionValue::Array(vec![RunnerExpressionValue::Number(1.0)]),
        ),
        (
            "fromJSON('\"a\"') == 'A'",
            RunnerExpressionValue::Boolean(true),
        ),
        (
            "join('x', ',')",
            RunnerExpressionValue::String("x".to_owned()),
        ),
        (
            "join(fromJSON('[\"a\", true, null]'), '-')",
            RunnerExpressionValue::String("a-true-".to_owned()),
        ),
        (
            "join(fromJSON('[\"a\", \"b\"]'))",
            RunnerExpressionValue::String("a,b".to_owned()),
        ),
        (
            "join(fromJSON('[\"a\", \"b\"]'), fromJSON('[1]'))",
            RunnerExpressionValue::String("a,b".to_owned()),
        ),
        (
            "join(fromJSON('[{}]'), github.ref)",
            RunnerExpressionValue::String("Object".to_owned()),
        ),
        (
            "join(fromJSON('[]'))",
            RunnerExpressionValue::String(String::new()),
        ),
        (
            "join(fromJSON('{}'))",
            RunnerExpressionValue::String(String::new()),
        ),
        ("join(1)", RunnerExpressionValue::String("1".to_owned())),
        (
            "contains('Hello', 'ELL')",
            RunnerExpressionValue::Boolean(true),
        ),
        (
            "contains(fromJSON('[\"a\", 2]'), 2)",
            RunnerExpressionValue::Boolean(true),
        ),
        (
            "contains(fromJSON('[\"a\"]'), 'b')",
            RunnerExpressionValue::Boolean(false),
        ),
        (
            "contains(fromJSON('{}'), 'b')",
            RunnerExpressionValue::Boolean(false),
        ),
        (
            "contains('a', fromJSON('[]'))",
            RunnerExpressionValue::Boolean(false),
        ),
        (
            "startsWith('Hello', 'he')",
            RunnerExpressionValue::Boolean(true),
        ),
        (
            "endsWith('Hello', 'LO')",
            RunnerExpressionValue::Boolean(true),
        ),
        (
            "endsWith('Hello', fromJSON('[]'))",
            RunnerExpressionValue::Boolean(false),
        ),
        (
            "format('{0}-{{x}}-{1}', 'a', true)",
            RunnerExpressionValue::String("a-{x}-true".to_owned()),
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: evaluate_constant(&parse_expression(text).expression),
            expected: ConstantValue::Known(expected),
            "{text}"
        );
    }
    for text in [
        "github.ref == 'x'",
        "success()",
        "!github",
        "1 == github",
        "github[0]",
        "github.*",
        "github.ref",
        "fromJSON('[1')",
        "fromJSON(1)",
        "fromJSON(github.ref)",
        "fromJSON('1', '2')",
        "toJSON('1')",
        "join(github.ref)",
        "join(fromJSON('[1, 2]'))",
        "join(fromJSON('[\"a\", \"b\"]'), github.ref)",
        "join(fromJSON('[\"a\", \"b\"]'), 1.5)",
        "join('a', 'b', 'c')",
        "contains(fromJSON('[{}]'), fromJSON('{}'))",
        "contains(1.5, 'a')",
        "contains('a', 1.5)",
        "contains('a')",
        "startsWith(1.5, 'a')",
        "startsWith('a', 1.5)",
        "startsWith('a')",
        "format('{0:x}', 1)",
        "format('{1}', 1)",
        "format('}', 1)",
        "format('{0}', 1.5)",
        "format(1.5)",
        "format(github.ref)",
        "hashFiles('x')",
        "noSuchFunction('x')",
    ] {
        similar_asserts::assert_eq!(
            actual: evaluate_constant(&parse_expression(text).expression),
            expected: ConstantValue::DependsOnRuntime,
            "{text}"
        );
    }
}

/// An array index converts to a number, rounds down, and selects nothing below 0 or past the end.
/// An object index is a primitive converted to a string, and a key matches without case.
///
/// - [`Index.cs`, lines 148 to 285][runner-index]
///
/// [runner-index]: https://github.com/actions/runner/blob/f9900d85bf95e738c59bb801af4757eac7c1cc26/src/Sdk/DTExpressions2/Expressions2/Sdk/Operators/Index.cs#L148-L285
#[test]
fn an_index_folds_with_the_runner_index_conversion() {
    for (text, expected) in [
        (
            "fromJSON('[false]')[0]",
            RunnerExpressionValue::Boolean(false),
        ),
        (
            "fromJSON('[false]')['0']",
            RunnerExpressionValue::Boolean(false),
        ),
        (
            "fromJSON('[false]')[0.5]",
            RunnerExpressionValue::Boolean(false),
        ),
        (
            "fromJSON('[false, true]')['0x1']",
            RunnerExpressionValue::Boolean(true),
        ),
        (
            "fromJSON('[false, true]')['1']",
            RunnerExpressionValue::Boolean(true),
        ),
        (
            "fromJSON('[false, true]')[1.5]",
            RunnerExpressionValue::Boolean(true),
        ),
        (
            "fromJSON('[false, true]')[' 1 ']",
            RunnerExpressionValue::Boolean(true),
        ),
        (
            "fromJSON('[false, true]')[true]",
            RunnerExpressionValue::Boolean(true),
        ),
        (
            "fromJSON('[false, true]')[null]",
            RunnerExpressionValue::Boolean(false),
        ),
        ("fromJSON('[false]')[1]", RunnerExpressionValue::Null),
        ("fromJSON('[false]')[-1]", RunnerExpressionValue::Null),
        ("fromJSON('[false]')['x']", RunnerExpressionValue::Null),
        (
            "fromJSON('[false]')[fromJSON('{}')]",
            RunnerExpressionValue::Null,
        ),
        (
            "fromJSON('{\"Key\": 1}')['KEY']",
            RunnerExpressionValue::Number(1.0),
        ),
        (
            "fromJSON('{\"1\": 2}')[1]",
            RunnerExpressionValue::Number(2.0),
        ),
        ("fromJSON('{\"a\": 1}')['b']", RunnerExpressionValue::Null),
        (
            "fromJSON('{\"a\": 1}')[fromJSON('[]')]",
            RunnerExpressionValue::Null,
        ),
        ("'text'[0]", RunnerExpressionValue::Null),
    ] {
        similar_asserts::assert_eq!(
            actual: evaluate_constant(&parse_expression(text).expression),
            expected: ConstantValue::Known(expected),
            "{text}"
        );
    }
    for text in [
        "fromJSON('{\"a\": 1, \"A\": 2}')['a']",
        "fromJSON('{\"1.5\": 1}')[1.5]",
        "fromJSON('[false]')[github.ref]",
    ] {
        similar_asserts::assert_eq!(
            actual: evaluate_constant(&parse_expression(text).expression),
            expected: ConstantValue::DependsOnRuntime,
            "{text}"
        );
    }
}

#[test]
fn every_kind_of_expression_has_the_truth_of_its_constant_value_or_one_decided_at_runtime() {
    for (text, expected) in [
        ("null", ConditionTruth::AlwaysFalse),
        ("false", ConditionTruth::AlwaysFalse),
        ("true", ConditionTruth::AlwaysTrue),
        ("0", ConditionTruth::AlwaysFalse),
        ("-1", ConditionTruth::AlwaysTrue),
        ("0.0", ConditionTruth::AlwaysFalse),
        ("0.5", ConditionTruth::AlwaysTrue),
        ("NaN", ConditionTruth::AlwaysFalse),
        ("''", ConditionTruth::AlwaysFalse),
        ("'0'", ConditionTruth::AlwaysTrue),
        ("github", ConditionTruth::DecidedAtRuntime),
        ("github.ref", ConditionTruth::DecidedAtRuntime),
        ("fromJSON('[0]')[0]", ConditionTruth::AlwaysFalse),
        ("github['ref']", ConditionTruth::DecidedAtRuntime),
        ("github.*", ConditionTruth::DecidedAtRuntime),
        ("contains('ab', 'c')", ConditionTruth::AlwaysFalse),
        ("startsWith('ab', 'a')", ConditionTruth::AlwaysTrue),
        ("endsWith('ab', 'a')", ConditionTruth::AlwaysFalse),
        ("format('{0}', '')", ConditionTruth::AlwaysFalse),
        ("join(fromJSON('[]'))", ConditionTruth::AlwaysFalse),
        ("fromJSON('{}')", ConditionTruth::AlwaysTrue),
        ("fromJSON('false')", ConditionTruth::AlwaysFalse),
        (
            "contains(github.ref, 'a')",
            ConditionTruth::DecidedAtRuntime,
        ),
        ("always()", ConditionTruth::DecidedAtRuntime),
        ("!''", ConditionTruth::AlwaysTrue),
        ("!github.ref", ConditionTruth::DecidedAtRuntime),
        ("1 == 2", ConditionTruth::AlwaysFalse),
        ("'A' == 'a'", ConditionTruth::AlwaysTrue),
        ("github.ref == 'a'", ConditionTruth::DecidedAtRuntime),
        ("false && github.ref", ConditionTruth::AlwaysFalse),
        ("1 == 1 && 'a'", ConditionTruth::AlwaysTrue),
        ("github.ref && false", ConditionTruth::DecidedAtRuntime),
        ("(1 == 2)", ConditionTruth::AlwaysFalse),
        ("(", ConditionTruth::DecidedAtRuntime),
    ] {
        similar_asserts::assert_eq!(
            actual: constant_condition_truth(&parse_expression(text).expression),
            expected: expected,
            "{text}"
        );
    }
}

#[test]
fn a_status_call_has_a_constant_truth_as_the_whole_condition_and_a_constant_has_one_everywhere() {
    for (text, truth, truth_of_the_whole_condition) in [
        (
            "true",
            ConditionTruth::AlwaysTrue,
            ConditionTruth::AlwaysTrue,
        ),
        (
            "(1)",
            ConditionTruth::AlwaysTrue,
            ConditionTruth::AlwaysTrue,
        ),
        (
            "'false'",
            ConditionTruth::AlwaysTrue,
            ConditionTruth::AlwaysTrue,
        ),
        (
            "''",
            ConditionTruth::AlwaysFalse,
            ConditionTruth::AlwaysFalse,
        ),
        (
            "null",
            ConditionTruth::AlwaysFalse,
            ConditionTruth::AlwaysFalse,
        ),
        (
            "!true",
            ConditionTruth::AlwaysFalse,
            ConditionTruth::AlwaysFalse,
        ),
        (
            "success()",
            ConditionTruth::DecidedAtRuntime,
            ConditionTruth::AlwaysTrue,
        ),
        (
            "((SUCCESS()))",
            ConditionTruth::DecidedAtRuntime,
            ConditionTruth::AlwaysTrue,
        ),
        (
            "success('build')",
            ConditionTruth::DecidedAtRuntime,
            ConditionTruth::DecidedAtRuntime,
        ),
        (
            "!success()",
            ConditionTruth::DecidedAtRuntime,
            ConditionTruth::DecidedAtRuntime,
        ),
        (
            "success() && true",
            ConditionTruth::DecidedAtRuntime,
            ConditionTruth::DecidedAtRuntime,
        ),
        (
            "always()",
            ConditionTruth::DecidedAtRuntime,
            ConditionTruth::AlwaysTrue,
        ),
        (
            "(Always())",
            ConditionTruth::DecidedAtRuntime,
            ConditionTruth::AlwaysTrue,
        ),
        (
            "always() && github.ref",
            ConditionTruth::DecidedAtRuntime,
            ConditionTruth::DecidedAtRuntime,
        ),
        (
            "failure()",
            ConditionTruth::DecidedAtRuntime,
            ConditionTruth::DecidedAtRuntime,
        ),
        (
            "cancelled()",
            ConditionTruth::DecidedAtRuntime,
            ConditionTruth::DecidedAtRuntime,
        ),
        (
            "(github.ref)",
            ConditionTruth::DecidedAtRuntime,
            ConditionTruth::DecidedAtRuntime,
        ),
    ] {
        let expression = parse_expression(text).expression;
        similar_asserts::assert_eq!(
            actual: (
                constant_condition_truth(&expression),
                constant_truth_of_a_whole_condition(&expression),
            ),
            expected: (truth, truth_of_the_whole_condition),
            "{text}"
        );
    }
}

#[test]
fn analyses_keep_the_type_of_every_subexpression() {
    let parsed = parse_expression("toJSON(github.ref == 'x') && (matrix.names)");
    let types = context_types();
    let analysis = analyze_expression(
        &parsed.expression,
        &ExpressionEnvironment {
            availability: ExpressionSite::JobStepRunScript.availability(),
            context_types: &types,
        },
    );
    let types_in_preorder: Vec<Option<String>> = parsed
        .expression
        .self_and_descendants_in_preorder()
        .map(|subexpression| {
            analysis
                .type_of_subexpression(subexpression)
                .map(ToString::to_string)
        })
        .collect();
    let github = "{event: object; ref: string}";
    let matrix = "{names: array<string>; shapes: array<{Size: number}>}";
    similar_asserts::assert_eq!(
        actual: types_in_preorder,
        expected: [
            "any",
            "string",
            "bool",
            "string",
            github,
            "string",
            "array<string>",
            "array<string>",
            matrix,
        ]
        .map(|value_type| Some(value_type.to_owned()))
    );
    let unrelated = parse_expression("github.event.anything.else");
    similar_asserts::assert_eq!(actual: analysis.type_of_subexpression(&unrelated.expression), expected: None);
}

#[test]
fn every_site_has_an_availability_and_every_function_a_name() {
    for site in ExpressionSite::ALL {
        assert!(!site.availability().contexts.is_empty(), "{site:?}");
    }
    for function in BuiltinFunction::ALL {
        similar_asserts::assert_eq!(
            actual: BuiltinFunction::from_spelling(function.canonical_name()),
            expected: Some(function)
        );
    }
    for context in ContextName::ALL {
        similar_asserts::assert_eq!(actual: ContextName::from_spelling(context.name()), expected: Some(context));
    }
}

#[test]
fn documented_objects_report_absent_properties_as_undocumented() {
    let payload = ObjectType::documented_properties_only()
        .with_property("action", ValueType::String)
        .with_property("number", ValueType::Number);
    let types = ContextTypes::new()
        .with_context(ContextName::Github, payload.clone().into_value_type())
        .with_context(
            ContextName::Env,
            ObjectType::map_of(ValueType::String).into_value_type(),
        );
    let analyzed = |text: &str| {
        let parsed = parse_expression(text);
        similar_asserts::assert_eq!(actual: parsed.errors, expected: [], "{text}");
        let analysis = analyze_expression(
            &parsed.expression,
            &ExpressionEnvironment {
                availability: ExpressionSite::JobStepRunScript.availability(),
                context_types: &types,
            },
        );
        let problems: Vec<ExpressionProblemKind> = analysis
            .problems
            .into_iter()
            .map(|problem| problem.kind)
            .collect();
        (analysis.value_type, problems)
    };
    similar_asserts::assert_eq!(actual: analyzed("github.number"), expected: (ValueType::Number, vec![]));
    similar_asserts::assert_eq!(
        actual: analyzed("github.missing"),
        expected: (
            ValueType::Any,
            vec![ExpressionProblemKind::UndocumentedProperty {
                property: "missing".to_owned(),
                receiver: payload.clone().into_value_type(),
            }]
        )
    );
    similar_asserts::assert_eq!(actual: analyzed("github[env.KEY]"), expected: (ValueType::Any, vec![]));
    similar_asserts::assert_eq!(
        actual: analyzed("github.*"),
        expected: (ValueType::filtered_array_of(ValueType::Any), vec![])
    );
    similar_asserts::assert_eq!(actual: payload.to_string(), expected: "object");
}

#[test]
fn merging_documented_objects_keeps_the_more_permissive_other_properties() {
    let documented = ObjectType::documented_properties_only().with_property("a", ValueType::String);
    let strict = ObjectType::strict().with_property("b", ValueType::Number);
    let typed = ObjectType::map_of(ValueType::Boolean);
    let merged_with_strict = documented.merged_with(&strict);
    similar_asserts::assert_eq!(
        actual: merged_with_strict.other_properties(),
        expected: &OtherProperties::Undocumented
    );
    similar_asserts::assert_eq!(
        actual: merged_with_strict
            .properties()
            .map(|property| property.spelling.as_str())
            .collect::<Vec<_>>(),
        expected: ["a", "b"]
    );
    similar_asserts::assert_eq!(
        actual: strict.merged_with(&documented).other_properties(),
        expected: &OtherProperties::Undocumented
    );
    similar_asserts::assert_eq!(
        actual: documented.merged_with(&documented).other_properties(),
        expected: &OtherProperties::Undocumented
    );
    for merged in [
        documented.merged_with(&typed),
        typed.merged_with(&documented),
    ] {
        similar_asserts::assert_eq!(
            actual: merged.other_properties(),
            expected: &OtherProperties::Typed(Box::new(ValueType::Boolean))
        );
    }
}

#[test]
fn an_index_after_an_object_filter_applies_to_each_element_like_the_runner_index_operator() {
    let job = ObjectType::strict()
        .with_property("result", ValueType::String)
        .with_property(
            "outputs",
            ObjectType::map_of(ValueType::String).into_value_type(),
        );
    let types = ContextTypes::new()
        .with_context(
            ContextName::Needs,
            ObjectType::map_of(job.clone().into_value_type()).into_value_type(),
        )
        .with_context(
            ContextName::Matrix,
            ObjectType::strict()
                .with_property(
                    "rows",
                    ValueType::array_of(ValueType::array_of(ValueType::Number)),
                )
                .with_property("texts", ValueType::array_of(ValueType::String))
                .into_value_type(),
        );
    let analyzed = |text: &str| {
        let parsed = parse_expression(text);
        similar_asserts::assert_eq!(
            actual: parsed.errors,
            expected: [],
            "{text}"
        );
        let analysis = analyze_expression(
            &parsed.expression,
            &ExpressionEnvironment {
                availability: ExpressionSite::JobStepRunScript.availability(),
                context_types: &types,
            },
        );
        let problems: Vec<ExpressionProblemKind> = analysis
            .problems
            .into_iter()
            .map(|problem| problem.kind)
            .collect();
        (analysis.value_type, problems)
    };
    let filtered_strings = (ValueType::filtered_array_of(ValueType::String), vec![]);
    similar_asserts::assert_eq!(
        actual: analyzed("needs.*.result"),
        expected: filtered_strings,
    );
    similar_asserts::assert_eq!(
        actual: analyzed("needs.*['result']"),
        expected: filtered_strings,
    );
    similar_asserts::assert_eq!(
        actual: analyzed("needs.*['RESULT']"),
        expected: filtered_strings,
    );
    similar_asserts::assert_eq!(
        actual: analyzed("needs.*.outputs['name']"),
        expected: filtered_strings,
    );
    similar_asserts::assert_eq!(
        actual: analyzed("join(needs.*['result'], ',')"),
        expected: analyzed("join(needs.*.result, ',')"),
    );
    similar_asserts::assert_eq!(
        actual: analyzed("join(needs.*['result'], ',')").1,
        expected: [],
    );
    similar_asserts::assert_eq!(
        actual: analyzed("needs.*['missing']"),
        expected: analyzed("needs.*.missing"),
    );
    similar_asserts::assert_eq!(
        actual: analyzed("needs.*['missing']").1,
        expected: [ExpressionProblemKind::UnknownProperty {
            property: "missing".to_owned(),
            receiver: job.into_value_type(),
        }],
    );
    similar_asserts::assert_eq!(
        actual: analyzed("needs.*[matrix.texts[0]]"),
        expected: (ValueType::filtered_array_of(ValueType::Any), vec![]),
    );
    similar_asserts::assert_eq!(
        actual: analyzed("matrix.rows.*[0]"),
        expected: (ValueType::filtered_array_of(ValueType::Number), vec![]),
    );
    similar_asserts::assert_eq!(
        actual: analyzed("matrix.texts.*['length']"),
        expected: analyzed("matrix.texts.*.length"),
    );
    similar_asserts::assert_eq!(
        actual: analyzed("matrix.texts.*['length']").1,
        expected: [ExpressionProblemKind::PropertyFilterOnNonObjectElements {
            property: "length".to_owned(),
            element: ValueType::String,
        }],
    );
    similar_asserts::assert_eq!(
        actual: analyzed("matrix.texts.*[0]"),
        expected: (ValueType::filtered_array_of(ValueType::Any), vec![]),
    );
}

#[test]
fn every_site_is_listed_once() {
    let mut listed = std::collections::BTreeSet::new();
    let repeated: Vec<ExpressionSite> = ExpressionSite::ALL
        .into_iter()
        .filter(|site| !listed.insert(*site))
        .collect();
    similar_asserts::assert_eq!(actual: repeated, expected: Vec::<ExpressionSite>::new());
}
