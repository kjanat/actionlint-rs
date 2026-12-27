use actionlint_yaml_syntax::ParseLimits;
use actionlint_yaml_syntax::parse_yaml_with_limits;
use indoc::indoc;

use crate::common::all_nodes;
use crate::common::assert_source_map_invariants;
use crate::common::source;

const TRICKY_DOCUMENTS: [&str; 12] = [
    include_str!("../fixtures/workflow.yml"),
    indoc! {r#"
        %YAML 1.2
        %TAG !e! tag:example.com,2000:
        --- !e!root &r
        ? [a, {b: c}]
        : *r
        ... # end
    "#},
    indoc! {r#"
        key: "esc \x41 \u263A \U0001F600 \
           folded"
        other: 'it''s'
    "#},
    concat!(
        "lit: |+2\n",
        "    two\n",
        "\n",
        "  \n",
        "fold: >-\n",
        "  a\n",
        "   b\n",
        "\n",
        "  c\n",
    ),
    "[a, {b: [c, {d: e}], f: g}, \"h\":i, ? j : k, : l]\n",
    indoc! {r#"
        - - - a
          - b
        - ? c
          : d
        -
          e: f
    "#},
    concat!("\u{FEFF}a:\r\n", "  - b\r\n", "  - c: |\r\n", "      d\r\n",),
    indoc! {r#"
        a: [b
        c: "d
        e: 'f
        g: {h
    "#},
    "&a [*a, !t &b {*b : *a}]\n",
    concat!("\t- a\n", "  -\tb\n", " :c\n", "? \n", ":\n",),
    concat!("--- |\n", "%not\n", "---\n", "... \n", "--- >\n", " x\n",),
    indoc! {r#"
        é: ü
        😀: [ö, "ß\u00e9"]
    "#},
];

fn assert_parse_is_sound(text: &str) {
    let source = source(text);
    let limits = ParseLimits {
        maximum_nesting_depth: 32,
        maximum_node_count: 10_000,
    };
    let stream = parse_yaml_with_limits(&source, limits);
    for problem in &stream.syntax_problems {
        assert!(
            source.slice(problem.span).is_some(),
            "{text:?}: {problem:?}"
        );
    }
    for comment in &stream.comments {
        assert!(source.slice(comment.span).is_some(), "{text:?}");
    }
    for node in all_nodes(&stream) {
        assert!(source.slice(node.span).is_some(), "{text:?}: {node:?}");
        if let Some(scalar) = node.as_scalar() {
            assert_source_map_invariants(&source, scalar);
        }
    }
}

#[test]
fn every_prefix_of_tricky_documents_parses() {
    for document in TRICKY_DOCUMENTS {
        for (index, _) in document.char_indices() {
            assert_parse_is_sound(&document[..index]);
            assert_parse_is_sound(&document[index..]);
        }
        assert_parse_is_sound(document);
    }
}

struct Xorshift(u64);

impl Xorshift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

#[test]
fn generated_garbage_parses() {
    let alphabet: Vec<char> = concat!(
        "-?:,[]{}#&*!|>'\"%@`\\ \t\n",
        "\r\n",
        "  ab0.~é😀\u{FEFF}\u{85}\u{2028}<",
    )
    .chars()
    .collect();
    let mut random = Xorshift(0x9E37_79B9_7F4A_7C15);
    for _ in 0..20_000 {
        let length = usize::try_from(random.next() % 48).unwrap();
        let text: String = (0..length)
            .map(|_| {
                alphabet[usize::try_from(random.next() % u64::try_from(alphabet.len()).unwrap())
                    .unwrap()]
            })
            .collect();
        assert_parse_is_sound(&text);
    }
}
