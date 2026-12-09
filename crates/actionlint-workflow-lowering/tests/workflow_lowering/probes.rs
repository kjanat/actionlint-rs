use actionlint_workflow_lowering::{GithubAcceptance, LoweringProblemKind};
use actionlint_workflow_model::{
    RawValueKind, StepExecution, Templated, TemplatedMappingEntry, UsesReference,
};

use crate::common::{Fixture, first_job, literal, step_running, steps};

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
const UNKNOWN_KEY_UNDER_PUSH: &str = include_str!(
    "../../../actionlint-conformance-testing/probes/github/2026-12-08-event-keys-and-cache-mode/probe-unknown-key-under-push.yml"
);
const UNKNOWN_KEY_UNDER_WORKFLOW_DISPATCH: &str = include_str!(
    "../../../actionlint-conformance-testing/probes/github/2026-12-08-event-keys-and-cache-mode/probe-unknown-key-under-workflow-dispatch.yml"
);
const NULL_WORKFLOW_DISPATCH_INPUTS: &str = include_str!(
    "../../../actionlint-conformance-testing/probes/github/2026-12-08-event-keys-and-cache-mode/probe-null-workflow-dispatch-inputs.yml"
);
const CACHE_MODE_AT_WORKFLOW_ROOT: &str = include_str!(
    "../../../actionlint-conformance-testing/probes/github/2026-12-08-event-keys-and-cache-mode/probe-cache-mode-at-workflow-root.yml"
);
const CACHE_MODE_IN_JOB: &str = include_str!(
    "../../../actionlint-conformance-testing/probes/github/2026-12-08-event-keys-and-cache-mode/probe-cache-mode-in-job.yml"
);
const UNKNOWN_KEY_AT_WORKFLOW_ROOT: &str = include_str!(
    "../../../actionlint-conformance-testing/probes/github/2026-12-08-yaml-service-parser/probe-unknown-key-at-workflow-root.yml"
);
const USES_WITH_SPACES: &str = include_str!(
    "../../../actionlint-conformance-testing/probes/github/2026-12-08-event-keys-and-cache-mode/probe-uses-with-spaces.yml"
);

fn yaml_errors(text: &str) -> usize {
    let source = actionlint_source_text::SourceText::new(
        actionlint_source_text::SourceId::new(1),
        "p",
        text,
    )
    .unwrap();
    actionlint_yaml_syntax::parse_yaml(&source)
        .syntax_problems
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
            other @ TemplatedMappingEntry::Named { .. }
            | other @ TemplatedMappingEntry::ComputedName { .. } => panic!("{other:?}"),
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

#[test]
fn the_event_key_and_cache_mode_probes_github_ran_lower_without_problems() {
    for text in [
        NULL_WORKFLOW_DISPATCH_INPUTS,
        CACHE_MODE_AT_WORKFLOW_ROOT,
        CACHE_MODE_IN_JOB,
    ] {
        assert_eq!(yaml_errors(text), 0);
        let lowered = Fixture::new(text).workflow();
        assert!(lowered.problems.is_empty(), "{:?}", lowered.problems);
        assert!(lowered.value.is_some());
    }
}

#[test]
fn the_unknown_event_key_probes_github_ran_report_a_key_github_ignores() {
    for text in [UNKNOWN_KEY_UNDER_PUSH, UNKNOWN_KEY_UNDER_WORKFLOW_DISPATCH] {
        assert_eq!(yaml_errors(text), 0);
        let lowered = Fixture::new(text).workflow();
        let [problem] = lowered.problems.as_slice() else {
            panic!("{:?}", lowered.problems)
        };
        let LoweringProblemKind::UnknownKey {
            key, acceptance, ..
        } = &problem.kind
        else {
            panic!("{:?}", problem.kind)
        };
        assert_eq!(key, "unknown-probe-key");
        assert_eq!(*acceptance, GithubAcceptance::Ignored);
    }
}

#[test]
fn the_unknown_root_key_probe_github_rejected_reports_a_key_github_rejects() {
    assert_eq!(yaml_errors(UNKNOWN_KEY_AT_WORKFLOW_ROOT), 0);
    let lowered = Fixture::new(UNKNOWN_KEY_AT_WORKFLOW_ROOT).workflow();
    let [problem] = lowered.problems.as_slice() else {
        panic!("{:?}", lowered.problems)
    };
    let LoweringProblemKind::UnknownKey {
        key, acceptance, ..
    } = &problem.kind
    else {
        panic!("{:?}", problem.kind)
    };
    assert_eq!(key, "unknown-probe-root-key");
    assert_eq!(*acceptance, GithubAcceptance::Rejected);
}

#[test]
fn the_uses_with_spaces_probe_github_loaded_lowers_to_an_unresolvable_repository() {
    assert_eq!(yaml_errors(USES_WITH_SPACES), 0);
    let fixture = Fixture::new(USES_WITH_SPACES);
    let lowered = fixture.workflow();
    assert!(lowered.problems.is_empty(), "{:?}", lowered.problems);
    let workflow = lowered.value.unwrap();
    let StepExecution::UsesAction(uses_step) = &steps(&workflow)[0].execution else {
        panic!()
    };
    assert!(matches!(
        uses_step.uses.as_ref().unwrap().reference,
        UsesReference::UnresolvableRepository(_)
    ));
}
