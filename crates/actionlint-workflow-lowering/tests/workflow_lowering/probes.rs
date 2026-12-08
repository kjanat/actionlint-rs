use actionlint_workflow_model::{RawValueKind, Templated, TemplatedMappingEntry};

use crate::common::{Fixture, first_job, literal, step_running};

const QUOTED_EXPRESSION_IN_FLOW_SEQUENCE: &str = include_str!(
    "../../../actionlint-conformance-testing/probes/github/2026-12-08-yaml-expression-syntax/probe-flow-sequence-quoted-expression.yml"
);
const REPEATED_INSERT_KEY: &str = include_str!(
    "../../../actionlint-conformance-testing/probes/github/2026-12-08-yaml-expression-syntax/probe-repeated-insert-key.yml"
);
const UNQUOTED_EXPRESSION_IN_FLOW_SEQUENCE: &str = include_str!(
    "../../../actionlint-conformance-testing/probes/github/2026-12-08-yaml-expression-syntax/probe-flow-sequence-unquoted-expression.yml"
);
const COLON_SPACE_IN_EXPRESSION_STRING: &str = include_str!(
    "../../../actionlint-conformance-testing/probes/github/2026-12-08-yaml-expression-syntax/probe-plain-scalar-colon-space-in-expression-string.yml"
);

fn yaml_errors(text: &str) -> usize {
    let source = actionlint_source_text::SourceText::new(
        actionlint_source_text::SourceId::new(1),
        "p",
        text,
    )
    .unwrap();
    actionlint_yaml_syntax::parse_yaml(&source)
        .diagnostics
        .len()
}

#[test]
fn the_probes_github_ran_lower_without_problems() {
    for text in [QUOTED_EXPRESSION_IN_FLOW_SEQUENCE, REPEATED_INSERT_KEY] {
        assert_eq!(yaml_errors(text), 0);
        let fixture = Fixture::new(text);
        let lowered = fixture.workflow();
        assert!(lowered.problems.is_empty(), "{:?}", lowered.problems);
        assert!(lowered.value.is_some());
    }
}

#[test]
fn the_quoted_flow_sequence_probe_keeps_its_expression_axis_value() {
    let fixture = Fixture::new(QUOTED_EXPRESSION_IN_FLOW_SEQUENCE);
    let workflow = fixture.workflow().value.unwrap();
    let strategy = literal(first_job(&workflow).strategy.as_ref().unwrap());
    let matrix = literal(strategy.matrix.as_ref().unwrap());
    let TemplatedMappingEntry::Named { value, .. } = &matrix.axes[0] else {
        panic!()
    };
    assert!(matches!(
        literal(value)[0].kind,
        RawValueKind::SingleExpression(_)
    ));
}

#[test]
fn the_repeated_insert_key_probe_keeps_both_inserts() {
    let fixture = Fixture::new(REPEATED_INSERT_KEY);
    let workflow = fixture.workflow().value.unwrap();
    let environment = step_running(first_job(&workflow))
        .environment_variables
        .as_ref()
        .unwrap();
    let Templated::Literal(environment) = environment else {
        panic!()
    };
    let inserted: Vec<_> = environment
        .value
        .entries
        .iter()
        .map(|entry| match entry {
            TemplatedMappingEntry::Inserted { directive_span, .. } => {
                fixture.slice(*directive_span)
            }
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(inserted, ["${{ insert }}", "${{ insert }}"]);
}

#[test]
fn the_probes_github_rejected_fail_in_the_yaml_parser() {
    for text in [
        UNQUOTED_EXPRESSION_IN_FLOW_SEQUENCE,
        COLON_SPACE_IN_EXPRESSION_STRING,
    ] {
        assert!(yaml_errors(text) > 0);
        Fixture::new(text).workflow();
    }
}
