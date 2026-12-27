use std::sync::Arc;

use crate::lowering::GithubAcceptance;
use crate::lowering::LoweringProblemKind;
use crate::model::ActionHost;
use crate::model::MappingPosition;
use crate::model::RawValueKind;
use crate::model::RepositoryReferenceDefect;
use crate::model::StepExecution;
use crate::model::Templated;
use crate::model::TemplatedMappingEntry;
use crate::model::UnresolvableRepositoryReference;
use crate::model::UsesReference;
use crate::model::recognised_keys;

use crate::lowering::tests::common::Fixture;
use crate::lowering::tests::common::first_job;
use crate::lowering::tests::common::literal;
use crate::lowering::tests::common::problem_texts;
use crate::lowering::tests::common::step_running;
use crate::lowering::tests::common::steps;

const QUOTED_EXPRESSION_IN_FLOW_SEQUENCE: &str = include_str!(
    "../../../../../tests/actionlint-conformance/probes/github/2026-12-08-yaml-expression-syntax/probe-flow-sequence-quoted-expression.yml"
);
const REPEATED_INSERT_KEY: &str = include_str!(
    "../../../../../tests/actionlint-conformance/probes/github/2026-12-08-yaml-expression-syntax/probe-repeated-insert-key.yml"
);
const UNKNOWN_KEY_UNDER_PUSH: &str = include_str!(
    "../../../../../tests/actionlint-conformance/probes/github/2026-12-08-event-keys-and-cache-mode/probe-unknown-key-under-push.yml"
);
const UNKNOWN_KEY_UNDER_WORKFLOW_DISPATCH: &str = include_str!(
    "../../../../../tests/actionlint-conformance/probes/github/2026-12-08-event-keys-and-cache-mode/probe-unknown-key-under-workflow-dispatch.yml"
);
const NULL_WORKFLOW_DISPATCH_INPUTS: &str = include_str!(
    "../../../../../tests/actionlint-conformance/probes/github/2026-12-08-event-keys-and-cache-mode/probe-null-workflow-dispatch-inputs.yml"
);
const CACHE_MODE_AT_WORKFLOW_ROOT: &str = include_str!(
    "../../../../../tests/actionlint-conformance/probes/github/2026-12-08-event-keys-and-cache-mode/probe-cache-mode-at-workflow-root.yml"
);
const CACHE_MODE_IN_JOB: &str = include_str!(
    "../../../../../tests/actionlint-conformance/probes/github/2026-12-08-event-keys-and-cache-mode/probe-cache-mode-in-job.yml"
);
const UNKNOWN_KEY_AT_WORKFLOW_ROOT: &str = include_str!(
    "../../../../../tests/actionlint-conformance/probes/github/2026-12-08-yaml-service-parser/probe-unknown-key-at-workflow-root.yml"
);
const USES_WITH_SPACES: &str = include_str!(
    "../../../../../tests/actionlint-conformance/probes/github/2026-12-08-event-keys-and-cache-mode/probe-uses-with-spaces.yml"
);

#[test]
fn the_probes_github_ran_lower_without_problems() {
    for text in [QUOTED_EXPRESSION_IN_FLOW_SEQUENCE, REPEATED_INSERT_KEY] {
        let fixture = Fixture::new(text);
        let lowered = fixture.workflow();
        similar_asserts::assert_eq!(actual: problem_texts(&fixture, &lowered), expected: []);
        lowered.value.unwrap();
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
    similar_asserts::assert_eq!(actual: inserted, expected: ["${{ insert }}", "${{ insert }}"]);
}

#[test]
fn the_event_key_and_cache_mode_probes_github_ran_lower_without_problems() {
    for text in [
        NULL_WORKFLOW_DISPATCH_INPUTS,
        CACHE_MODE_AT_WORKFLOW_ROOT,
        CACHE_MODE_IN_JOB,
    ] {
        let fixture = Fixture::new(text);
        let lowered = fixture.workflow();
        similar_asserts::assert_eq!(actual: problem_texts(&fixture, &lowered), expected: []);
        lowered.value.unwrap();
    }
}

#[test]
fn the_unknown_event_key_probes_github_ran_report_a_key_github_ignores() {
    for (text, position, valid_keys_in_the_mapping) in [
        (
            UNKNOWN_KEY_UNDER_PUSH,
            MappingPosition::EventConfiguration,
            vec!["branches"],
        ),
        (
            UNKNOWN_KEY_UNDER_WORKFLOW_DISPATCH,
            MappingPosition::WorkflowDispatchTrigger,
            Vec::new(),
        ),
    ] {
        let fixture = Fixture::new(text);
        let lowered = fixture.workflow();
        similar_asserts::assert_eq!(
            actual: problem_texts(&fixture, &lowered),
            expected: [(
                "unknown-probe-key",
                LoweringProblemKind::UnknownKey {
                    key: "unknown-probe-key".to_owned(),
                    position,
                    valid_keys: recognised_keys(position),
                    valid_keys_in_the_mapping,
                    unknown_keys_in_the_mapping: Arc::from(["unknown-probe-key".to_owned()]),
                    acceptance: GithubAcceptance::Ignored,
                }
            )]
        );
    }
}

#[test]
fn the_unknown_root_key_probe_github_rejected_reports_a_key_github_rejects() {
    let fixture = Fixture::new(UNKNOWN_KEY_AT_WORKFLOW_ROOT);
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "unknown-probe-root-key",
            LoweringProblemKind::UnknownKey {
                key: "unknown-probe-root-key".to_owned(),
                position: MappingPosition::WorkflowRoot,
                valid_keys: recognised_keys(MappingPosition::WorkflowRoot),
                valid_keys_in_the_mapping: vec!["name", "on", "permissions", "jobs"],
                unknown_keys_in_the_mapping: Arc::from(["unknown-probe-root-key".to_owned()]),
                acceptance: GithubAcceptance::Rejected,
            }
        )]
    );
}

#[test]
fn the_uses_with_spaces_probe_github_loaded_lowers_to_an_unresolvable_repository() {
    let fixture = Fixture::new(USES_WITH_SPACES);
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(actual: problem_texts(&fixture, &lowered), expected: []);
    let workflow = lowered.value.unwrap();
    let StepExecution::UsesAction(uses_step) = &steps(&workflow)[0].execution else {
        panic!()
    };
    similar_asserts::assert_eq!(
        actual: &uses_step.uses.as_ref().unwrap().reference,
        expected: &UsesReference::UnresolvableRepository(UnresolvableRepositoryReference {
            host: ActionHost::DefaultHost,
            path: "org with space/repo with space".to_owned(),
            git_ref: Some("v2".to_owned()),
            defect: RepositoryReferenceDefect::CharacterNotAllowedInRepositoryPath {
                character: ' '
            },
        })
    );
}
