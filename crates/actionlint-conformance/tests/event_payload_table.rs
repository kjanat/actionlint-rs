use actionlint_conformance_testing::source_generators::event_payload_table::EventPayloadTable;
use actionlint_conformance_testing::source_generators::event_payload_table::EventPayloadTableEvent;
use actionlint_conformance_testing::source_generators::event_payload_table::EventPayloadTableObject;
use actionlint_conformance_testing::source_generators::event_payload_table::EventPayloadTableOtherProperties;
use actionlint_conformance_testing::source_generators::event_payload_table::EventPayloadTableProperty;
use actionlint_conformance_testing::source_generators::event_payload_table::EventPayloadTableShape;
use actionlint_conformance_testing::source_generators::event_payload_table::event_payload_table_of_catalogue;
use actionlint_conformance_testing::source_generators::event_payload_table::generate_event_payload_table;
use actionlint_conformance_testing::source_generators::event_payload_table::generated_event_payload_table_path;
use actionlint_conformance_testing::source_generators::event_payload_table::payload_catalogue_path;
use actionlint_conformance_testing::upstream_checkouts::read_pinned_upstream_file;
use serde_json::Value;
use serde_json::json;

use EventPayloadTableOtherProperties::Typed;
use EventPayloadTableOtherProperties::Undocumented;

fn table_of(catalogue: &Value) -> EventPayloadTable {
    event_payload_table_of_catalogue(&catalogue.to_string()).unwrap()
}

fn table_error(catalogue: &str) -> String {
    match event_payload_table_of_catalogue(catalogue) {
        Ok(table) => panic!("{table:?}"),
        Err(error) => error.to_string(),
    }
}

fn property_names<const COUNT: usize>(names: [&str; COUNT]) -> Vec<String> {
    names.into_iter().map(str::to_owned).collect()
}

fn array_of(element_shape_index: usize) -> EventPayloadTableShape {
    EventPayloadTableShape::ArrayOf {
        element_shape_index,
    }
}

fn object_shape(object_index: usize) -> EventPayloadTableShape {
    EventPayloadTableShape::Object { object_index }
}

fn typed(shape_index: usize) -> EventPayloadTableOtherProperties {
    Typed { shape_index }
}

fn object(
    properties: &[(usize, usize)],
    other_properties: EventPayloadTableOtherProperties,
) -> EventPayloadTableObject {
    EventPayloadTableObject {
        properties: properties
            .iter()
            .map(
                |(property_name_index, shape_index)| EventPayloadTableProperty {
                    property_name_index: *property_name_index,
                    shape_index: *shape_index,
                },
            )
            .collect(),
        other_properties,
    }
}

fn event(
    event: &'static str,
    object_index_without_activity_filter: Option<usize>,
    object_index_per_activity: &[(&str, usize)],
) -> EventPayloadTableEvent {
    EventPayloadTableEvent {
        event,
        object_index_without_activity_filter,
        object_index_per_activity: object_index_per_activity
            .iter()
            .map(|(activity, object_index)| ((*activity).to_owned(), *object_index))
            .collect(),
    }
}

#[test]
#[ignore = "mise run test:compatibility checks this recording against the pinned upstream checkouts"]
fn the_checked_in_event_payload_table_matches_the_upstream_payload_catalogue() {
    let catalogue = read_pinned_upstream_file(&payload_catalogue_path())
        .unwrap_or_else(|error| panic!("{error}"));
    let recorded = std::fs::read_to_string(generated_event_payload_table_path()).unwrap();
    similar_asserts::assert_eq!(
        actual: generate_event_payload_table(&catalogue).unwrap(),
        expected: recorded,
        "run `mise run record:event-payloads` and commit crates/actionlint-project-model/src/github_event_payloads/event_payload_table.rs"
    );
}

#[test]
fn projection_types_scalars_unions_arrays_mapped_objects_and_recursion() {
    let catalogue = json!({
        "events": {"push": {"": 0}},
        "nodes": [
            {"kind": "object", "properties": {
                "ref": {"type": 1},
                "size": {"type": 2},
                "forced": {"type": 3},
                "commits": {"type": 4},
                "deleted_only": {"type": 6},
                "nullable": {"type": 7},
                "labels": {"type": 8},
                "mixed": {"type": 9},
                "parent": {"type": 0},
                "unknown_kind": {"type": 10},
                "absent": {"type": 11},
                "Upper": {"type": 1}
            }},
            {"kind": "string"},
            {"kind": "number"},
            {"kind": "boolean"},
            {"kind": "array", "element": 5},
            {"kind": "object", "properties": {"id": {"type": 1}}},
            {"kind": "null"},
            {"kind": "union", "alternatives": [6, 1]},
            {"kind": "object", "mapped": 1},
            {"kind": "intersection", "alternatives": [1, 2]},
            {"kind": "any"},
            {"kind": "absent"}
        ]
    });
    similar_asserts::assert_eq!(
        actual: table_of(&catalogue),
        expected: EventPayloadTable {
            property_names: property_names([
                "Upper",
                "absent",
                "commits",
                "deleted_only",
                "forced",
                "id",
                "labels",
                "mixed",
                "nullable",
                "parent",
                "ref",
                "size",
                "unknown_kind",
            ]),
            payload_shapes: vec![
                EventPayloadTableShape::Any,
                EventPayloadTableShape::Boolean,
                EventPayloadTableShape::Number,
                EventPayloadTableShape::String,
                object_shape(0),
                array_of(6),
                object_shape(1),
                object_shape(2),
            ],
            payload_objects: vec![
                object(
                    &[
                        (1, 0),
                        (2, 5),
                        (3, 0),
                        (4, 1),
                        (6, 7),
                        (7, 0),
                        (8, 3),
                        (9, 0),
                        (10, 3),
                        (11, 2),
                        (12, 0),
                        (0, 3),
                    ],
                    Undocumented,
                ),
                object(&[(5, 3)], Undocumented),
                object(&[], typed(3)),
            ],
            event_payloads: vec![event("push", Some(0), &[])],
        }
    );
}

#[test]
fn defaults_activities_and_special_events_follow_github_behaviour() {
    let catalogue = json!({
        "events": {
            "pull_request": {"opened": 2, "synchronize": 3, "reopened": 4, "closed": 5},
            "project_column": {"created": 6},
            "workflow_run": {"completed": 7, "requested": 7, "in_progress": 7},
            "repository_dispatch": {"sample.collected": 10},
            "installation": {"created": 6}
        },
        "nodes": [
            {"kind": "string"},
            {"kind": "number"},
            {"kind": "object", "properties": {"action": {"type": 0}, "opened_only": {"type": 0}}},
            {"kind": "object", "properties": {"action": {"type": 0}, "synchronize_only": {"type": 1}}},
            {"kind": "object", "properties": {"action": {"type": 0}, "reopened_only": {"type": 0}}},
            {"kind": "object", "properties": {"action": {"type": 0}, "closed_only": {"type": 0}}},
            {"kind": "object", "properties": {"action": {"type": 0}}},
            {"kind": "object", "properties": {"workflow_run": {"type": 8}}},
            {"kind": "object", "properties": {"head_repository": {"type": 9}, "id": {"type": 1}}},
            {"kind": "object", "properties": {"name": {"type": 0}}},
            {"kind": "object", "properties": {"action": {"type": 0}, "branch": {"type": 0}}}
        ]
    });
    let pull_request_activities = [
        ("closed", 2),
        ("opened", 3),
        ("reopened", 4),
        ("synchronize", 5),
    ];
    similar_asserts::assert_eq!(
        actual: table_of(&catalogue),
        expected: EventPayloadTable {
            property_names: property_names([
                "action",
                "branch",
                "client_payload",
                "closed_only",
                "head_repository",
                "homepage",
                "id",
                "name",
                "opened_only",
                "reopened_only",
                "synchronize_only",
                "workflow_run",
            ]),
            payload_shapes: vec![
                EventPayloadTableShape::Any,
                EventPayloadTableShape::Boolean,
                EventPayloadTableShape::Number,
                EventPayloadTableShape::String,
                object_shape(0),
                object_shape(1),
                object_shape(2),
                object_shape(3),
                object_shape(4),
                object_shape(5),
                object_shape(6),
                object_shape(7),
                object_shape(8),
                object_shape(9),
                object_shape(10),
            ],
            payload_objects: vec![
                object(&[(0, 3)], Undocumented),
                object(&[(0, 3), (8, 3), (9, 3), (10, 2)], Undocumented),
                object(&[(0, 3), (3, 3)], Undocumented),
                object(&[(0, 3), (8, 3)], Undocumented),
                object(&[(0, 3), (9, 3)], Undocumented),
                object(&[(0, 3), (10, 2)], Undocumented),
                object(&[(0, 3), (1, 3), (2, 11)], Undocumented),
                object(&[], typed(0)),
                object(&[(11, 13)], Undocumented),
                object(&[(4, 14), (6, 2)], Undocumented),
                object(&[(5, 3), (7, 3)], Undocumented),
            ],
            event_payloads: vec![
                event("project_column", None, &[("created", 0)]),
                event("pull_request", Some(1), &pull_request_activities),
                event("pull_request_target", Some(1), &pull_request_activities),
                event("repository_dispatch", Some(6), &[]),
                event(
                    "workflow_run",
                    Some(8),
                    &[("completed", 8), ("in_progress", 8), ("requested", 8)],
                ),
            ],
        }
    );
}

#[test]
fn unions_combine_objects_arrays_mapped_values_and_scalars() {
    let catalogue = json!({
        "events": {"push": {"": 0}, "fork": {"": 5}},
        "nodes": [
            {"kind": "object", "properties": {
                "objects": {"type": 1},
                "arrays": {"type": 4},
                "scalars": {"type": 7},
                "same": {"type": 8},
                "mapped": {"type": 9}
            }},
            {"kind": "union", "alternatives": [2, 3]},
            {"kind": "object", "properties": {"left": {"type": 5}}},
            {"kind": "object", "properties": {"right": {"type": 6}}, "mapped": 5},
            {"kind": "union", "alternatives": [10, 11]},
            {"kind": "string"},
            {"kind": "number"},
            {"kind": "union", "alternatives": [5, 6]},
            {"kind": "union", "alternatives": [5, 5]},
            {"kind": "union", "alternatives": [12, 13]},
            {"kind": "array", "element": 2},
            {"kind": "array", "element": 3},
            {"kind": "object", "mapped": 5},
            {"kind": "object", "mapped": 6}
        ]
    });
    similar_asserts::assert_eq!(
        actual: table_of(&catalogue),
        expected: EventPayloadTable {
            property_names: property_names([
                "arrays", "left", "mapped", "objects", "right", "same", "scalars",
            ]),
            payload_shapes: vec![
                EventPayloadTableShape::Any,
                EventPayloadTableShape::Boolean,
                EventPayloadTableShape::Number,
                EventPayloadTableShape::String,
                object_shape(0),
                object_shape(1),
                array_of(7),
                object_shape(2),
            ],
            payload_objects: vec![
                object(&[], typed(0)),
                object(&[(0, 6), (2, 4), (3, 7), (5, 3), (6, 0)], Undocumented),
                object(&[(1, 3), (4, 2)], typed(3)),
            ],
            event_payloads: vec![event("fork", Some(0), &[]), event("push", Some(1), &[])],
        }
    );
}

#[test]
fn malformed_catalogues_name_the_place_of_the_defect() {
    let cases: [(&str, &str); 12] = [
        (
            "not json",
            "the payload catalogue holds invalid JSON: expected ident at line 1 column 2",
        ),
        (
            "{}",
            "the payload catalogue has an unexpected shape at nodes",
        ),
        (
            r#"{"nodes": []}"#,
            "the payload catalogue has an unexpected shape at events",
        ),
        (
            r#"{"nodes": [], "events": {"push": 3}}"#,
            "the payload catalogue has an unexpected shape at events push",
        ),
        (
            r#"{"nodes": [], "events": {"push": {"": "x"}}}"#,
            "the payload catalogue has an unexpected shape at events push ",
        ),
        (
            r#"{"nodes": [], "events": {"push": {"": 0}}}"#,
            "the payload catalogue has an unexpected shape at node 0",
        ),
        (
            r#"{"nodes": [{"kind": 1}], "events": {"push": {"": 0}}}"#,
            "the payload catalogue has an unexpected shape at node 0 kind",
        ),
        (
            r#"{"nodes": [{"kind": "array"}], "events": {"push": {"": 0}}}"#,
            "the payload catalogue has an unexpected shape at node 0 element",
        ),
        (
            r#"{"nodes": [{"kind": "union"}], "events": {"push": {"": 0}}}"#,
            "the payload catalogue has an unexpected shape at node 0 alternatives",
        ),
        (
            r#"{"nodes": [{"kind": "union", "alternatives": ["x"]}], "events": {"push": {"": 0}}}"#,
            "the payload catalogue has an unexpected shape at node 0 alternatives",
        ),
        (
            r#"{"nodes": [{"kind": "object", "properties": {"a": {}}}], "events": {"push": {"": 0}}}"#,
            "the payload catalogue has an unexpected shape at node 0 property a",
        ),
        (
            r#"{"nodes": [{"kind": "object", "mapped": "x"}], "events": {"push": {"": 0}}}"#,
            "the payload catalogue has an unexpected shape at node 0 mapped",
        ),
    ];
    for (catalogue, expected) in cases {
        similar_asserts::assert_eq!(
            actual: table_error(catalogue),
            expected: expected,
            "{catalogue}"
        );
    }
}

#[test]
fn a_table_past_the_sixteen_bit_indices_is_refused() {
    let properties: serde_json::Map<String, Value> = (0..=usize::from(u16::MAX) + 1)
        .map(|index| (format!("p{index}"), json!({"type": 1})))
        .collect();
    let catalogue = json!({
        "events": {"push": {"": 0}},
        "nodes": [{"kind": "object", "properties": properties}, {"kind": "string"}]
    });
    similar_asserts::assert_eq!(
        actual: table_error(&catalogue.to_string()),
        expected: "the property name table needs 65537 entries and holds at most 65536"
    );
}
