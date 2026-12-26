use indoc::formatdoc;
use indoc::indoc;
const YAMLDOTNET_PROBE_INPUTS: [(&str, &str); 124] = [
    (
        "tab-before-comment-line",
        concat!("a:\n", "\t# only a comment\n", "b: 1",),
    ),
    (
        "tab-on-empty-line-in-block-scalar",
        concat!("k: |\n", "  a\n", "\t\n", "  b\n",),
    ),
    ("tab-before-flow-entry", concat!("[a,\n", "\tb]",)),
    (
        "tab-on-empty-line-after-plain-scalar",
        concat!("a: 1\n", "\t\n", "b: 2",),
    ),
    ("tab-before-nested-key", concat!("a:\n", "\tb: c\n",)),
    (
        "closing-bracket-at-parent-indentation",
        indoc! {r#"
        key: [
          a
        ]"#},
    ),
    (
        "unclosed-flow-sequence-before-key",
        indoc! {r#"
        a: [b, c
        d: e
    "#},
    ),
    ("flow-key-after-missing-comma", "{a: 1 [b]: 2}"),
    ("second-value-on-one-line", "a: b: c"),
    (
        "required-key-in-sequence",
        indoc! {r#"
        - a
        b
    "#},
    ),
    ("comment-after-closing-quote", "k: \"a\"#b"),
    (
        "double-quoted-line-at-parent-indentation",
        indoc! {r#"
            a: "x
            \t"
        "#},
    ),
    (
        "unterminated-single-quoted-scalar",
        indoc! {r#"
        a: 'x
        ''
        b: 1
    "#},
    ),
    ("tag-with-plus", "!a+b x"),
    ("tag-with-escaped-ascii-octet", "!a%41 x"),
    ("tag-with-short-escape", "!a%4 x"),
    ("tag-with-escaped-two-octet-character", "!a%C3%A9 x"),
    ("tag-with-truncated-escape-sequence", "!a%C3 x"),
    ("tag-with-invalid-leading-octet", "!a%FF x"),
    ("anchor-with-full-stop", "&a.b x"),
    ("anchor-before-brace", "&a{ x"),
    ("anchor-before-closing-bracket", "[&a]"),
    ("anchor-before-space-and-bracket", "[&a ]"),
    ("anchor-before-colon-and-text", "&a:b x"),
    ("tag-at-end-of-line", "a: !!str\n"),
    ("tag-before-closing-brace", "{a: !!str}"),
    ("tag-before-closing-bracket", "[!!str]"),
    ("tag-before-space-and-bracket", "[!!str ]"),
    ("tag-with-comma", "!!str, x"),
    (
        "tag-directive-for-a-later-document",
        indoc! {r#"
            %TAG !e! tag:e.com,2000:
            --- !e!a x
            --- !e!b y"#},
    ),
    (
        "tag-directive-after-yaml-directive-document",
        indoc! {r#"
            %TAG !e! tag:e.com,2000:
            --- !e!a x
            %YAML 1.1
            --- !e!b y"#},
    ),
    (
        "yaml-directive-1-1",
        indoc! {r#"
        %YAML 1.1
        --- a"#},
    ),
    (
        "yaml-directive-with-adjacent-comment",
        indoc! {r#"
        %YAML 1.1#c
        --- a"#},
    ),
    (
        "yaml-directive-with-two-spaces",
        indoc! {r#"
        %YAML  1.1
        ---"#},
    ),
    (
        "yaml-directive-with-leading-zero-minor",
        indoc! {r#"
        %YAML 1.01
        ---"#},
    ),
    (
        "yaml-directive-with-leading-zero-major",
        indoc! {r#"
        %YAML 01.1
        ---"#},
    ),
    (
        "yaml-directive-with-trailing-word",
        indoc! {r#"
        %YAML 1.1 x
        ---"#},
    ),
    (
        "yaml-directive-with-ten-digit-major",
        indoc! {r#"
            %YAML 1234567890.1
            ---"#},
    ),
    (
        "yaml-directive-without-version",
        indoc! {r#"
        %YAML
        ---"#},
    ),
    (
        "yaml-directive-with-colon",
        indoc! {r#"
        %YAML:1.1
        ---"#},
    ),
    (
        "directive-without-name",
        indoc! {r#"
        %
        ---"#},
    ),
    (
        "tag-directive-without-closing-exclamation-mark",
        indoc! {r#"
            %TAG !e tag:e.com,2000:
            ---"#},
    ),
    (
        "tag-directive-with-short-escape",
        indoc! {r#"
        %TAG !e! a%4
        ---"#},
    ),
    (
        "top-level-literal-with-indentation-indicator",
        indoc! {r#"
            --- |1
             x
        "#},
    ),
    (
        "top-level-literal-with-indentation-indicator-at-column-zero",
        indoc! {r#"
            --- |1
            x
        "#},
    ),
    (
        "nested-literal-with-indentation-indicator",
        indoc! {r#"
        a: |2
           x
    "#},
    ),
    (
        "top-level-literal",
        indoc! {r#"
        --- |
         x
    "#},
    ),
    ("dash-before-closing-bracket", "- [-]"),
    ("dash-before-letter-in-flow", "[-a]"),
    ("dash-and-space-in-flow", "[- a]"),
    (
        "dash-and-line-break-in-flow",
        indoc! {r#"
        [-
        ]"#},
    ),
    (
        "second-value-after-explicit-key",
        indoc! {r#"
        ? a
        : b
        : c"#},
    ),
    ("question-mark-inside-flow-plain-scalar", "[a?b]"),
    ("explicit-key-in-flow-sequence", "[a, ?b]"),
    ("question-mark-at-start-of-flow-scalar", "[?a]"),
    ("question-mark-at-start-of-flow-mapping-key", "{?a: b}"),
    ("colon-inside-flow-plain-scalar", "[a:b]"),
    ("colon-before-closing-bracket", "[a:]"),
    ("colon-before-closing-brace", "{a:}"),
    ("colon-inside-flow-mapping-value", "{a: b:c}"),
    ("colon-after-space-in-flow-plain-scalar", "[a :b]"),
    (
        "document-end-after-bare-document",
        indoc! {r#"
        a
        ..."#},
    ),
    (
        "document-end-before-first-document",
        indoc! {r#"
        ...
        --- a"#},
    ),
    (
        "bare-document-after-document-end",
        indoc! {r#"
        --- a
        ...
        b"#},
    ),
    (
        "explicit-document-after-document-end",
        indoc! {r#"
        --- a
        ...
        --- b"#},
    ),
    (
        "two-document-ends",
        indoc! {r#"
        --- a
        ...
        ...
        --- b"#},
    ),
    (
        "document-end-after-comment",
        indoc! {r#"
        # c
        ...
    "#},
    ),
    (
        "double-quoted-continuation-in-sequence",
        indoc! {r#"
        - "a
         b""#},
    ),
    (
        "double-quoted-continuation-at-parent-indentation",
        indoc! {r#"
            a:
              - "x
            y""#},
    ),
    (
        "tab-before-comment-after-quoted-scalar",
        "key: \"value\"\t# c",
    ),
    ("trailing-tab-after-plain-scalar", "a: b\t\n"),
    ("tab-at-start-of-stream", "\ta: b"),
    ("tab-after-value-indicator", "a:\t b"),
    ("tab-after-sequence-entry-indicator", "-\ta"),
    ("trailing-tab-in-sequence", concat!("- a\t\n", "- b",)),
    ("comment-after-single-quoted-scalar", "a: 'b'#c"),
    ("anchor-before-value-indicator", "&a: b"),
    ("undefined-alias", "a: *b\n"),
    (
        "closing-bracket-at-column-zero",
        indoc! {r#"
        a: [b
        ]"#},
    ),
    (
        "unknown-directive",
        indoc! {r#"
        %FOO
        ---
        a"#},
    ),
    (
        "block-mapping-after-document-end",
        indoc! {r#"
        a: b
        ...
        c: d"#},
    ),
    ("verbatim-tag-with-number-sign", "!<tag:a#b> x"),
    ("tag-with-comma-in-sequence", "- !a,b x"),
    ("verbatim-local-tag", "!<!> x"),
    ("empty-verbatim-tag", "!<> x"),
    ("non-specific-tag", "! x"),
    ("secondary-tag-handle-without-suffix", "!! x"),
    ("named-tag-handle-without-suffix", "!e! x"),
    ("undeclared-named-tag-handle", "!a!b x"),
    ("undeclared-named-tag-handle-with-underscore", "!a_b!c x"),
    (
        "tab-after-literal-block-scalar",
        concat!("a: |\n", "  x\n", "\tb: 1\n",),
    ),
    (
        "tab-before-folded-block-scalar-content",
        concat!("a: >\n", "\t\n", "  x\n",),
    ),
    (
        "comma-at-start-of-flow-line",
        indoc! {r#"
        [a
        ,b]"#},
    ),
    (
        "value-indicator-on-next-line-in-flow-mapping",
        indoc! {r#"
        {a
        : b}"#},
    ),
    (
        "value-indicator-after-quoted-key-on-next-line",
        indoc! {r#"
            {"a"
            : b}"#},
    ),
    (
        "value-indicator-on-next-line-in-flow-sequence-after-quoted-key",
        indoc! {r#"
            ["a"
            : b]"#},
    ),
    (
        "value-indicator-on-next-line-in-flow-sequence",
        indoc! {r#"
        [a
        : b]"#},
    ),
    (
        "flow-sequence-key-at-block-indentation",
        indoc! {r#"
        a: 1
        [b]: 2"#},
    ),
    (
        "sequence-entry-at-mapping-indentation",
        indoc! {r#"
        a: 1
        - b"#},
    ),
    (
        "plain-scalar-at-required-key-position",
        indoc! {r#"
            - a
            - b: c
              d
        "#},
    ),
    ("escaped-slash", "x: \"a\\/b\""),
    ("escaped-single-quote", "x: \"a\\'b\""),
    ("escaped-surrogate", "x: \"\\uD800\""),
    ("escaped-code-point-above-unicode", "x: \"\\U00110000\""),
    (
        "multi-line-plain-scalar-before-value-indicator",
        indoc! {r#"
            a:
              b
              c: d"#},
    ),
    (
        "document-marker-inside-single-quoted-scalar",
        indoc! {r#"
            a: 'b
            ---
            c'"#},
    ),
    ("quoted-key-with-space-before-colon", "\"a\" : b"),
    ("plain-key-with-space-before-colon", "a : b"),
    ("flow-sequence-key", "[a, b]: c"),
    ("tab-line-after-quoted-scalar", concat!("a: 'x'\n", "\t",)),
    ("tab-line-after-empty-value", concat!("a:\n", "\t",)),
    ("tab-line-after-plain-scalar", concat!("a: x\n", "\t",)),
    (
        "explicit-literal-key",
        indoc! {r#"
        ? |
          x
        : y"#},
    ),
    (
        "flow-sequence-line-at-parent-indentation",
        indoc! {r#"
        a: [b,
        c]"#},
    ),
    (
        "flow-sequence-line-at-sequence-indentation",
        indoc! {r#"
            a:
              - [b,
              c]"#},
    ),
    (
        "double-quoted-line-at-key-indentation",
        indoc! {r#"
        a: "b
        c""#},
    ),
    (
        "top-level-double-quoted-continuation",
        indoc! {r#"
        ---
        "a
        b""#},
    ),
    ("tab-before-nested-sequence", concat!("-\n", "\t- a",)),
    ("flow-mapping-ending-with-adjacent-comment", "{ a: 1 }#c"),
    (
        "literal-header-with-adjacent-comment",
        indoc! {r#"
        a: |#c
          x"#},
    ),
    (
        "plain-continuation-at-parent-indentation-in-flow",
        indoc! {r#"
            a: [b
            c]"#},
    ),
    ("empty-anchor", "& x"),
    ("empty-alias", "* x"),
    (
        "alias-with-full-stop",
        indoc! {r#"
        a: &b x
        c: *b.c"#},
    ),
];

pub fn yamldotnet_probe_inputs() -> Vec<(&'static str, String)> {
    let mut inputs: Vec<(&'static str, String)> = YAMLDOTNET_PROBE_INPUTS
        .iter()
        .map(|(name, input)| (*name, (*input).to_owned()))
        .collect();
    inputs.extend([
        (
            "plain-key-of-1024-characters",
            format!("{}: v", "x".repeat(1024)),
        ),
        (
            "plain-key-of-1025-characters",
            format!("{}: v", "x".repeat(1025)),
        ),
        (
            "plain-key-of-1024-utf-16-code-units-with-an-astral-character",
            format!("\u{1F600}{}: v", "x".repeat(1022)),
        ),
        (
            "plain-key-of-1025-utf-16-code-units-with-an-astral-character",
            format!("\u{1F600}{}: v", "x".repeat(1023)),
        ),
        (
            "plain-key-of-1024-two-byte-characters",
            format!("{}: v", "\u{E9}".repeat(1024)),
        ),
        (
            "explicit-key-of-1030-characters",
            formatdoc!(
                r#"
                ? {}
                : v"#,
                "x".repeat(1030)
            ),
        ),
        (
            "quoted-key-of-1032-characters",
            format!("\"{}\": v", "x".repeat(1030)),
        ),
    ]);
    inputs
}
