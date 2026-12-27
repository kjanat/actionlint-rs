use crate::lowering::ExpectedShape;
use crate::lowering::ExpressionUsage;
use crate::lowering::FoundShape;
use crate::lowering::LoweringProblemKind;
use crate::lowering::ValueDomain;
use crate::model::CacheMode;
use crate::model::Concurrency;
use crate::model::MappingPosition;
use crate::model::PermissionGrant;
use crate::model::Templated;
use crate::model::TemplatedMappingEntry;
use indoc::indoc;

use crate::lowering::tests::common::Fixture;
use crate::lowering::tests::common::problem_texts;
use crate::lowering::tests::common::single_expression;
use crate::lowering::tests::common::text;
use crate::lowering::tests::common::workflow_without_problems;

#[test]
fn lowering_reads_every_workflow_root_key() {
    let (fixture, workflow) = workflow_without_problems(indoc! {r#"
            name: CI
            description: Builds everything
            run-name: Build ${{ github.ref_name }}
            on: push
            defaults:
              run:
                shell: bash
            env:
              MODE: release
            permissions: read-all
            concurrency: ci-${{ github.ref }}
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: make
        "#});
    similar_asserts::assert_eq!(actual: workflow.name.as_ref().unwrap().value, expected: "CI");
    similar_asserts::assert_eq!(
        actual: workflow.description.as_ref().unwrap().value,
        expected: "Builds everything"
    );
    let Some(Templated::Interpolated(run_name)) = &workflow.run_name else {
        panic!("{:?}", workflow.run_name)
    };
    similar_asserts::assert_eq!(actual: fixture.slice(run_name.span), expected: "Build ${{ github.ref_name }}");
    let defaults = workflow.defaults.as_ref().unwrap();
    let run = defaults.run.as_ref().unwrap().literal().unwrap();
    similar_asserts::assert_eq!(actual: text(run.shell.as_ref().unwrap()), expected: "bash");
    let environment = workflow
        .environment_variables
        .as_ref()
        .unwrap()
        .literal()
        .unwrap();
    let TemplatedMappingEntry::Named { name, value } = &environment.entries[0] else {
        panic!()
    };
    similar_asserts::assert_eq!(actual: (name.value.as_str(), text(value)), expected: ("MODE", "release"));
    similar_asserts::assert_eq!(
        actual: workflow.permissions.as_ref().unwrap().grant,
        expected: PermissionGrant::ReadAll
    );
    let Some(Concurrency::Group(Templated::Interpolated(_))) = &workflow.concurrency else {
        panic!("{:?}", workflow.concurrency)
    };
    similar_asserts::assert_eq!(actual: workflow.jobs.as_ref().unwrap().jobs.len(), expected: 1);
    assert!(workflow.unrecognized.unknown_keys.is_empty());
    similar_asserts::assert_eq!(
        actual: fixture.slice(workflow.span),
        expected: fixture.source.text().trim_end()
    );
}

#[test]
fn a_workflow_needs_a_mapping_with_triggers_and_jobs() {
    let fixture = Fixture::new("- just a list\n");
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(actual: lowered.value, expected: None);
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "- just a list",
            LoweringProblemKind::WrongValueShape {
                expected: &[ExpectedShape::Mapping],
                found: FoundShape::Sequence,
            }
        )]
    );
    let fixture = Fixture::new("name: nothing else\n");
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "name: nothing else",
                LoweringProblemKind::MissingRequiredKey {
                    key: "on",
                    position: MappingPosition::WorkflowRoot,
                }
            ),
            (
                "name: nothing else",
                LoweringProblemKind::MissingRequiredKey {
                    key: "jobs",
                    position: MappingPosition::WorkflowRoot,
                }
            ),
        ]
    );
}

#[test]
fn workflow_root_forbids_expressions_in_names_and_keys() {
    let fixture = Fixture::new(indoc! {r#"
            name: ${{ github.workflow }}
            ${{ insert }}: {}
            ${{ github.event_name }}: x
            on: push
            jobs: {}
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "${{ github.workflow }}",
                LoweringProblemKind::ExpressionNotAllowed {
                    usage: ExpressionUsage::Value
                }
            ),
            (
                "${{ insert }}",
                LoweringProblemKind::ExpressionNotAllowed {
                    usage: ExpressionUsage::InsertDirective
                }
            ),
            (
                "${{ github.event_name }}",
                LoweringProblemKind::ExpressionNotAllowed {
                    usage: ExpressionUsage::MappingKey
                }
            ),
        ]
    );
    let workflow = lowered.value.unwrap();
    similar_asserts::assert_eq!(actual: workflow.name, expected: None);
    assert!(workflow.unrecognized.computed_keys.is_empty());
}

#[test]
fn run_name_keeps_a_single_expression() {
    let (_, workflow) = workflow_without_problems(indoc! {r#"
            run-name: ${{ inputs.title }}
            on: workflow_dispatch
            jobs: {}
        "#});
    similar_asserts::assert_eq!(
        actual: single_expression(workflow.run_name.as_ref().unwrap()).text,
        expected: " inputs.title "
    );
}

#[test]
fn lowering_reads_cache_mode_at_workflow_root_and_in_both_job_kinds() {
    let (_, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            cache-mode: read
            jobs:
              build:
                runs-on: ubuntu-latest
                cache-mode: write-only
                steps:
                  - run: make
              call:
                uses: o/r/.github/workflows/w.yml@v1
                cache-mode: ${{ 'none' }}
              publish:
                runs-on: ubuntu-latest
                cache-mode: write
                steps:
                  - run: make
        "#});
    similar_asserts::assert_eq!(actual: workflow.cache_mode.as_ref().unwrap().value, expected: CacheMode::Read);
    let job_modes: Vec<Option<CacheMode>> = workflow
        .jobs
        .as_ref()
        .unwrap()
        .jobs
        .iter()
        .map(|job| job.cache_mode.as_ref().map(|mode| mode.value))
        .collect();
    similar_asserts::assert_eq!(
        actual: job_modes,
        expected: [
            Some(CacheMode::WriteOnly),
            Some(CacheMode::NoAccess),
            Some(CacheMode::ReadAndWrite),
        ]
    );

    let fixture = Fixture::new(indoc! {r#"
            on: push
            cache-mode: full
            jobs:
              build:
                runs-on: ubuntu-latest
                cache-mode: ${{ inputs.mode }}
                steps:
                  - run: make
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "full",
                LoweringProblemKind::DisallowedValue {
                    domain: ValueDomain::CacheMode,
                    found: "full".to_owned(),
                    allowed: &["none", "read", "write", "write-only"],
                }
            ),
            (
                "${{ inputs.mode }}",
                LoweringProblemKind::ExpressionNotAllowed {
                    usage: ExpressionUsage::Value,
                }
            ),
        ]
    );
}
