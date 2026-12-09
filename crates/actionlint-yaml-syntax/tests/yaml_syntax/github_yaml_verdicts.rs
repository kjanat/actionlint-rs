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
        similar_asserts::assert_eq!(
            actual: kind.github_verdict(),
            expected: GithubYamlVerdict::AcceptsAgainstTheYamlSpecification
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
        similar_asserts::assert_eq!(actual: kind.github_verdict(), expected: GithubYamlVerdict::RejectsTheFile);
    }
    for kind in [
        YamlSyntaxProblemKind::ColonInsideFlowPlainScalar,
        YamlSyntaxProblemKind::NonSpecificTag,
    ] {
        similar_asserts::assert_eq!(
            actual: kind.github_verdict(),
            expected: GithubYamlVerdict::RunnerRejectsAndWorkflowServiceAccepts
        );
    }
    similar_asserts::assert_eq!(actual: reported_codes("run: ! echo ran"), expected: Vec::<String>::new());
    similar_asserts::assert_eq!(
        actual: reported_codes("with: { tags: actionlint:test }"),
        expected: Vec::<String>::new()
    );
    similar_asserts::assert_eq!(
        actual: YamlSyntaxProblemKind::DuplicateAnchor {
            name: "a".to_owned()
        }
        .github_verdict(),
        expected: GithubYamlVerdict::AcceptsLikeTheYamlSpecification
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
        similar_asserts::assert_eq!(actual: reported_codes(input), expected: Vec::<String>::new(), "{input:?}");
    }
}

#[test]
fn a_tab_is_whitespace_only_where_no_simple_key_may_start() {
    similar_asserts::assert_eq!(
        actual: problems("-\ta"),
        expected: [problem(YamlSyntaxProblemKind::TabInIndentation, "\t")]
    );
    similar_asserts::assert_eq!(actual: problems("a:\t b"), expected: []);
    similar_asserts::assert_eq!(actual: problems(concat!("- a\t\n", "- b",)), expected: []);
    similar_asserts::assert_eq!(
        actual: problems(concat!("a: 1\n", "\t\n", "b: 2",)),
        expected: [problem(YamlSyntaxProblemKind::TabInIndentation, "\t")]
    );
    similar_asserts::assert_eq!(
        actual: problems(concat!("a: >\n", "\t\n", "  x\n",)),
        expected: [problem(YamlSyntaxProblemKind::TabInIndentation, "\t")]
    );
}

#[test]
fn a_required_implicit_key_needs_a_value_indicator_on_its_line() {
    similar_asserts::assert_eq!(
        actual: problems(indoc! {r#"
            seq:
            &anchor
            - a
            - b"#}),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: problems(indoc! {r#"
            - a
            - b: c
              d
        "#}),
        expected: [problem(
            YamlSyntaxProblemKind::MissingMappingValueIndicator,
            "d"
        )]
    );
}

#[test]
fn implicit_keys_end_after_1024_utf_16_code_units() {
    let key_of = |text: String| format!("{text}: v");
    similar_asserts::assert_eq!(actual: problems(&key_of("x".repeat(1024))), expected: []);
    similar_asserts::assert_eq!(
        actual: problems(&key_of("x".repeat(1025))),
        expected: [problem(YamlSyntaxProblemKind::MappingValueNotAllowed, ":")]
    );
    similar_asserts::assert_eq!(
        actual: problems(&key_of(format!("\u{1F600}{}", "x".repeat(1022)))),
        expected: []
    );
    similar_asserts::assert_eq!(actual: problems(&key_of("\u{E9}".repeat(1024))), expected: []);
}

#[test]
fn flow_lines_and_plain_continuations_at_the_parent_indentation_are_read_on() {
    similar_asserts::assert_eq!(
        actual: problems(indoc! {r#"
            a: [b
            c]"#}),
        expected: [problem(
            YamlSyntaxProblemKind::FlowContentLineNotIndented,
            "c"
        )]
    );
    similar_asserts::assert_eq!(
        actual: problems(indoc! {r#"
            key: [
              a
            ]"#}),
        expected: [problem(
            YamlSyntaxProblemKind::FlowContentLineNotIndented,
            "]"
        )]
    );
    similar_asserts::assert_eq!(
        actual: problems(concat!("a: [b,\n", "\tc]",)),
        expected: [problem(
            YamlSyntaxProblemKind::FlowContentLineNotIndented,
            "c"
        )]
    );
}

#[test]
fn flow_plain_scalars_end_at_question_marks_and_reject_inner_colons() {
    similar_asserts::assert_eq!(
        actual: problems("[a?b]"),
        expected: [problem(
            YamlSyntaxProblemKind::MissingFlowEntrySeparator,
            "?"
        )]
    );
    similar_asserts::assert_eq!(
        actual: problems("[a:b]"),
        expected: [problem(
            YamlSyntaxProblemKind::ColonInsideFlowPlainScalar,
            ":"
        )]
    );
    similar_asserts::assert_eq!(
        actual: problems("[:x]"),
        expected: [problem(
            YamlSyntaxProblemKind::ValueIndicatorWithoutKey,
            ":"
        )]
    );
    similar_asserts::assert_eq!(
        actual: problems("- [-]"),
        expected: [problem(
            YamlSyntaxProblemKind::PlainScalarDashBeforeFlowIndicator,
            "-"
        )]
    );
    similar_asserts::assert_eq!(actual: problems("[?a]"), expected: []);
}

#[test]
fn a_value_indicator_after_a_flow_entry_without_key_token_is_rejected() {
    similar_asserts::assert_eq!(
        actual: problems(indoc! {r#"
            {a
            : b}"#}),
        expected: [problem(
            YamlSyntaxProblemKind::MissingFlowEntrySeparator,
            ":"
        )]
    );
    similar_asserts::assert_eq!(
        actual: problems(indoc! {r#"
            {"a"
            : b}"#}),
        expected: [problem(
            YamlSyntaxProblemKind::MissingFlowEntrySeparator,
            ":"
        )]
    );
}

#[test]
fn anchor_names_hold_ascii_letters_digits_hyphens_and_underscores() {
    similar_asserts::assert_eq!(
        actual: problems(indoc! {r#"
            a: &a_b-1 x
            y: *a_b-1"#}),
        expected: Vec::<(YamlSyntaxProblemKind, String)>::new()
    );
    similar_asserts::assert_eq!(
        actual: problems("&a.b x"),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: problems(indoc! {r#"
            a: &b x
            c: *b.c"#}),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: problems("- &[a]"),
        expected: [problem(
            YamlSyntaxProblemKind::UnsupportedAnchorNameCharacter { character: '[' },
            "["
        )]
    );
    similar_asserts::assert_eq!(
        actual: problems("&a: b"),
        expected: [problem(
            YamlSyntaxProblemKind::UnusedAnchor {
                name: "a".to_owned()
            },
            "&a"
        )]
    );
}

#[test]
fn tags_end_at_whitespace_and_decode_utf_8_escapes() {
    similar_asserts::assert_eq!(actual: problems("!a%C3%A9 x"), expected: []);
    similar_asserts::assert_eq!(actual: problems("!a+b x"), expected: []);
    for (input, invalid) in [
        ("!a%4 x", "%"),
        ("!a%FF x", "%"),
        ("!a%C3 x", "%C3"),
        ("!a%C3%41 x", "%C3"),
    ] {
        similar_asserts::assert_eq!(
            actual: problems(input),
            expected: [problem(YamlSyntaxProblemKind::InvalidTag, invalid)],
            "{input:?}"
        );
    }
    similar_asserts::assert_eq!(
        actual: problems("{a: !!str}"),
        expected: [problem(YamlSyntaxProblemKind::InvalidTag, "}")]
    );
    similar_asserts::assert_eq!(
        actual: problems("!<tag:a#b> x"),
        expected: [
            problem(YamlSyntaxProblemKind::UnterminatedVerbatimTag, "!<tag:a"),
            problem(YamlSyntaxProblemKind::InvalidTag, "#b>"),
        ]
    );
    similar_asserts::assert_eq!(
        actual: problems("[!!str, x]"),
        expected: [problem(
            YamlSyntaxProblemKind::TagSuffixCharacterOutsideTheYamlSpecification { character: ',' },
            ","
        ),]
    );
    similar_asserts::assert_eq!(
        actual: problems("! x"),
        expected: [problem(YamlSyntaxProblemKind::NonSpecificTag, "!")]
    );
}

#[test]
fn directives_follow_the_yamldotnet_grammar() {
    similar_asserts::assert_eq!(
        actual: problems(indoc! {r#"
            %YAML 1.1#c
            --- a"#}),
        expected: [problem(
            YamlSyntaxProblemKind::CommentWithoutPrecedingWhitespace,
            "#"
        )]
    );
    similar_asserts::assert_eq!(
        actual: problems(indoc! {r#"
        %YAML  01.01
        --- a"#}),
        expected: []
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
        similar_asserts::assert_eq!(actual: reported_codes(input), expected: ["invalid-directive"], "{input:?}");
    }
    similar_asserts::assert_eq!(
        actual: problems(indoc! {r#"
            %TAG !e! a%4
            --- a"#}),
        expected: [problem(YamlSyntaxProblemKind::InvalidTag, "%")]
    );
}

#[test]
fn documents_after_the_first_need_a_start_marker() {
    similar_asserts::assert_eq!(
        actual: problems(indoc! {r#"
            --- a
            ...
            b"#}),
        expected: [problem(
            YamlSyntaxProblemKind::MissingDocumentStartMarker,
            "b"
        )]
    );
    similar_asserts::assert_eq!(
        actual: problems(indoc! {r#"
        --- a
        ...
        ...
        --- b"#}),
        expected: []
    );
    similar_asserts::assert_eq!(
        actual: problems(indoc! {r#"
            --- |
            x
        "#}),
        expected: [problem(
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
    similar_asserts::assert_eq!(
        actual: problems(input),
        expected: [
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
    similar_asserts::assert_eq!(
        actual: resolved,
        expected: [
            Some("tag:e.com,2000:a".to_owned()),
            Some("tag:e.com,2000:b".to_owned()),
            None
        ]
    );
    similar_asserts::assert_eq!(
        actual: codes(&reported_problems(&parse_yaml(&source))),
        expected: ["undefined-tag-handle"]
    );
}

#[test]
fn anchor_problems_follow_the_yaml_specification_that_github_applies() {
    let anchor_problems = [
        YamlSyntaxProblemKind::DuplicateAnchor {
            name: "x".to_owned(),
        },
        YamlSyntaxProblemKind::UnusedAnchor {
            name: "x".to_owned(),
        },
    ];
    similar_asserts::assert_eq!(
        actual: anchor_problems
            .iter()
            .map(|kind| (kind.clone(), kind.github_verdict()))
            .collect::<Vec<_>>(),
        expected: anchor_problems
            .iter()
            .map(|kind| {
                (
                    kind.clone(),
                    GithubYamlVerdict::AcceptsLikeTheYamlSpecification,
                )
            })
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_tab_before_the_first_sequence_entry_is_rejected() {
    similar_asserts::assert_eq!(
        actual: problems("\t- a"),
        expected: [problem(YamlSyntaxProblemKind::TabInIndentation, "\t")],
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GithubLoadVerdict {
    LoadedTheWorkflow,
    RejectedTheWorkflowFile,
}

macro_rules! github_yaml_probe {
    ($directory:literal, $file_name:literal, $github_run:literal, $verdict:ident) => {
        (
            $file_name,
            include_str!(concat!(
                "../../../actionlint-conformance-testing/probes/github/",
                $directory,
                "/",
                $file_name
            )),
            concat!(
                "https://github.com/kjanat/actionlint-rs/actions/runs/",
                $github_run
            ),
            GithubLoadVerdict::$verdict,
        )
    };
}

const GITHUB_YAML_PROBES: [(&str, &str, &str, GithubLoadVerdict); 19] = [
    github_yaml_probe!(
        "2026-12-08-yaml-expression-syntax",
        "probe-flow-sequence-unquoted-expression.yml",
        47998208936,
        RejectedTheWorkflowFile
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-expression-syntax",
        "probe-flow-sequence-quoted-expression.yml",
        47998212886,
        LoadedTheWorkflow
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-expression-syntax",
        "probe-plain-scalar-colon-space-in-expression-string.yml",
        47998210709,
        RejectedTheWorkflowFile
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-expression-syntax",
        "probe-repeated-insert-key.yml",
        47998212725,
        LoadedTheWorkflow
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-hash-directly-after-flow-sequence.yml",
        48019676923,
        LoadedTheWorkflow
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-colon-space-in-flow-plain-scalar.yml",
        48019676829,
        LoadedTheWorkflow
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-bare-exclamation-tag.yml",
        48019676893,
        LoadedTheWorkflow
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-flow-implicit-key-spanning-lines.yml",
        48019672422,
        RejectedTheWorkflowFile
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-question-mark-in-flow-plain-scalar.yml",
        48019674535,
        RejectedTheWorkflowFile
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-block-scalar-indentation-zero.yml",
        48019670677,
        RejectedTheWorkflowFile
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-yaml-version-1-2-directive.yml",
        48019668652,
        RejectedTheWorkflowFile
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-leading-document-end-marker.yml",
        48019664823,
        RejectedTheWorkflowFile
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-escaped-slash-in-double-quotes.yml",
        48019662883,
        RejectedTheWorkflowFile
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-anchor-name-with-dot.yml",
        48019660485,
        RejectedTheWorkflowFile
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-colon-at-flow-plain-scalar-start.yml",
        48019658362,
        RejectedTheWorkflowFile
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-unknown-directive.yml",
        48019653240,
        RejectedTheWorkflowFile
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-value-indicator-without-key.yml",
        48019656116,
        RejectedTheWorkflowFile
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-tab-before-comment-line.yml",
        48019651497,
        RejectedTheWorkflowFile
    ),
    github_yaml_probe!(
        "2026-12-08-yaml-service-parser",
        "probe-tab-after-sequence-dash.yml",
        48019649927,
        RejectedTheWorkflowFile
    ),
];

#[test]
fn the_yaml_parser_alone_accepts_and_rejects_the_yaml_github_did() {
    let (actual, expected): (Vec<_>, Vec<_>) = GITHUB_YAML_PROBES
        .iter()
        .map(|(file_name, text, github_run, verdict)| {
            let rejects = parse_yaml(&source(text))
                .syntax_problems
                .iter()
                .any(|problem| problem.github_verdict() == GithubYamlVerdict::RejectsTheFile);
            let parser_verdict = if rejects {
                GithubLoadVerdict::RejectedTheWorkflowFile
            } else {
                GithubLoadVerdict::LoadedTheWorkflow
            };
            (
                (*file_name, *github_run, parser_verdict),
                (*file_name, *github_run, *verdict),
            )
        })
        .unzip();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
}
