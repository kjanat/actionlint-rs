use actionlint_workflow_documents::file_dialects::{
    ACTION_MANIFEST_DIALECT, AdditionalYamlDocuments, DialectViolation, FILE_DIALECTS,
    ObservationSource, Support, WORKFLOW_DIALECT, file_dialect,
    github_rejects_the_file_for_a_yaml_syntax_problem,
};
use actionlint_workflow_documents::lowering::{
    ExpectedShape, FoundShape, GithubAcceptance, InsertedCollection, LooseMappingDefinition,
    LoweringProblem, LoweringProblemKind, recognised_keys,
};
use actionlint_workflow_documents::model::{DocumentKind, MappingPosition};
use actionlint_workflow_documents::template_tree::KeyComparison;
use actionlint_yaml_syntax::GithubYamlVerdict;
use indoc::indoc;

use crate::common::{Fixture, problem_texts, workflow_without_problems};

#[test]
fn the_dialect_table_records_what_each_document_kind_accepts() {
    similar_asserts::assert_eq!(actual: FILE_DIALECTS, expected: [WORKFLOW_DIALECT, ACTION_MANIFEST_DIALECT]);
    similar_asserts::assert_eq!(actual: file_dialect(DocumentKind::Workflow), expected: &WORKFLOW_DIALECT);
    similar_asserts::assert_eq!(
        actual: file_dialect(DocumentKind::ActionManifest),
        expected: &ACTION_MANIFEST_DIALECT
    );
    similar_asserts::assert_eq!(
        actual: WORKFLOW_DIALECT.anchors_and_aliases.value,
        expected: Support::Supported
    );
    similar_asserts::assert_eq!(
        actual: ACTION_MANIFEST_DIALECT.anchors_and_aliases.value,
        expected: Support::Unsupported
    );
    similar_asserts::assert_eq!(
        actual: ACTION_MANIFEST_DIALECT.anchors_and_aliases.runner_version,
        expected: "2.338.0"
    );
    similar_asserts::assert_eq!(
        actual: ACTION_MANIFEST_DIALECT.anchors_and_aliases.source,
        expected: ObservationSource::RunnerOutput
    );
    similar_asserts::assert_eq!(
        actual: WORKFLOW_DIALECT.additional_yaml_documents.value,
        expected: AdditionalYamlDocuments::IgnoredAfterTheFirst
    );
    similar_asserts::assert_eq!(
        actual: WORKFLOW_DIALECT.additional_yaml_documents.source,
        expected: ObservationSource::MeasuredOnGithub
    );
    similar_asserts::assert_eq!(
        actual: ACTION_MANIFEST_DIALECT.additional_yaml_documents.value,
        expected: AdditionalYamlDocuments::RejectTheFile
    );
    assert!(matches!(
        ACTION_MANIFEST_DIALECT.additional_yaml_documents.source,
        ObservationSource::RunnerSource {
            file: "src/Sdk/WorkflowParser/Conversion/YamlObjectReader.cs",
            line: 176
        }
    ));
    for dialect in FILE_DIALECTS {
        similar_asserts::assert_eq!(actual: dialect.merge_keys.value, expected: Support::Unsupported);
        similar_asserts::assert_eq!(
            actual: dialect.expression_in_keys.value,
            expected: Support::WhereExpressionsAreAllowed
        );
        similar_asserts::assert_eq!(actual: dialect.key_case.value.property_names, expected: KeyComparison::Exact);
        similar_asserts::assert_eq!(
            actual: dialect.key_case.value.duplicate_detection,
            expected: KeyComparison::AsciiCaseInsensitive
        );
        similar_asserts::assert_eq!(
            actual: dialect.key_case.value.action_input_metadata,
            expected: KeyComparison::AsciiCaseInsensitive
        );
        assert!(matches!(
            dialect.key_case.source,
            ObservationSource::RunnerSource { line: 72, .. }
        ));
        assert!(matches!(
            dialect.merge_keys.source,
            ObservationSource::GoImplementation { line: 448, .. }
        ));
    }
}

/// The workflow service reads a workflow file, and the runner's YamlDotNet reads an action
/// manifest.
#[test]
fn github_rejects_a_file_by_the_verdict_of_its_yaml_syntax_problem_and_its_document_kind() {
    let expectations = [
        (GithubYamlVerdict::RejectsTheFile, true, true),
        (
            GithubYamlVerdict::RunnerRejectsAndWorkflowServiceAccepts,
            false,
            true,
        ),
        (
            GithubYamlVerdict::AcceptsAgainstTheYamlSpecification,
            false,
            false,
        ),
        (
            GithubYamlVerdict::AcceptsLikeTheYamlSpecification,
            false,
            false,
        ),
    ];
    for (verdict, rejects_a_workflow, rejects_an_action_manifest) in expectations {
        similar_asserts::assert_eq!(
            actual: github_rejects_the_file_for_a_yaml_syntax_problem(
                verdict,
                DocumentKind::Workflow
            ),
            expected: rejects_a_workflow,
            "{verdict:?} in a workflow"
        );
        similar_asserts::assert_eq!(
            actual: github_rejects_the_file_for_a_yaml_syntax_problem(
                verdict,
                DocumentKind::ActionManifest
            ),
            expected: rejects_an_action_manifest,
            "{verdict:?} in an action manifest"
        );
    }
}

#[test]
fn workflows_accept_anchors_and_aliases() {
    let (_, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              first: &job
                runs-on: ubuntu-latest
                steps:
                  - run: echo hi
              second: *job
        "#});
    similar_asserts::assert_eq!(actual: workflow.jobs.unwrap().jobs.len(), expected: 2);
}

#[test]
fn a_lowering_problem_below_an_alias_is_reported_at_the_anchored_node() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              first: &job
                runs-on: ubuntu-latest
                timeout-minutes: soon
              second: *job
        "#});
    let lowered = fixture.workflow();
    let soon_is_no_number = LoweringProblemKind::WrongValueShape {
        expected: &[ExpectedShape::Number],
        found: FoundShape::String,
    };
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [("soon", soon_is_no_number.clone()), ("soon", soon_is_no_number)]
    );
}

#[test]
fn action_manifests_reject_anchors_and_aliases() {
    let fixture = Fixture::new(indoc! {r#"
            name: anchored
            runs:
              using: composite
              steps:
                - &step
                  run: echo hi
                  shell: bash
                - *step
        "#});
    let lowered = fixture.manifest();
    let violation = |violation| LoweringProblemKind::DialectViolation {
        violation,
        document: DocumentKind::ActionManifest,
    };
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            ("&step", violation(DialectViolation::AnchorNotSupported)),
            ("*step", violation(DialectViolation::AliasNotSupported)),
        ]
    );
}

#[test]
fn merge_keys_are_a_dialect_violation_in_both_document_kinds() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            env:
              <<: {A: b}
              '<<': quoted
            jobs: {}
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "<<",
            LoweringProblemKind::DialectViolation {
                violation: DialectViolation::MergeKeyNotSupported,
                document: DocumentKind::Workflow,
            }
        )]
    );
    let fixture = Fixture::new(indoc! {r#"
        <<: {name: x}
        runs: {using: node20, main: a.js}
    "#});
    let lowered = fixture.manifest();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "<<",
            LoweringProblemKind::DialectViolation {
                violation: DialectViolation::MergeKeyNotSupported,
                document: DocumentKind::ActionManifest,
            }
        )]
    );
}

#[test]
fn workflow_property_names_are_case_sensitive_and_duplicates_ignore_case() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              build:
                Runs-On: ubuntu-latest
                runs-on: ubuntu-latest
                env:
                  PATH_ONE: a
                  path_one: b
                steps:
                  - run: echo hi
        "#});
    let lowered = fixture.workflow();
    let span_of = |part: &str| {
        let start = fixture.source.text().find(part).unwrap();
        actionlint_source_text::Span::new(
            actionlint_source_text::ByteOffset::from_usize(start).unwrap(),
            actionlint_source_text::ByteOffset::from_usize(start + part.len()).unwrap(),
        )
        .unwrap()
    };
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "Runs-On",
                LoweringProblemKind::UnknownKey {
                    key: "Runs-On".to_owned(),
                    position: MappingPosition::StepRunningJob,
                    valid_keys: recognised_keys(MappingPosition::StepRunningJob),
                    valid_keys_in_the_mapping: vec!["env", "steps"],
                    unknown_keys_in_the_mapping: vec!["Runs-On".to_owned()],
                    acceptance: GithubAcceptance::Rejected,
                }
            ),
            (
                &fixture.source.text()
                    [span_of("Runs-On").start().to_usize()..fixture.source.text().len() - 1],
                LoweringProblemKind::MissingRequiredKey {
                    key: "runs-on",
                    position: MappingPosition::StepRunningJob,
                }
            ),
            (
                "runs-on",
                LoweringProblemKind::DuplicateKey {
                    key: "runs-on".to_owned(),
                    first_occurrence: span_of("Runs-On"),
                }
            ),
            (
                "path_one",
                LoweringProblemKind::DuplicateKey {
                    key: "path_one".to_owned(),
                    first_occurrence: span_of("PATH_ONE"),
                }
            ),
        ]
    );
    let workflow = lowered.value.unwrap();
    similar_asserts::assert_eq!(actual: workflow.unrecognized.unknown_keys.len(), expected: 1);
    similar_asserts::assert_eq!(actual: workflow.unrecognized.unknown_keys[0].key.value, expected: "Runs-On");
}

#[test]
fn action_manifest_input_metadata_ignores_case_and_root_keys_do_not() {
    let fixture = Fixture::new(indoc! {r#"
            NAME: ignored
            inputs:
              token:
                Default: abc
                DEPRECATIONMESSAGE: use another
            runs:
              using: node20
              main: index.js
        "#});
    let lowered = fixture.manifest();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "NAME",
            LoweringProblemKind::UnknownKey {
                key: "NAME".to_owned(),
                position: MappingPosition::ActionManifestRoot,
                valid_keys: recognised_keys(MappingPosition::ActionManifestRoot),
                valid_keys_in_the_mapping: vec!["inputs", "runs"],
                unknown_keys_in_the_mapping: vec!["NAME".to_owned()],
                acceptance: GithubAcceptance::AcceptedAsAnExtraKey,
            }
        )]
    );
    let manifest = lowered.value.unwrap();
    similar_asserts::assert_eq!(actual: manifest.name, expected: None);
    let input = &manifest.inputs.unwrap().declarations[0];
    similar_asserts::assert_eq!(
        actual: input.default.as_ref().and_then(|value| value.literal()),
        expected: Some(&"abc".to_owned())
    );
    similar_asserts::assert_eq!(
        actual: input.deprecation_message.as_ref().unwrap().value,
        expected: "use another"
    );
}

#[test]
fn a_key_inside_an_inserted_mapping_that_repeats_a_literal_key_is_reported() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            env:
              A: x
              ${{ insert }}:
                a: y
                B: z
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - run: echo hi
        "#});
    let lowered = fixture.workflow();
    let first_occurrence = {
        let start = fixture.source.text().find("A: x").unwrap();
        actionlint_source_text::Span::new(
            actionlint_source_text::ByteOffset::from_usize(start).unwrap(),
            actionlint_source_text::ByteOffset::from_usize(start + 1).unwrap(),
        )
        .unwrap()
    };
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "a",
                LoweringProblemKind::InsertedKeyRepeatsAKey {
                    key: "a".to_owned(),
                    first_occurrence,
                }
            ),
            (
                "a: y\n    B: z",
                LoweringProblemKind::InsertedCollectionNotExpected {
                    collection: InsertedCollection::Mapping,
                    definition: LooseMappingDefinition::WorkflowEnv,
                    document: DocumentKind::Workflow,
                }
            ),
        ]
    );
}

#[test]
fn a_later_yaml_document_is_ignored_in_a_workflow_and_rejects_an_action_manifest() {
    let workflow = indoc! {r#"
        on: push
        jobs:
          check:
            runs-on: ubuntu-latest
            steps:
              - run: echo ok
    "#};
    let manifest = indoc! {r#"
        name: n
        description: d
        runs:
          using: composite
          steps: []
    "#};
    let cases = [
        (workflow.to_owned(), DocumentKind::Workflow),
        (format!("---\n{workflow}"), DocumentKind::Workflow),
        (format!("{workflow}...\n"), DocumentKind::Workflow),
        (
            indoc::formatdoc! {r#"
                {workflow}---
                foo: bar
            "#},
            DocumentKind::Workflow,
        ),
        (
            indoc::formatdoc! {r#"
                {workflow}---
                foo: bar
                ---
                ...
                baz: 1
            "#},
            DocumentKind::Workflow,
        ),
        (
            indoc::formatdoc! {r#"
                {manifest}---
                name: other
            "#},
            DocumentKind::ActionManifest,
        ),
    ];
    let document_after_the_first = |text: &str, handling| {
        (
            text.to_owned(),
            LoweringProblemKind::AdditionalYamlDocument { handling },
        )
    };
    let ignored =
        |text: &str| document_after_the_first(text, AdditionalYamlDocuments::IgnoredAfterTheFirst);
    let rejected =
        |text: &str| document_after_the_first(text, AdditionalYamlDocuments::RejectTheFile);
    similar_asserts::assert_eq!(
        actual: cases
            .iter()
            .map(|(text, document)| {
                let fixture = Fixture::new(text);
                let problems = LoweringProblem::additional_yaml_documents(
                    &fixture.stream,
                    *document,
                )
                .into_iter()
                .map(|problem| (fixture.slice(problem.span).to_owned(), problem.kind))
                .collect::<Vec<_>>();
                (text.as_str(), problems)
            })
            .collect::<Vec<_>>(),
        expected: vec![
            (cases[0].0.as_str(), vec![]),
            (cases[1].0.as_str(), vec![]),
            (cases[2].0.as_str(), vec![]),
            (cases[3].0.as_str(), vec![ignored("---")]),
            (cases[4].0.as_str(), vec![ignored("---"), ignored("---"), ignored("")]),
            (cases[5].0.as_str(), vec![rejected("---")]),
        ]
    );
}

#[test]
fn each_workflow_job_and_step_records_the_aliases_inside_it_with_their_anchored_nodes() {
    let (fixture, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            env:
              A: &value a
              B: *value
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - run: &script echo
                  - run: *script
        "#});
    let alias_and_anchored_node_texts =
        |sites: &[actionlint_workflow_documents::model::AliasUseSite]| {
            sites
                .iter()
                .map(|site| (fixture.slice(site.alias), fixture.slice(site.anchored_node)))
                .collect::<Vec<_>>()
        };
    let job = &workflow.jobs.as_ref().unwrap().jobs[0];
    let steps = crate::common::steps(&workflow);
    similar_asserts::assert_eq!(
        actual: [
            alias_and_anchored_node_texts(&workflow.alias_uses),
            alias_and_anchored_node_texts(&job.alias_uses),
            alias_and_anchored_node_texts(&steps[0].alias_uses),
            alias_and_anchored_node_texts(&steps[1].alias_uses),
        ],
        expected: [
            vec![("*value", "&value a"), ("*script", "&script echo")],
            vec![("*script", "&script echo")],
            vec![],
            vec![("*script", "&script echo")],
        ]
    );
}

#[test]
fn a_lowering_problem_that_only_the_alias_position_causes_is_reported_at_the_alias() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              test:
                runs-on: ubuntu-latest
                steps:
                  - name: &reference example/action
                    run: echo
                  - uses: *reference
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "*reference",
            LoweringProblemKind::InvalidUsesReference {
                reason: actionlint_workflow_documents::model::UnknownUsesReason::MissingRef
            }
        )]
    );
}
