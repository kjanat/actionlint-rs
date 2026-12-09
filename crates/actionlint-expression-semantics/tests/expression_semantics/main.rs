use actionlint_expression_semantics::{
    ArgumentCountRange, ArrayOrigin, BuiltinFunction, ConfigurationVariableNameDefect,
    ConstantValue, ContextName, ContextTypes, ExpressionEnvironment, ExpressionProblemKind,
    ExpressionSite, FormatStringScan, JsonArgumentDefect, ObjectType, OtherProperties,
    ParameterType, ValueType, analyze_expression, evaluate_constant, scan_format_string,
};
use actionlint_expression_syntax::parse_expression;
use actionlint_github_runner_compatibility::{LooseJsonSyntaxErrorReason, LooseJsonValue};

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
    assert_eq!(parsed.errors, [], "{text}");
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

fn analyze(text: &str) -> (ValueType, Vec<ExpressionProblemKind>) {
    analyze_at(text, ExpressionSite::JobStepRunScript)
}

fn value_type(text: &str) -> ValueType {
    let (value_type, problems) = analyze(text);
    assert_eq!(problems, [], "{text}");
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
        assert_eq!(value_type(text).to_string(), expected, "{text}");
    }
    assert_eq!(
        analyze_at("success() && always()", ExpressionSite::JobStepCondition).0,
        ValueType::Boolean
    );
}

#[test]
fn contexts_and_functions_resolve_without_case() {
    assert_eq!(value_type("GITHUB.Ref"), ValueType::String);
    assert_eq!(value_type("Contains('a', 'b')"), ValueType::Boolean);
    assert_eq!(
        ContextName::from_spelling("STEPS"),
        Some(ContextName::Steps)
    );
    assert_eq!(
        BuiltinFunction::from_spelling("TOjson"),
        Some(BuiltinFunction::ToJson)
    );
    assert_eq!(BuiltinFunction::from_spelling("nope"), None);
}

#[test]
fn names_that_do_not_resolve_are_problems() {
    let (_, problems) = analyze("unknown.x || success || nope(1) || github.nope");
    assert_eq!(
        problems,
        [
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

#[test]
fn availability_comes_from_the_site() {
    let (_, problems) = analyze_at(
        "env.X || hashFiles('a') || success()",
        ExpressionSite::JobCondition,
    );
    assert_eq!(
        problems,
        [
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
    assert_eq!(problems, []);
    let (_, problems) = analyze_at("success('build')", ExpressionSite::JobStepCondition);
    assert_eq!(
        problems,
        [ExpressionProblemKind::WrongArgumentCount {
            function: BuiltinFunction::Success,
            given: 1,
            accepted: ArgumentCountRange::between(0, 0)
        }]
    );
    let (_, problems) = analyze_at("always(1)", ExpressionSite::WorkflowRunName);
    assert_eq!(
        problems,
        [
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
        assert_eq!(
            analyze(text).1,
            [ExpressionProblemKind::WrongArgumentCount {
                function,
                given,
                accepted
            }],
            "{text}"
        );
    }
    assert_eq!(analyze("format('x')").1, []);
    assert_eq!(
        analyze("case(true, 1, false, 2)").1,
        [ExpressionProblemKind::EvenArgumentCountForCase { given: 4 }]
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
        assert_eq!(
            (
                *found_function,
                *found_position,
                *found_expected,
                found_type.to_string()
            ),
            (function, argument_position, expected, found.to_owned()),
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
        assert_eq!(analyze(text).1, [], "{text}");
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
        assert_eq!(scan_format_string(format, count), expected, "{format}");
    }
}

#[test]
fn constant_arguments_are_checked() {
    assert_eq!(
        analyze("format('{0}', 1, 2)").1,
        [ExpressionProblemKind::FormatArgumentNotReferenced {
            format: "{0}".to_owned(),
            argument_index: 1
        }]
    );
    assert_eq!(
        analyze("format('{1}', 1)").1,
        [ExpressionProblemKind::FormatPlaceholderWithoutArgument {
            format: "{1}".to_owned(),
            placeholder: 1,
            supplied_argument_count: 1
        }]
    );
    assert_eq!(
        analyze("format('{', 1)").1,
        [ExpressionProblemKind::InvalidFormatString {
            format: "{".to_owned()
        }]
    );
    assert_eq!(
        analyze("format('{0:D}', 1)").1,
        [ExpressionProblemKind::UnsupportedFormatSpecifier {
            format: "{0:D}".to_owned(),
            specifier: "D".to_owned()
        }]
    );
    assert_eq!(
        analyze("fromJSON('[1,')").1,
        [ExpressionProblemKind::InvalidJsonArgument {
            defect: JsonArgumentDefect::Syntax {
                reason: LooseJsonSyntaxErrorReason::ExpectedValue,
                byte_offset: 3
            }
        }]
    );
    assert_eq!(
        analyze("fromJSON('new Date(1)')").1,
        [ExpressionProblemKind::InvalidJsonArgument {
            defect: JsonArgumentDefect::UnsupportedConstructor
        }]
    );
    assert_eq!(
        analyze("fromJSON('{\"key\": 1, \"KEY\": 2}')").1,
        [ExpressionProblemKind::JsonMemberCollision {
            first_spelling: "key".to_owned(),
            second_spelling: "KEY".to_owned()
        }]
    );
    assert_eq!(analyze("format(github.ref, 1)").1, []);
    assert_eq!(analyze("format(github, 1)").1.len(), 1);
}

#[test]
fn json_arguments_that_only_the_lenient_runner_reader_accepts_are_problems() {
    let go_table = "upstream/actionlint/internal/checking/rules/correctness/expression-call-permissive-json_test.go";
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
        assert_eq!(analyze(&expression).1, expected, "{go_table} {expression}");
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
                defect: JsonArgumentDefect::Syntax {
                    reason: LooseJsonSyntaxErrorReason::ExpectedValue,
                    byte_offset: 3,
                },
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
        assert_eq!(analyze(expression).1, expected, "{go_table} {expression}");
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
            "github.ref[0]",
            ExpressionProblemKind::IndexAccessOnNonCollection {
                found: ValueType::String,
            },
        ),
        (
            "env[matrix.names]",
            ExpressionProblemKind::CompositeIndex {
                found: ValueType::array_of(ValueType::String),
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
        assert_eq!(analyze(text).1, [expected], "{text}");
    }
    assert_eq!(analyze("matrix.names['0']").1, []);
}

#[test]
fn configuration_variable_names_follow_the_naming_rules() {
    assert_eq!(analyze("vars.Release_2").1, []);
    assert_eq!(
        analyze("vars.github_token").1,
        [ExpressionProblemKind::InvalidConfigurationVariableName {
            name: "github_token".to_owned(),
            defect: ConfigurationVariableNameDefect::ReservedGithubPrefix
        }]
    );
    assert_eq!(
        analyze("VARS['a-b']").1,
        [ExpressionProblemKind::InvalidConfigurationVariableName {
            name: "a-b".to_owned(),
            defect: ConfigurationVariableNameDefect::CharacterOutsideLettersDigitsAndUnderscore {
                character: '-'
            }
        }]
    );
    assert_eq!(analyze("env['a-b']").1, []);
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
    assert_eq!(
        strict.merged_with(&loose).to_string(),
        "{a: any; b: bool; string => any}"
    );
    assert_eq!(
        ValueType::array_of(ValueType::Number)
            .merged_with(&ValueType::filtered_array_of(ValueType::Number))
            .to_string(),
        "array<number>"
    );
    let ValueType::Array(filtered) = ValueType::filtered_array_of(ValueType::Null)
        .merged_with(&ValueType::filtered_array_of(ValueType::Null))
    else {
        panic!("not an array");
    };
    assert_eq!(filtered.origin(), ArrayOrigin::ObjectFilter);
    assert_eq!(
        ObjectType::map_of(ValueType::Number)
            .into_value_type()
            .merged_with(&ObjectType::map_of(ValueType::Number).into_value_type())
            .to_string(),
        "{string => number}"
    );
    assert_eq!(
        ValueType::Null.merged_with(&ValueType::Null),
        ValueType::Null
    );
    assert_eq!(
        ValueType::Null.merged_with(&ValueType::String),
        ValueType::Any
    );
    assert_eq!(
        ValueType::of_json_value(&LooseJsonValue::Array(vec![
            LooseJsonValue::Boolean(true),
            LooseJsonValue::Boolean(false)
        ]))
        .to_string(),
        "array<bool>"
    );
}

#[test]
fn constants_fold_with_runner_coercions() {
    for (text, expected) in [
        ("true", LooseJsonValue::Boolean(true)),
        ("!null", LooseJsonValue::Boolean(true)),
        ("'0x10' == 16", LooseJsonValue::Boolean(true)),
        ("'abc' == 'ABC'", LooseJsonValue::Boolean(true)),
        ("1 < 2 && 'last'", LooseJsonValue::String("last".to_owned())),
        ("0 && 'never'", LooseJsonValue::Number(0.0)),
        ("'' || null", LooseJsonValue::Null),
        (
            "'' || 'first' || 'second'",
            LooseJsonValue::String("first".to_owned()),
        ),
        ("(1.5)", LooseJsonValue::Number(1.5)),
        ("Infinity > 1", LooseJsonValue::Boolean(true)),
        ("fromJSON('null')", LooseJsonValue::Null),
        (
            "FROMjson(('[1]'))",
            LooseJsonValue::Array(vec![LooseJsonValue::Number(1.0)]),
        ),
        ("fromJSON('\"a\"') == 'A'", LooseJsonValue::Boolean(true)),
        ("join('x', ',')", LooseJsonValue::String("x".to_owned())),
        (
            "join(fromJSON('[\"a\", true, null]'), '-')",
            LooseJsonValue::String("a-true-".to_owned()),
        ),
        (
            "join(fromJSON('[\"a\", \"b\"]'))",
            LooseJsonValue::String("a,b".to_owned()),
        ),
        (
            "join(fromJSON('[\"a\", \"b\"]'), fromJSON('[1]'))",
            LooseJsonValue::String("a,b".to_owned()),
        ),
        (
            "join(fromJSON('[{}]'), github.ref)",
            LooseJsonValue::String("Object".to_owned()),
        ),
        (
            "join(fromJSON('[]'))",
            LooseJsonValue::String(String::new()),
        ),
        (
            "join(fromJSON('{}'))",
            LooseJsonValue::String(String::new()),
        ),
        ("join(1)", LooseJsonValue::String("1".to_owned())),
        ("contains('Hello', 'ELL')", LooseJsonValue::Boolean(true)),
        (
            "contains(fromJSON('[\"a\", 2]'), 2)",
            LooseJsonValue::Boolean(true),
        ),
        (
            "contains(fromJSON('[\"a\"]'), 'b')",
            LooseJsonValue::Boolean(false),
        ),
        (
            "contains(fromJSON('{}'), 'b')",
            LooseJsonValue::Boolean(false),
        ),
        (
            "contains('a', fromJSON('[]'))",
            LooseJsonValue::Boolean(false),
        ),
        ("startsWith('Hello', 'he')", LooseJsonValue::Boolean(true)),
        ("endsWith('Hello', 'LO')", LooseJsonValue::Boolean(true)),
        (
            "endsWith('Hello', fromJSON('[]'))",
            LooseJsonValue::Boolean(false),
        ),
        (
            "format('{0}-{{x}}-{1}', 'a', true)",
            LooseJsonValue::String("a-{x}-true".to_owned()),
        ),
    ] {
        assert_eq!(
            evaluate_constant(&parse_expression(text).expression),
            ConstantValue::Known(expected),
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
        assert_eq!(
            evaluate_constant(&parse_expression(text).expression),
            ConstantValue::DependsOnRuntime,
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
    assert_eq!(
        types_in_preorder,
        [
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
    assert_eq!(analysis.type_of_subexpression(&unrelated.expression), None);
}

#[test]
fn every_site_has_an_availability_and_every_function_a_name() {
    for site in ExpressionSite::ALL {
        assert!(!site.availability().contexts.is_empty(), "{site:?}");
    }
    for function in BuiltinFunction::ALL {
        assert_eq!(
            BuiltinFunction::from_spelling(function.canonical_name()),
            Some(function)
        );
    }
    for context in ContextName::ALL {
        assert_eq!(ContextName::from_spelling(context.name()), Some(context));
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
        assert_eq!(parsed.errors, [], "{text}");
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
    assert_eq!(analyzed("github.number"), (ValueType::Number, vec![]));
    assert_eq!(
        analyzed("github.missing"),
        (
            ValueType::Any,
            vec![ExpressionProblemKind::UndocumentedProperty {
                property: "missing".to_owned(),
                receiver: payload.clone().into_value_type(),
            }]
        )
    );
    assert_eq!(analyzed("github[env.KEY]"), (ValueType::Any, vec![]));
    assert_eq!(
        analyzed("github.*"),
        (ValueType::filtered_array_of(ValueType::Any), vec![])
    );
    assert_eq!(payload.to_string(), "object");
}

#[test]
fn merging_documented_objects_keeps_the_more_permissive_other_properties() {
    let documented = ObjectType::documented_properties_only().with_property("a", ValueType::String);
    let strict = ObjectType::strict().with_property("b", ValueType::Number);
    let typed = ObjectType::map_of(ValueType::Boolean);
    let merged_with_strict = documented.merged_with(&strict);
    assert_eq!(
        merged_with_strict.other_properties(),
        &OtherProperties::Undocumented
    );
    assert_eq!(
        merged_with_strict
            .properties()
            .map(|property| property.spelling.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert_eq!(
        strict.merged_with(&documented).other_properties(),
        &OtherProperties::Undocumented
    );
    assert_eq!(
        documented.merged_with(&documented).other_properties(),
        &OtherProperties::Undocumented
    );
    for merged in [
        documented.merged_with(&typed),
        typed.merged_with(&documented),
    ] {
        assert_eq!(
            merged.other_properties(),
            &OtherProperties::Typed(Box::new(ValueType::Boolean))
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
            ObjectType::map_of(job.into_value_type()).into_value_type(),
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
        assert_eq!(parsed.errors, [], "{text}");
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
    assert_eq!(analyzed("needs.*.result"), filtered_strings);
    assert_eq!(analyzed("needs.*['result']"), filtered_strings);
    assert_eq!(analyzed("needs.*['RESULT']"), filtered_strings);
    assert_eq!(analyzed("needs.*.outputs['name']"), filtered_strings);
    assert_eq!(
        analyzed("join(needs.*['result'], ',')"),
        analyzed("join(needs.*.result, ',')")
    );
    assert_eq!(analyzed("join(needs.*['result'], ',')").1, []);
    assert_eq!(analyzed("needs.*['missing']"), analyzed("needs.*.missing"));
    assert_ne!(analyzed("needs.*['missing']").1, []);
    assert_eq!(
        analyzed("needs.*[matrix.texts[0]]"),
        (ValueType::filtered_array_of(ValueType::Any), vec![])
    );
    assert_eq!(
        analyzed("matrix.rows.*[0]"),
        (ValueType::filtered_array_of(ValueType::Number), vec![])
    );
    assert_eq!(
        analyzed("matrix.texts.*['length']"),
        analyzed("matrix.texts.*.length")
    );
    assert_ne!(analyzed("matrix.texts.*['length']").1, []);
    assert_eq!(
        analyzed("matrix.texts.*[0]"),
        (ValueType::filtered_array_of(ValueType::Any), vec![])
    );
}
