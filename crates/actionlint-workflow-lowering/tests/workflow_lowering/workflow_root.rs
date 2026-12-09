use actionlint_workflow_lowering::{
    ExpectedShape, ExpressionUsage, FoundShape, LoweringProblemKind, ValueDomain,
};
use actionlint_workflow_model::{
    CacheMode, Concurrency, MappingPosition, PermissionGrant, Templated, TemplatedMappingEntry,
};
use indoc::indoc;

use crate::common::{Fixture, problem_texts, single_expression, text, workflow_without_problems};

#[test]
fn every_workflow_root_key_is_lowered() {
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
    assert_eq!(workflow.name.as_ref().unwrap().value, "CI");
    assert_eq!(
        workflow.description.as_ref().unwrap().value,
        "Builds everything"
    );
    let Some(Templated::Interpolated(run_name)) = &workflow.run_name else {
        panic!("{:?}", workflow.run_name)
    };
    assert_eq!(fixture.slice(run_name.span), "Build ${{ github.ref_name }}");
    let defaults = workflow.defaults.as_ref().unwrap();
    let run = defaults.run.as_ref().unwrap().literal().unwrap();
    assert_eq!(text(run.shell.as_ref().unwrap()), "bash");
    let environment = workflow
        .environment_variables
        .as_ref()
        .unwrap()
        .literal()
        .unwrap();
    let TemplatedMappingEntry::Named { name, value } = &environment.entries[0] else {
        panic!()
    };
    assert_eq!((name.value.as_str(), text(value)), ("MODE", "release"));
    assert_eq!(
        workflow.permissions.as_ref().unwrap().grant,
        PermissionGrant::ReadAll
    );
    let Some(Concurrency::Group(Templated::Interpolated(_))) = &workflow.concurrency else {
        panic!("{:?}", workflow.concurrency)
    };
    assert_eq!(workflow.jobs.as_ref().unwrap().jobs.len(), 1);
    assert!(workflow.unrecognized.unknown_keys.is_empty());
    assert_eq!(
        fixture.slice(workflow.span),
        fixture.source.text().trim_end()
    );
}

#[test]
fn a_workflow_needs_a_mapping_with_triggers_and_jobs() {
    let fixture = Fixture::new("- just a list\n");
    let lowered = fixture.workflow();
    assert_eq!(lowered.value, None);
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [(
            "- just a list",
            LoweringProblemKind::WrongValueShape {
                expected: &[ExpectedShape::Mapping],
                found: FoundShape::Sequence,
            }
        )]
    );
    let fixture = Fixture::new("name: nothing else\n");
    let lowered = fixture.workflow();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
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
fn the_workflow_root_forbids_expressions_in_names_and_keys() {
    let fixture = Fixture::new(indoc! {r#"
            name: ${{ github.workflow }}
            ${{ insert }}: {}
            ${{ github.event_name }}: x
            on: push
            jobs: {}
        "#});
    let lowered = fixture.workflow();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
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
    assert_eq!(workflow.name, None);
    assert!(workflow.unrecognized.computed_keys.is_empty());
}

#[test]
fn run_name_keeps_a_single_expression() {
    let (_, workflow) = workflow_without_problems(indoc! {r#"
            run-name: ${{ inputs.title }}
            on: workflow_dispatch
            jobs: {}
        "#});
    assert_eq!(
        single_expression(workflow.run_name.as_ref().unwrap()).text,
        " inputs.title "
    );
}

#[test]
fn cache_mode_is_read_at_the_workflow_root_and_in_both_job_kinds() {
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
    assert_eq!(workflow.cache_mode.as_ref().unwrap().value, CacheMode::Read);
    let job_modes: Vec<Option<CacheMode>> = workflow
        .jobs
        .as_ref()
        .unwrap()
        .jobs
        .iter()
        .map(|job| job.cache_mode.as_ref().map(|mode| mode.value))
        .collect();
    assert_eq!(
        job_modes,
        [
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
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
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
