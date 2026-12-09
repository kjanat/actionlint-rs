use actionlint_yaml_syntax::{GithubYamlVerdict, YamlSyntaxProblemKind, parse_yaml};
use indoc::indoc;

use crate::common::{codes, events_with_diagnostics, reported_problems, slice, source};

fn problems(input: &str) -> Vec<(YamlSyntaxProblemKind, String)> {
    let source = source(input);
    parse_yaml(&source)
        .syntax_problems
        .iter()
        .map(|problem| {
            (
                problem.kind.clone(),
                slice(&source, problem.span).to_owned(),
            )
        })
        .collect()
}

fn problem(kind: YamlSyntaxProblemKind, text: &str) -> (YamlSyntaxProblemKind, String) {
    (kind, text.to_owned())
}

fn reported_codes(input: &str) -> Vec<String> {
    events_with_diagnostics(input).1
}

#[test]
fn problems_that_github_accepts_against_the_yaml_specification_are_not_reported_problems() {
    let accepted = [
        YamlSyntaxProblemKind::CommentWithoutPrecedingWhitespace,
        YamlSyntaxProblemKind::EscapedSingleQuoteInDoubleQuotedScalar,
        YamlSyntaxProblemKind::FlowContentLineNotIndented,
        YamlSyntaxProblemKind::PlainScalarDashBeforeFlowIndicator,
        YamlSyntaxProblemKind::TagSuffixCharacterOutsideTheYamlSpecification { character: ',' },
        YamlSyntaxProblemKind::TagHandleDeclaredInAnEarlierDocument {
            handle: "!e!".to_owned(),
        },
    ];
    for kind in accepted {
        assert_eq!(
            kind.github_verdict(),
            GithubYamlVerdict::AcceptsAgainstTheYamlSpecification
        );
    }
    let rejected = [
        YamlSyntaxProblemKind::UnknownDirective {
            name: "FOO".to_owned(),
        },
        YamlSyntaxProblemKind::UnsupportedAnchorNameCharacter { character: '.' },
        YamlSyntaxProblemKind::ValueIndicatorWithoutKey,
        YamlSyntaxProblemKind::DocumentEndMarkerBeforeAnyDocument,
        YamlSyntaxProblemKind::MissingDocumentStartMarker,
        YamlSyntaxProblemKind::TabInIndentation,
    ];
    for kind in rejected {
        assert_eq!(kind.github_verdict(), GithubYamlVerdict::RejectsTheFile);
    }
    for kind in [
        YamlSyntaxProblemKind::ColonInsideFlowPlainScalar,
        YamlSyntaxProblemKind::NonSpecificTag,
    ] {
        assert_eq!(
            kind.github_verdict(),
            GithubYamlVerdict::RunnerRejectsAndWorkflowServiceAccepts
        );
    }
    assert_eq!(reported_codes("run: ! echo ran"), Vec::<String>::new());
    assert_eq!(
        reported_codes("with: { tags: actionlint:test }"),
        Vec::<String>::new()
    );
    assert_eq!(
        YamlSyntaxProblemKind::DuplicateAnchor {
            name: "a".to_owned()
        }
        .github_verdict(),
        GithubYamlVerdict::AcceptsLikeTheYamlSpecification
    );
    for input in [
        indoc! {r#"
            key: [
              a
            ]"#},
        "- [-]",
        "- !a,b x",
        indoc! {r#"
            %TAG !e! tag:e.com,2000:
            --- !e!a x
            --- !e!b y"#},
        "a: 'b'#c",
    ] {
        assert_eq!(reported_codes(input), Vec::<String>::new(), "{input:?}");
    }
}

#[test]
fn a_tab_is_whitespace_only_where_no_simple_key_may_start() {
    assert_eq!(
        problems("-\ta"),
        [problem(YamlSyntaxProblemKind::TabInIndentation, "\t")]
    );
    assert_eq!(problems("a:\t b"), []);
    assert_eq!(problems(concat!("- a\t\n", "- b",)), []);
    assert_eq!(
        problems(concat!("a: 1\n", "\t\n", "b: 2",)),
        [problem(YamlSyntaxProblemKind::TabInIndentation, "\t")]
    );
    assert_eq!(
        problems(concat!("a: >\n", "\t\n", "  x\n",)),
        [problem(YamlSyntaxProblemKind::TabInIndentation, "\t")]
    );
}

#[test]
fn a_required_implicit_key_needs_a_value_indicator_on_its_line() {
    assert_eq!(
        problems(indoc! {r#"
            seq:
            &anchor
            - a
            - b"#}),
        [
            problem(
                YamlSyntaxProblemKind::UnusedAnchor {
                    name: "anchor".to_owned()
                },
                "&anchor"
            ),
            problem(
                YamlSyntaxProblemKind::MissingMappingValueIndicator,
                "&anchor"
            ),
        ]
    );
    assert_eq!(
        problems(indoc! {r#"
            - a
            - b: c
              d
        "#}),
        [problem(
            YamlSyntaxProblemKind::MissingMappingValueIndicator,
            "d"
        )]
    );
}

#[test]
fn implicit_keys_end_after_1024_utf_16_code_units() {
    let key_of = |text: String| format!("{text}: v");
    assert_eq!(problems(&key_of("x".repeat(1024))), []);
    assert_eq!(
        problems(&key_of("x".repeat(1025))),
        [problem(YamlSyntaxProblemKind::MappingValueNotAllowed, ":")]
    );
    assert_eq!(
        problems(&key_of(format!("\u{1F600}{}", "x".repeat(1022)))),
        []
    );
    assert_eq!(problems(&key_of("\u{E9}".repeat(1024))), []);
}

#[test]
fn flow_lines_and_plain_continuations_at_the_parent_indentation_are_read_on() {
    assert_eq!(
        problems(indoc! {r#"
            a: [b
            c]"#}),
        [problem(
            YamlSyntaxProblemKind::FlowContentLineNotIndented,
            "c"
        )]
    );
    assert_eq!(
        problems(indoc! {r#"
            key: [
              a
            ]"#}),
        [problem(
            YamlSyntaxProblemKind::FlowContentLineNotIndented,
            "]"
        )]
    );
    assert_eq!(
        problems(concat!("a: [b,\n", "\tc]",)),
        [problem(
            YamlSyntaxProblemKind::FlowContentLineNotIndented,
            "c"
        )]
    );
}

#[test]
fn flow_plain_scalars_end_at_question_marks_and_reject_inner_colons() {
    assert_eq!(
        problems("[a?b]"),
        [problem(
            YamlSyntaxProblemKind::MissingFlowEntrySeparator,
            "?"
        )]
    );
    assert_eq!(
        problems("[a:b]"),
        [problem(
            YamlSyntaxProblemKind::ColonInsideFlowPlainScalar,
            ":"
        )]
    );
    assert_eq!(
        problems("[:x]"),
        [problem(
            YamlSyntaxProblemKind::ValueIndicatorWithoutKey,
            ":"
        )]
    );
    assert_eq!(
        problems("- [-]"),
        [problem(
            YamlSyntaxProblemKind::PlainScalarDashBeforeFlowIndicator,
            "-"
        )]
    );
    assert_eq!(problems("[?a]"), []);
}

#[test]
fn a_value_indicator_after_a_flow_entry_without_key_token_is_rejected() {
    assert_eq!(
        problems(indoc! {r#"
            {a
            : b}"#}),
        [problem(
            YamlSyntaxProblemKind::MissingFlowEntrySeparator,
            ":"
        )]
    );
    assert_eq!(
        problems(indoc! {r#"
            {"a"
            : b}"#}),
        [problem(
            YamlSyntaxProblemKind::MissingFlowEntrySeparator,
            ":"
        )]
    );
}

#[test]
fn anchor_names_hold_ascii_letters_digits_hyphens_and_underscores() {
    assert_eq!(
        problems(indoc! {r#"
            a: &a_b-1 x
            y: *a_b-1"#}),
        Vec::<(YamlSyntaxProblemKind, String)>::new()
    );
    assert_eq!(
        problems("&a.b x"),
        [
            problem(
                YamlSyntaxProblemKind::UnusedAnchor {
                    name: "a.b".to_owned()
                },
                "&a.b"
            ),
            problem(
                YamlSyntaxProblemKind::UnsupportedAnchorNameCharacter { character: '.' },
                "."
            ),
        ]
    );
    assert_eq!(
        problems(indoc! {r#"
            a: &b x
            c: *b.c"#}),
        [
            problem(
                YamlSyntaxProblemKind::UnusedAnchor {
                    name: "b".to_owned()
                },
                "&b"
            ),
            problem(
                YamlSyntaxProblemKind::UndefinedAlias {
                    name: "b.c".to_owned()
                },
                "*b.c"
            ),
            problem(
                YamlSyntaxProblemKind::UnsupportedAnchorNameCharacter { character: '.' },
                "."
            ),
        ]
    );
    assert_eq!(
        problems("- &[a]"),
        [problem(
            YamlSyntaxProblemKind::UnsupportedAnchorNameCharacter { character: '[' },
            "["
        )]
    );
    assert_eq!(
        problems("&a: b"),
        [problem(
            YamlSyntaxProblemKind::UnusedAnchor {
                name: "a".to_owned()
            },
            "&a"
        )]
    );
}

#[test]
fn tags_end_at_whitespace_and_decode_utf_8_escapes() {
    assert_eq!(problems("!a%C3%A9 x"), []);
    assert_eq!(problems("!a+b x"), []);
    for (input, invalid) in [
        ("!a%4 x", "%"),
        ("!a%FF x", "%"),
        ("!a%C3 x", "%C3"),
        ("!a%C3%41 x", "%C3"),
    ] {
        assert_eq!(
            problems(input),
            [problem(YamlSyntaxProblemKind::InvalidTag, invalid)],
            "{input:?}"
        );
    }
    assert_eq!(
        problems("{a: !!str}"),
        [problem(YamlSyntaxProblemKind::InvalidTag, "}")]
    );
    assert_eq!(
        problems("!<tag:a#b> x"),
        [
            problem(YamlSyntaxProblemKind::UnterminatedVerbatimTag, "!<tag:a"),
            problem(YamlSyntaxProblemKind::InvalidTag, "#b>"),
        ]
    );
    assert_eq!(
        problems("[!!str, x]"),
        [problem(
            YamlSyntaxProblemKind::TagSuffixCharacterOutsideTheYamlSpecification { character: ',' },
            ","
        ),]
    );
    assert_eq!(
        problems("! x"),
        [problem(YamlSyntaxProblemKind::NonSpecificTag, "!")]
    );
}

#[test]
fn directives_follow_the_yamldotnet_grammar() {
    assert_eq!(
        problems(indoc! {r#"
            %YAML 1.1#c
            --- a"#}),
        [problem(
            YamlSyntaxProblemKind::CommentWithoutPrecedingWhitespace,
            "#"
        )]
    );
    assert_eq!(
        problems(indoc! {r#"
        %YAML  01.01
        --- a"#}),
        []
    );
    for input in [
        indoc! {r#"
            %YAML:1.1
            --- a"#},
        indoc! {r#"
            %TAG x y
            --- a"#},
        indoc! {r#"
            %TAG ! a{
            --- a"#},
        indoc! {r#"
            %YAML 1234567890.1
            --- a"#},
    ] {
        assert_eq!(reported_codes(input), ["invalid-directive"], "{input:?}");
    }
    assert_eq!(
        problems(indoc! {r#"
            %TAG !e! a%4
            --- a"#}),
        [problem(YamlSyntaxProblemKind::InvalidTag, "%")]
    );
}

#[test]
fn documents_after_the_first_need_a_start_marker() {
    assert_eq!(
        problems(indoc! {r#"
            --- a
            ...
            b"#}),
        [problem(
            YamlSyntaxProblemKind::MissingDocumentStartMarker,
            "b"
        )]
    );
    assert_eq!(
        problems(indoc! {r#"
        --- a
        ...
        ...
        --- b"#}),
        []
    );
    assert_eq!(
        problems(indoc! {r#"
            --- |
            x
        "#}),
        [problem(
            YamlSyntaxProblemKind::ContentAfterDocumentRoot,
            "x"
        )]
    );
}

#[test]
fn tag_directives_reach_later_documents_without_directives() {
    let input = indoc! {r#"
        %TAG !e! tag:e.com,2000:
        --- !e!a x
        --- !e!b y
        ...
        %YAML 1.1
        --- !e!c z"#};
    assert_eq!(
        problems(input),
        [
            problem(
                YamlSyntaxProblemKind::TagHandleDeclaredInAnEarlierDocument {
                    handle: "!e!".to_owned()
                },
                "!e!b"
            ),
            problem(
                YamlSyntaxProblemKind::UndefinedTagHandle {
                    handle: "!e!".to_owned()
                },
                "!e!c"
            ),
        ]
    );
    let source = source(input);
    let stream = parse_yaml(&source);
    let resolved: Vec<_> = stream
        .documents
        .iter()
        .map(|document| {
            document
                .root
                .properties
                .tag
                .as_ref()
                .and_then(|tag| tag.resolved.clone())
        })
        .collect();
    assert_eq!(
        resolved,
        [
            Some("tag:e.com,2000:a".to_owned()),
            Some("tag:e.com,2000:b".to_owned()),
            None
        ]
    );
    assert_eq!(
        codes(&reported_problems(&parse_yaml(&source))),
        ["undefined-tag-handle"]
    );
}
