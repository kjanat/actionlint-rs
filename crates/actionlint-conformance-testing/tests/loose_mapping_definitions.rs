use actionlint_conformance_testing::GithubTemplateSchema;
use actionlint_conformance_testing::loose_mapping_definitions::{
    generate_loose_mapping_definitions, generated_loose_mapping_definitions_path,
};
use indoc::indoc;

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn the_checked_in_loose_mapping_table_matches_the_upstream_schemas() {
    let (Ok(workflow), Ok(action_manifest)) = (
        GithubTemplateSchema::workflow(),
        GithubTemplateSchema::action_manifest(),
    ) else {
        println!(
            "the upstream schemas are absent, so the checked-in loose mapping table stays unverified"
        );
        return;
    };
    let recorded = std::fs::read_to_string(generated_loose_mapping_definitions_path()).unwrap();
    assert!(
        generate_loose_mapping_definitions(&workflow, &action_manifest).unwrap() == recorded,
        "run `mise run record:loose-mappings` and commit crates/actionlint-workflow-lowering/src/loose_mapping_definitions.rs"
    );
}

#[test]
fn mappings_without_properties_record_whether_their_values_take_a_mapping_or_a_sequence() {
    let workflow = GithubTemplateSchema::from_json_text(indoc! {r#"
        {
          "definitions": {
            "step-env": {"mapping": {"loose-key-type": "string", "loose-value-type": "string"}},
            "matrix-filter-item": {"mapping": {"loose-key-type": "string", "loose-value-type": "any"}},
            "jobs": {"mapping": {"loose-key-type": "string", "loose-value-type": "job"}},
            "job": {"one-of": ["job-mapping", "job-list"]},
            "job-mapping": {"mapping": {"properties": {"name": "string"}}},
            "job-list": {"sequence": {"item-type": "string"}},
            "step": {"mapping": {"properties": {"run": "string"}, "loose-key-type": "string", "loose-value-type": "string"}}
          }
        }
    "#})
    .unwrap();
    let action_manifest = GithubTemplateSchema::from_json_text(indoc! {r#"
        {
          "definitions": {
            "step-with": {"mapping": {"loose-key-type": "string", "loose-value-type": "scalar"}},
            "scalar": {"one-of": ["string", "boolean", "number"]}
          }
        }
    "#})
    .unwrap();
    let table = generate_loose_mapping_definitions(&workflow, &action_manifest).unwrap();
    let table = &table[table.find("pub(crate) static").unwrap()..];
    assert_eq!(
        table,
        indoc! {r#"
            pub(crate) static LOOSE_MAPPING_VALUES: [(
                DocumentKind,
                LooseMappingDefinition,
                LooseMappingValue,
            ); 4] = [
                (
                    DocumentKind::Workflow,
                    LooseMappingDefinition::Jobs,
                    LooseMappingValue {
                        mapping: Accepted,
                        sequence: Accepted,
                    },
                ),
                (
                    DocumentKind::Workflow,
                    LooseMappingDefinition::MatrixFilterItem,
                    LooseMappingValue {
                        mapping: Accepted,
                        sequence: Accepted,
                    },
                ),
                (
                    DocumentKind::Workflow,
                    LooseMappingDefinition::StepEnv,
                    LooseMappingValue {
                        mapping: NotExpected,
                        sequence: NotExpected,
                    },
                ),
                (
                    DocumentKind::ActionManifest,
                    LooseMappingDefinition::StepWith,
                    LooseMappingValue {
                        mapping: NotExpected,
                        sequence: NotExpected,
                    },
                ),
            ];
        "#}
    );
}
