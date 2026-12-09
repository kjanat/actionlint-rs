use actionlint_template_tree::KeyComparison;
use actionlint_workflow_lowering::{
    ACTION_MANIFEST_DIALECT, AdditionalYamlDocuments, DialectViolation, DocumentKind, Evidence,
    FILE_DIALECTS, GithubAcceptance, InsertedCollection, LooseMappingDefinition,
    LoweringProblemKind, Support, WORKFLOW_DIALECT, file_dialect, recognised_keys,
};
use actionlint_workflow_model::MappingPosition;
use indoc::indoc;

use crate::common::{Fixture, problem_texts, workflow_without_problems};

#[test]
fn the_dialect_table_records_what_each_document_kind_accepts() {
    assert_eq!(FILE_DIALECTS, [WORKFLOW_DIALECT, ACTION_MANIFEST_DIALECT]);
    assert_eq!(file_dialect(DocumentKind::Workflow), &WORKFLOW_DIALECT);
    assert_eq!(
        file_dialect(DocumentKind::ActionManifest),
        &ACTION_MANIFEST_DIALECT
    );
    assert_eq!(
        WORKFLOW_DIALECT.anchors_and_aliases.value,
        Support::Supported
    );
    assert_eq!(
        ACTION_MANIFEST_DIALECT.anchors_and_aliases.value,
        Support::Unsupported
    );
    assert_eq!(
        ACTION_MANIFEST_DIALECT.anchors_and_aliases.runner_version,
        "2.338.0"
    );
    assert_eq!(
        ACTION_MANIFEST_DIALECT.anchors_and_aliases.evidence,
        Evidence::RunnerOutput
    );
    assert_eq!(
        WORKFLOW_DIALECT.additional_yaml_documents.value,
        AdditionalYamlDocuments::IgnoredAfterTheFirst
    );
    assert_eq!(
        WORKFLOW_DIALECT.additional_yaml_documents.evidence,
        Evidence::GithubRun {
            run_id: 48116403953
        }
    );
    assert_eq!(
        ACTION_MANIFEST_DIALECT.additional_yaml_documents.value,
        AdditionalYamlDocuments::RejectTheFile
    );
    assert!(matches!(
        ACTION_MANIFEST_DIALECT.additional_yaml_documents.evidence,
        Evidence::RunnerSource {
            file: "src/Sdk/WorkflowParser/Conversion/YamlObjectReader.cs",
            line: 176
        }
    ));
    for dialect in FILE_DIALECTS {
        assert_eq!(dialect.merge_keys.value, Support::Unsupported);
        assert_eq!(
            dialect.expression_in_keys.value,
            Support::WhereExpressionsAreAllowed
        );
        assert_eq!(dialect.key_case.value.property_names, KeyComparison::Exact);
        assert_eq!(
            dialect.key_case.value.duplicate_detection,
            KeyComparison::AsciiCaseInsensitive
        );
        assert_eq!(
            dialect.key_case.value.action_input_metadata,
            KeyComparison::AsciiCaseInsensitive
        );
        assert!(matches!(
            dialect.key_case.evidence,
            Evidence::RunnerSource { line: 72, .. }
        ));
        assert!(matches!(
            dialect.merge_keys.evidence,
            Evidence::GoImplementation { line: 448, .. }
        ));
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
    assert_eq!(workflow.jobs.unwrap().jobs.len(), 2);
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
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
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
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [(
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
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [(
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
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
            (
                "Runs-On",
                LoweringProblemKind::UnknownKey {
                    key: "Runs-On".to_owned(),
                    position: MappingPosition::StepRunningJob,
                    valid_keys: recognised_keys(MappingPosition::StepRunningJob),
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
    assert_eq!(workflow.unrecognized.unknown_keys.len(), 1);
    assert_eq!(workflow.unrecognized.unknown_keys[0].key.value, "Runs-On");
}

#[test]
fn action_manifest_input_metadata_ignores_case_and_root_keys_do_not() {
    let fixture = Fixture::new(indoc! {r#"
            Name: ignored
            inputs:
              token:
                Default: abc
                DEPRECATIONMESSAGE: use another
            runs:
              using: node20
              main: index.js
        "#});
    let lowered = fixture.manifest();
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [(
            "Name",
            LoweringProblemKind::UnknownKey {
                key: "Name".to_owned(),
                position: MappingPosition::ActionManifestRoot,
                valid_keys: recognised_keys(MappingPosition::ActionManifestRoot),
                acceptance: GithubAcceptance::Ignored,
            }
        )]
    );
    let manifest = lowered.value.unwrap();
    assert_eq!(manifest.name, None);
    let input = &manifest.inputs.unwrap().declarations[0];
    assert_eq!(
        input.default.as_ref().and_then(|value| value.literal()),
        Some(&"abc".to_owned())
    );
    assert_eq!(
        input.deprecation_message.as_ref().unwrap().value,
        "use another"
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
    assert_eq!(
        problem_texts(&fixture, &lowered),
        [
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
