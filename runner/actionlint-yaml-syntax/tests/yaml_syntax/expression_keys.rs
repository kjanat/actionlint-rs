use actionlint_yaml_syntax::YamlSyntaxProblemKind;
use actionlint_yaml_syntax::YamlTokenCategory;
use indoc::indoc;

use crate::common::events_with_diagnostics;
use crate::common::first_root;
use crate::common::mapping_value;
use crate::common::parse;
use crate::common::slice;

#[test]
fn repeated_insert_expression_keys_are_kept_without_diagnostics() {
    let input = indoc! {r#"
        env:
          ${{ insert }}: ${{ fromjson(vars.SOMEVAR) }}
          ${{ insert }}: ${{ matrix.target.os }}
    "#};
    let (source, stream, diagnostics) = parse(input);
    similar_asserts::assert_eq!(actual: diagnostics, expected: Vec::new());
    similar_asserts::assert_eq!(actual: stream.syntax_problems, expected: Vec::new());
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
    similar_asserts::assert_eq!(
        actual: pairs,
        expected: [
            ("${{ insert }}", "${{ fromjson(vars.SOMEVAR) }}"),
            ("${{ insert }}", "${{ matrix.target.os }}"),
        ]
    );
    assert_ne!(entries[0].key.span, entries[1].key.span);
    similar_asserts::assert_eq!(
        actual: slice(&source, entries[0].key.span),
        expected: "${{ insert }}"
    );
    similar_asserts::assert_eq!(
        actual: slice(&source, entries[1].key.span),
        expected: "${{ insert }}"
    );
}

#[test]
fn plain_expression_values_keep_their_text() {
    let (rendered, codes) = events_with_diagnostics(indoc! {r#"
            if: ${{ a == 'b:c' }}
            key: ${{ x }} tail
            run: ${{ f(a.b, 'c d') }}
            "${{ insert }}": v
        "#});
    similar_asserts::assert_eq!(actual: codes, expected: Vec::<String>::new());
    similar_asserts::assert_eq!(
        actual: rendered,
        expected: [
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
    similar_asserts::assert_eq!(actual: kinds, expected: [YamlSyntaxProblemKind::MappingValueNotAllowed]);
    let entries = &first_root(&stream).as_mapping().unwrap().entries;
    similar_asserts::assert_eq!(actual: entries[0].value.as_scalar().unwrap().value, expected: "${{ a == 'b");
    similar_asserts::assert_eq!(actual: entries[1].value.as_scalar().unwrap().value, expected: "c' }}");
}

#[test]
fn braces_inside_a_flow_sequence_stay_flow_indicators() {
    let (rendered, codes) = events_with_diagnostics("[${{ a }}]");
    similar_asserts::assert_eq!(actual: codes, expected: ["missing-flow-entry-separator"]);
    similar_asserts::assert_eq!(
        actual: rendered,
        expected: [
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
    similar_asserts::assert_eq!(actual: problems.len(), expected: 3);
    similar_asserts::assert_eq!(
        actual: problems[0].kind,
        expected: YamlSyntaxProblemKind::UnexpectedToken {
            found: YamlTokenCategory::FlowEntry
        }
    );
    similar_asserts::assert_eq!(actual: slice(&source, problems[0].span), expected: ",");
    similar_asserts::assert_eq!(
        actual: problems[2].kind,
        expected: YamlSyntaxProblemKind::UndefinedAlias {
            name: "missing".to_owned()
        }
    );
    similar_asserts::assert_eq!(actual: slice(&source, problems[2].span), expected: "*missing");
}

#[test]
fn flow_and_character_problems_carry_the_characters() {
    let (_, _, problems) = parse(indoc! {r#"
        a: ]
        b: [c}
        d: @e
    "#});
    let kinds: Vec<_> = problems.into_iter().map(|problem| problem.kind).collect();
    similar_asserts::assert_eq!(
        actual: kinds,
        expected: [
            YamlSyntaxProblemKind::UnmatchedFlowCollectionEnd { character: ']' },
            YamlSyntaxProblemKind::MismatchedFlowCollectionEnd {
                expected: ']',
                found: '}'
            },
            YamlSyntaxProblemKind::UnexpectedCharacter { character: '@' },
        ]
    );
}

#[test]
fn the_repeated_insert_key_probe_github_ran_keeps_both_insert_keys() {
    let (source, stream, diagnostics) = parse(include_str!(
        "../../../../tests/actionlint-conformance/probes/github/2026-12-08-yaml-expression-syntax/probe-repeated-insert-key.yml"
    ));
    similar_asserts::assert_eq!(actual: diagnostics, expected: Vec::new());
    similar_asserts::assert_eq!(actual: stream.syntax_problems, expected: Vec::new());
    let jobs = mapping_value(first_root(&stream), "jobs");
    let entries = &mapping_value(mapping_value(jobs, "probe"), "env")
        .as_mapping()
        .unwrap()
        .entries;
    let keys_and_values: Vec<(&str, &str, &str)> = entries
        .iter()
        .map(|entry| {
            (
                slice(&source, entry.key.span),
                entry.key.as_scalar().unwrap().value.as_str(),
                entry.value.as_scalar().unwrap().value.as_str(),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: keys_and_values,
        expected: [
            (
                "${{ insert }}",
                "${{ insert }}",
                r#"${{ fromJSON('{"FIRST":"one"}') }}"#
            ),
            (
                "${{ insert }}",
                "${{ insert }}",
                r#"${{ fromJSON('{"SECOND":"two"}') }}"#
            ),
        ]
    );
    assert_ne!(entries[0].key.span, entries[1].key.span);
}
