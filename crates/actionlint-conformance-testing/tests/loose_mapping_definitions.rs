use actionlint_conformance_testing::GithubTemplateSchema;
use actionlint_conformance_testing::source_generators::loose_mapping_definitions::LooseMappingDocumentKind;
use actionlint_conformance_testing::source_generators::loose_mapping_definitions::LooseMappingTableRow;
use actionlint_conformance_testing::source_generators::loose_mapping_definitions::LooseMappingValueAcceptance;
use actionlint_conformance_testing::source_generators::loose_mapping_definitions::generate_loose_mapping_definitions;
use actionlint_conformance_testing::source_generators::loose_mapping_definitions::generated_loose_mapping_definitions_path;
use actionlint_conformance_testing::source_generators::loose_mapping_definitions::loose_mapping_table_rows;
use indoc::indoc;

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn the_checked_in_loose_mapping_table_matches_the_upstream_schemas() {
    let workflow = GithubTemplateSchema::workflow().unwrap_or_else(|error| panic!("{error:?}"));
    let action_manifest =
        GithubTemplateSchema::action_manifest().unwrap_or_else(|error| panic!("{error:?}"));
    let recorded = std::fs::read_to_string(generated_loose_mapping_definitions_path()).unwrap();
    similar_asserts::assert_eq!(
        actual: generate_loose_mapping_definitions(&workflow, &action_manifest).unwrap(),
        expected: recorded,
        "run `mise run record:loose-mappings` and commit crates/actionlint-workflow-documents/src/lowering/loose_mapping_definitions.rs"
    );
}

fn row(
    document_kind: LooseMappingDocumentKind,
    schema_definition_name: &str,
    generated_variant_name: &str,
    accepts_mapping: bool,
    accepts_sequence: bool,
) -> LooseMappingTableRow {
    LooseMappingTableRow {
        document_kind,
        schema_definition_name: schema_definition_name.to_owned(),
        generated_variant_name: generated_variant_name.to_owned(),
        value_acceptance: LooseMappingValueAcceptance {
            accepts_mapping,
            accepts_sequence,
        },
    }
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
            "scalar": {"one-of": ["string", "boolean", "number"]},
            "outputs": {"mapping": {"loose-key-type": "string", "loose-value-type": "mapping"}}
          }
        }
    "#})
    .unwrap();
    use LooseMappingDocumentKind::ActionManifest;
    use LooseMappingDocumentKind::Workflow;
    similar_asserts::assert_eq!(
        actual: loose_mapping_table_rows(&workflow, &action_manifest),
        expected: Ok(vec![
            row(Workflow, "jobs", "Jobs", true, true),
            row(Workflow, "matrix-filter-item", "MatrixFilterItem", true, true),
            row(Workflow, "step-env", "StepEnv", false, false),
            row(ActionManifest, "outputs", "Outputs", true, false),
            row(ActionManifest, "step-with", "StepWith", false, false),
        ])
    );
}
