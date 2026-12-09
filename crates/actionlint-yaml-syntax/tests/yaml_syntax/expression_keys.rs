use actionlint_yaml_syntax::{YamlSyntaxProblemKind, YamlTokenCategory};
use indoc::indoc;

use crate::common::{events_with_diagnostics, first_root, mapping_value, parse, slice};

#[test]
fn repeated_insert_expression_keys_are_kept_without_diagnostics() {
    let input = indoc! {r#"
        env:
          ${{ insert }}: ${{ fromjson(vars.SOMEVAR) }}
          ${{ insert }}: ${{ matrix.target.os }}
    "#};
    let (source, stream, diagnostics) = parse(input);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert!(stream.syntax_problems.is_empty());
    let entries = &mapping_value(first_root(&stream), "env")
        .as_mapping()
        .unwrap()
        .entries;
    let pairs: Vec<_> = entries
        .iter()
        .map(|entry| {
            (
                entry.key.as_scalar().unwrap().value.as_str(),
                entry.value.as_scalar().unwrap().value.as_str(),
            )
        })
        .collect();
    assert_eq!(
        pairs,
        [
            ("${{ insert }}", "${{ fromjson(vars.SOMEVAR) }}"),
            ("${{ insert }}", "${{ matrix.target.os }}"),
        ]
    );
    assert_ne!(entries[0].key.span, entries[1].key.span);
    assert_eq!(slice(&source, entries[0].key.span), "${{ insert }}");
    assert_eq!(slice(&source, entries[1].key.span), "${{ insert }}");
}

#[test]
fn plain_expression_values_keep_their_text() {
    let (rendered, codes) = events_with_diagnostics(indoc! {r#"
            if: ${{ a == 'b:c' }}
            key: ${{ x }} tail
            run: ${{ f(a.b, 'c d') }}
            "${{ insert }}": v
        "#});
    assert!(codes.is_empty(), "{codes:?}");
    assert_eq!(
        rendered,
        [
            "+STR",
            "+DOC",
            "+MAP",
            "=VAL :if",
            "=VAL :${{ a == 'b:c' }}",
            "=VAL :key",
            "=VAL :${{ x }} tail",
            "=VAL :run",
            "=VAL :${{ f(a.b, 'c d') }}",
            "=VAL \"${{ insert }}",
            "=VAL :v",
            "-MAP",
            "-DOC",
            "-STR",
        ]
        .join("\n")
    );
}

#[test]
fn a_colon_and_space_inside_a_plain_expression_ends_the_scalar() {
    let (_, stream, _) = parse("if: ${{ a == 'b: c' }}\n");
    let kinds: Vec<_> = stream
        .syntax_problems
        .iter()
        .map(|problem| problem.kind.clone())
        .collect();
    assert_eq!(kinds, [YamlSyntaxProblemKind::MappingValueNotAllowed]);
    let entries = &first_root(&stream).as_mapping().unwrap().entries;
    assert_eq!(entries[0].value.as_scalar().unwrap().value, "${{ a == 'b");
    assert_eq!(entries[1].value.as_scalar().unwrap().value, "c' }}");
}

#[test]
fn braces_inside_a_flow_sequence_stay_flow_indicators() {
    let (rendered, codes) = events_with_diagnostics("[${{ a }}]");
    assert_eq!(codes, ["missing-flow-entry-separator"]);
    assert_eq!(
        rendered,
        [
            "+STR", "+DOC", "+SEQ []", "=VAL :$", "+MAP {}", "+MAP {}", "=VAL :a", "=VAL :",
            "-MAP", "=VAL :", "-MAP", "-SEQ", "-DOC", "-STR",
        ]
        .join("\n")
    );
}

#[test]
fn typed_problems_carry_spans_and_kinds() {
    let (source, stream, _) = parse(indoc! {r#"
        [a, , b]
        x: *missing"#});
    let problems = &stream.syntax_problems;
    assert_eq!(problems.len(), 3);
    assert_eq!(
        problems[0].kind,
        YamlSyntaxProblemKind::UnexpectedToken {
            found: YamlTokenCategory::FlowEntry
        }
    );
    assert_eq!(slice(&source, problems[0].span), ",");
    assert_eq!(
        problems[2].kind,
        YamlSyntaxProblemKind::UndefinedAlias {
            name: "missing".to_owned()
        }
    );
    assert_eq!(slice(&source, problems[2].span), "*missing");
}

#[test]
fn flow_and_character_problems_carry_the_characters() {
    let (_, _, problems) = parse(indoc! {r#"
        a: ]
        b: [c}
        d: @e
    "#});
    let kinds: Vec<_> = problems.into_iter().map(|problem| problem.kind).collect();
    assert_eq!(
        kinds,
        [
            YamlSyntaxProblemKind::UnmatchedFlowCollectionEnd { character: ']' },
            YamlSyntaxProblemKind::MismatchedFlowCollectionEnd {
                expected: ']',
                found: '}'
            },
            YamlSyntaxProblemKind::UnexpectedCharacter { character: '@' },
        ]
    );
}
