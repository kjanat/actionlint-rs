use indoc::indoc;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fmt::{self};
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Stdio;

use actionlint_workflow_documents::model::TRIGGER_EVENT_NAMES;
use actionlint_workflow_documents::model::TriggerEvent;
use actionlint_workflow_documents::model::activity_types_of;
use serde_json::Value;

use crate::upstream_checkouts;

pub const GENERATED_EVENT_PAYLOAD_TABLE: &str = "event_payload_table.rs";

pub fn payload_catalogue_path() -> PathBuf {
    upstream_checkouts::actionlint().join("internal/model/contexts/events/payload_catalogue.json")
}

pub fn generated_event_payload_table_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/actionlint-project-model/src/github_event_payloads")
        .join(GENERATED_EVENT_PAYLOAD_TABLE)
}

#[derive(Debug)]
pub enum EventPayloadTableError {
    CatalogueSyntax(serde_json::Error),
    CatalogueShape { location: String },
    TooManyEntries { table: &'static str, count: usize },
    Formatting(String),
}

impl fmt::Display for EventPayloadTableError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CatalogueSyntax(error) => write!(
                formatter,
                "the payload catalogue holds invalid JSON: {error}"
            ),
            Self::CatalogueShape { location } => {
                write!(
                    formatter,
                    "the payload catalogue has an unexpected shape at {location}"
                )
            }
            Self::TooManyEntries { table, count } => {
                write!(
                    formatter,
                    "the {table} table needs {count} entries and holds at most 65536"
                )
            }
            Self::Formatting(reason) => write!(formatter, "rustfmt failed: {reason}"),
        }
    }
}

const ANY: usize = 0;
const BOOLEAN: usize = 1;
const NUMBER: usize = 2;
const STRING: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ProjectedShape {
    Any,
    Boolean,
    Number,
    String,
    ArrayOf(usize),
    Object {
        properties: BTreeMap<String, ProjectedProperty>,
        mapped: Option<usize>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ProjectedProperty {
    spelling: String,
    shape: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Member {
    Absent,
    Present(usize),
}

impl Member {
    fn known(self) -> usize {
        match self {
            Self::Absent => ANY,
            Self::Present(shape) => shape,
        }
    }
}

struct CatalogueNode<'catalogue> {
    kind: &'catalogue str,
    value: &'catalogue Value,
}

struct ShapeInterner {
    shapes: Vec<ProjectedShape>,
    indices: HashMap<ProjectedShape, usize>,
}

impl ShapeInterner {
    fn new() -> Self {
        let mut interner = Self {
            shapes: Vec::new(),
            indices: HashMap::new(),
        };
        for shape in [
            ProjectedShape::Any,
            ProjectedShape::Boolean,
            ProjectedShape::Number,
            ProjectedShape::String,
        ] {
            interner.intern(shape);
        }
        interner
    }

    fn intern(&mut self, shape: ProjectedShape) -> usize {
        if let Some(index) = self.indices.get(&shape) {
            return *index;
        }
        let index = self.shapes.len();
        self.shapes.push(shape.clone());
        self.indices.insert(shape, index);
        index
    }

    fn combine(&mut self, left: Member, right: Member) -> Member {
        let Member::Present(left_shape) = left else {
            return right;
        };
        let Member::Present(right_shape) = right else {
            return left;
        };
        if left_shape == right_shape {
            return left;
        }
        match (
            self.shapes[left_shape].clone(),
            self.shapes[right_shape].clone(),
        ) {
            (
                ProjectedShape::Object {
                    properties: left_properties,
                    mapped: left_mapped,
                },
                ProjectedShape::Object {
                    properties: right_properties,
                    mapped: right_mapped,
                },
            ) => {
                let mapped = self.combine(
                    left_mapped.map_or(Member::Absent, Member::Present),
                    right_mapped.map_or(Member::Absent, Member::Present),
                );
                let mut properties = left_properties;
                for (key, property) in right_properties {
                    let existing = properties
                        .get(&key)
                        .map_or(Member::Absent, |existing| Member::Present(existing.shape));
                    let shape = self
                        .combine(existing, Member::Present(property.shape))
                        .known();
                    properties
                        .entry(key)
                        .and_modify(|existing| existing.shape = shape)
                        .or_insert(ProjectedProperty {
                            spelling: property.spelling,
                            shape,
                        });
                }
                let mapped = match mapped {
                    Member::Absent => None,
                    Member::Present(shape) => Some(shape),
                };
                Member::Present(self.intern(ProjectedShape::Object { properties, mapped }))
            }
            (ProjectedShape::ArrayOf(left_element), ProjectedShape::ArrayOf(right_element)) => {
                let element = self
                    .combine(
                        Member::Present(left_element),
                        Member::Present(right_element),
                    )
                    .known();
                Member::Present(self.intern(ProjectedShape::ArrayOf(element)))
            }
            _ => Member::Present(ANY),
        }
    }

    fn with_property(&mut self, object: usize, spelling: &str, shape: usize) -> usize {
        let ProjectedShape::Object {
            mut properties,
            mapped,
        } = self.shapes[object].clone()
        else {
            return object;
        };
        properties.insert(
            spelling.to_ascii_lowercase(),
            ProjectedProperty {
                spelling: spelling.to_owned(),
                shape,
            },
        );
        self.intern(ProjectedShape::Object { properties, mapped })
    }

    fn ensure_object(&mut self, shape: usize) -> usize {
        match &self.shapes[shape] {
            ProjectedShape::Object { .. } => shape,
            ProjectedShape::Any
            | ProjectedShape::Boolean
            | ProjectedShape::Number
            | ProjectedShape::String
            | ProjectedShape::ArrayOf(_) => self.intern(ProjectedShape::Object {
                properties: BTreeMap::new(),
                mapped: Some(ANY),
            }),
        }
    }

    fn property(&self, object: usize, key: &str) -> Option<usize> {
        match &self.shapes[object] {
            ProjectedShape::Object { properties, .. } => {
                properties.get(key).map(|property| property.shape)
            }
            ProjectedShape::Any
            | ProjectedShape::Boolean
            | ProjectedShape::Number
            | ProjectedShape::String
            | ProjectedShape::ArrayOf(_) => None,
        }
    }
}

struct Projection<'catalogue, 'interner> {
    nodes: &'catalogue [Value],
    interner: &'interner mut ShapeInterner,
    cache: HashMap<usize, usize>,
    active: BTreeSet<usize>,
}

fn shape_error(location: impl Into<String>) -> EventPayloadTableError {
    EventPayloadTableError::CatalogueShape {
        location: location.into(),
    }
}

fn node_index(value: &Value, location: &str) -> Result<usize, EventPayloadTableError> {
    value
        .as_u64()
        .and_then(|index| usize::try_from(index).ok())
        .ok_or_else(|| shape_error(location))
}

impl<'catalogue> Projection<'catalogue, '_> {
    fn node(&self, index: usize) -> Result<CatalogueNode<'catalogue>, EventPayloadTableError> {
        let value = self
            .nodes
            .get(index)
            .ok_or_else(|| shape_error(format!("node {index}")))?;
        let kind = value
            .get("kind")
            .and_then(Value::as_str)
            .ok_or_else(|| shape_error(format!("node {index} kind")))?;
        Ok(CatalogueNode { kind, value })
    }

    fn build(&mut self, index: usize) -> Result<Member, EventPayloadTableError> {
        if let Some(shape) = self.cache.get(&index) {
            return Ok(Member::Present(*shape));
        }
        if self.active.contains(&index) {
            return Ok(Member::Present(ANY));
        }
        let node = self.node(index)?;
        let member = match node.kind {
            "absent" | "null" => return Ok(Member::Absent),
            "string" => Member::Present(STRING),
            "number" => Member::Present(NUMBER),
            "boolean" => Member::Present(BOOLEAN),
            _ => {
                self.active.insert(index);
                let built = self.build_composite(index, &node);
                self.active.remove(&index);
                built?
            }
        };
        let shape = member.known();
        self.cache.insert(index, shape);
        Ok(Member::Present(shape))
    }

    fn build_composite(
        &mut self,
        index: usize,
        node: &CatalogueNode<'catalogue>,
    ) -> Result<Member, EventPayloadTableError> {
        match node.kind {
            "array" => {
                let element = node_index(
                    node.value.get("element").unwrap_or(&Value::Null),
                    &format!("node {index} element"),
                )?;
                let element = self.build(element)?.known();
                Ok(Member::Present(
                    self.interner.intern(ProjectedShape::ArrayOf(element)),
                ))
            }
            "union" | "intersection" => {
                let alternatives = node
                    .value
                    .get("alternatives")
                    .and_then(Value::as_array)
                    .ok_or_else(|| shape_error(format!("node {index} alternatives")))?;
                let mut combined = Member::Absent;
                for alternative in alternatives {
                    let alternative =
                        node_index(alternative, &format!("node {index} alternatives"))?;
                    let built = self.build(alternative)?;
                    combined = self.interner.combine(combined, built);
                }
                Ok(combined)
            }
            "object" => {
                let mut properties = BTreeMap::new();
                if let Some(declared) = node.value.get("properties").and_then(Value::as_object) {
                    let mut names: Vec<&String> = declared.keys().collect();
                    names.sort();
                    for name in names {
                        let location = format!("node {index} property {name}");
                        let property = node_index(
                            declared
                                .get(name)
                                .and_then(|property| property.get("type"))
                                .unwrap_or(&Value::Null),
                            &location,
                        )?;
                        let shape = self.build(property)?.known();
                        properties.insert(
                            name.to_ascii_lowercase(),
                            ProjectedProperty {
                                spelling: name.clone(),
                                shape,
                            },
                        );
                    }
                }
                let mapped = match node.value.get("mapped") {
                    None | Some(Value::Null) => None,
                    Some(mapped) => {
                        let mapped = node_index(mapped, &format!("node {index} mapped"))?;
                        Some(self.build(mapped)?.known())
                    }
                };
                Ok(Member::Present(
                    self.interner
                        .intern(ProjectedShape::Object { properties, mapped }),
                ))
            }
            _ => Ok(Member::Present(ANY)),
        }
    }
}

struct EventEntry {
    event: &'static str,
    without_activity_filter: Option<usize>,
    activities: Vec<(String, usize)>,
}

fn project_variant(
    nodes: &[Value],
    interner: &mut ShapeInterner,
    root: usize,
) -> Result<usize, EventPayloadTableError> {
    let mut projection = Projection {
        nodes,
        interner,
        cache: HashMap::new(),
        active: BTreeSet::new(),
    };
    let shape = projection.build(root)?.known();
    Ok(interner.ensure_object(shape))
}

/// Go adds `head_repository.homepage` to `workflow_run` payloads.
///
/// - [`projection.go`, line 86][homepage]
///
/// [homepage]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/contexts/events/projection.go#L86
fn with_workflow_run_homepage(interner: &mut ShapeInterner, payload: usize) -> usize {
    let Some(run) = interner.property(payload, "workflow_run") else {
        return payload;
    };
    let Some(repository) = interner.property(run, "head_repository") else {
        return payload;
    };
    let repository = interner.with_property(repository, "homepage", STRING);
    let run = interner.with_property(run, "head_repository", repository);
    interner.with_property(payload, "workflow_run", run)
}

/// Without `types`, `pull_request` and `pull_request_target` run for `opened`, `synchronize` and
/// `reopened`, as the Go implementation records.
///
/// - [`webhooks.gen.go`, lines 80 to 82][default-activities]
///
/// [default-activities]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/contexts/events/webhooks.gen.go#L80-L82
fn activities_without_filter(event: TriggerEvent) -> Option<&'static [&'static str]> {
    match event {
        TriggerEvent::PullRequest | TriggerEvent::PullRequestTarget => {
            Some(&["opened", "synchronize", "reopened"])
        }
        TriggerEvent::BranchProtectionRule
        | TriggerEvent::CheckRun
        | TriggerEvent::CheckSuite
        | TriggerEvent::Create
        | TriggerEvent::Delete
        | TriggerEvent::Deployment
        | TriggerEvent::DeploymentStatus
        | TriggerEvent::Discussion
        | TriggerEvent::DiscussionComment
        | TriggerEvent::Fork
        | TriggerEvent::Gollum
        | TriggerEvent::ImageVersion
        | TriggerEvent::IssueComment
        | TriggerEvent::Issues
        | TriggerEvent::Label
        | TriggerEvent::MergeGroup
        | TriggerEvent::Milestone
        | TriggerEvent::PageBuild
        | TriggerEvent::Project
        | TriggerEvent::ProjectCard
        | TriggerEvent::ProjectColumn
        | TriggerEvent::Public
        | TriggerEvent::PullRequestComment
        | TriggerEvent::PullRequestReview
        | TriggerEvent::PullRequestReviewComment
        | TriggerEvent::Push
        | TriggerEvent::RegistryPackage
        | TriggerEvent::Release
        | TriggerEvent::RepositoryDispatch
        | TriggerEvent::Schedule
        | TriggerEvent::Status
        | TriggerEvent::Watch
        | TriggerEvent::WorkflowCall
        | TriggerEvent::WorkflowDispatch
        | TriggerEvent::WorkflowRun => {
            let activities = activity_types_of(event);
            (!activities.is_empty()).then_some(activities)
        }
    }
}

fn event_entries(
    catalogue: &Value,
    interner: &mut ShapeInterner,
) -> Result<Vec<EventEntry>, EventPayloadTableError> {
    let nodes = catalogue
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| shape_error("nodes"))?;
    let events = catalogue
        .get("events")
        .and_then(Value::as_object)
        .ok_or_else(|| shape_error("events"))?;
    let mut entries = Vec::new();
    for (event, name) in TRIGGER_EVENT_NAMES {
        let catalogue_name = match event {
            TriggerEvent::PullRequestTarget => "pull_request",
            TriggerEvent::BranchProtectionRule
            | TriggerEvent::CheckRun
            | TriggerEvent::CheckSuite
            | TriggerEvent::Create
            | TriggerEvent::Delete
            | TriggerEvent::Deployment
            | TriggerEvent::DeploymentStatus
            | TriggerEvent::Discussion
            | TriggerEvent::DiscussionComment
            | TriggerEvent::Fork
            | TriggerEvent::Gollum
            | TriggerEvent::ImageVersion
            | TriggerEvent::IssueComment
            | TriggerEvent::Issues
            | TriggerEvent::Label
            | TriggerEvent::MergeGroup
            | TriggerEvent::Milestone
            | TriggerEvent::PageBuild
            | TriggerEvent::Project
            | TriggerEvent::ProjectCard
            | TriggerEvent::ProjectColumn
            | TriggerEvent::Public
            | TriggerEvent::PullRequest
            | TriggerEvent::PullRequestComment
            | TriggerEvent::PullRequestReview
            | TriggerEvent::PullRequestReviewComment
            | TriggerEvent::Push
            | TriggerEvent::RegistryPackage
            | TriggerEvent::Release
            | TriggerEvent::RepositoryDispatch
            | TriggerEvent::Schedule
            | TriggerEvent::Status
            | TriggerEvent::Watch
            | TriggerEvent::WorkflowCall
            | TriggerEvent::WorkflowDispatch
            | TriggerEvent::WorkflowRun => name,
        };
        let Some(variants) = events.get(catalogue_name) else {
            continue;
        };
        let variants = variants
            .as_object()
            .ok_or_else(|| shape_error(format!("events {catalogue_name}")))?;
        let mut activities = Vec::new();
        for (activity, root) in variants {
            let root = node_index(root, &format!("events {catalogue_name} {activity}"))?;
            let mut payload = project_variant(nodes, interner, root)?;
            if event == TriggerEvent::WorkflowRun {
                payload = with_workflow_run_homepage(interner, payload);
            }
            activities.push((activity.clone(), payload));
        }
        activities.sort();
        if event == TriggerEvent::RepositoryDispatch {
            let combined = activities
                .iter()
                .fold(Member::Absent, |combined, (_, payload)| {
                    interner.combine(combined, Member::Present(*payload))
                });
            let client_payload = interner.intern(ProjectedShape::Object {
                properties: BTreeMap::new(),
                mapped: Some(ANY),
            });
            let combined = interner.ensure_object(combined.known());
            let payload = interner.with_property(combined, "client_payload", client_payload);
            entries.push(EventEntry {
                event: name,
                without_activity_filter: Some(payload),
                activities: Vec::new(),
            });
            continue;
        }
        let selected: Vec<&str> = match activities_without_filter(event) {
            Some(selected) => selected.to_vec(),
            None => activities
                .iter()
                .map(|(activity, _)| activity.as_str())
                .collect(),
        };
        let mut combined = Some(Member::Absent);
        for activity in selected {
            let payload = activities
                .iter()
                .find(|(candidate, _)| candidate == activity)
                .map(|(_, payload)| *payload);
            combined = match (combined, payload) {
                (Some(combined), Some(payload)) => {
                    Some(interner.combine(combined, Member::Present(payload)))
                }
                _ => None,
            };
        }
        entries.push(EventEntry {
            event: name,
            without_activity_filter: combined.map(Member::known),
            activities: activities
                .into_iter()
                .filter(|(activity, _)| !activity.is_empty())
                .collect(),
        });
    }
    Ok(entries)
}

struct ReachableTable {
    shapes: Vec<(usize, ProjectedShape)>,
    shape_positions: HashMap<usize, usize>,
    object_positions: HashMap<usize, usize>,
    property_names: Vec<String>,
    property_name_positions: HashMap<String, usize>,
}

fn reachable_table(interner: &ShapeInterner, entries: &[EventEntry]) -> ReachableTable {
    let mut order = Vec::new();
    let mut seen = BTreeSet::new();
    for scalar in [ANY, BOOLEAN, NUMBER, STRING] {
        seen.insert(scalar);
        order.push(scalar);
    }
    let mut pending: Vec<usize> = entries
        .iter()
        .flat_map(|entry| {
            entry
                .without_activity_filter
                .into_iter()
                .chain(entry.activities.iter().map(|(_, shape)| *shape))
        })
        .collect();
    pending.reverse();
    while let Some(shape) = pending.pop() {
        if !seen.insert(shape) {
            continue;
        }
        order.push(shape);
        match &interner.shapes[shape] {
            ProjectedShape::ArrayOf(element) => pending.push(*element),
            ProjectedShape::Object { properties, mapped } => {
                pending.extend(mapped.iter().copied());
                pending.extend(properties.values().rev().map(|property| property.shape));
            }
            ProjectedShape::Any
            | ProjectedShape::Boolean
            | ProjectedShape::Number
            | ProjectedShape::String => {}
        }
    }
    let shape_positions: HashMap<usize, usize> = order
        .iter()
        .enumerate()
        .map(|(position, shape)| (*shape, position))
        .collect();
    let object_positions: HashMap<usize, usize> = order
        .iter()
        .filter(|shape| matches!(interner.shapes[**shape], ProjectedShape::Object { .. }))
        .enumerate()
        .map(|(position, shape)| (*shape, position))
        .collect();
    let property_names: Vec<String> = order
        .iter()
        .flat_map(|shape| match &interner.shapes[*shape] {
            ProjectedShape::Object { properties, .. } => properties
                .values()
                .map(|property| property.spelling.clone())
                .collect(),
            ProjectedShape::Any
            | ProjectedShape::Boolean
            | ProjectedShape::Number
            | ProjectedShape::String
            | ProjectedShape::ArrayOf(_) => Vec::new(),
        })
        .collect::<BTreeSet<String>>()
        .into_iter()
        .collect();
    let property_name_positions = property_names
        .iter()
        .enumerate()
        .map(|(position, name)| (name.clone(), position))
        .collect();
    ReachableTable {
        shapes: order
            .iter()
            .map(|shape| (*shape, interner.shapes[*shape].clone()))
            .collect(),
        shape_positions,
        object_positions,
        property_names,
        property_name_positions,
    }
}

fn checked_count(table: &'static str, count: usize) -> Result<(), EventPayloadTableError> {
    if count > usize::from(u16::MAX) + 1 {
        return Err(EventPayloadTableError::TooManyEntries { table, count });
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventPayloadTableShape {
    Any,
    Boolean,
    Number,
    String,
    ArrayOf { element_shape_index: usize },
    Object { object_index: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventPayloadTableProperty {
    pub property_name_index: usize,
    pub shape_index: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventPayloadTableOtherProperties {
    Typed { shape_index: usize },
    Undocumented,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventPayloadTableObject {
    pub properties: Vec<EventPayloadTableProperty>,
    pub other_properties: EventPayloadTableOtherProperties,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventPayloadTableEvent {
    pub event: &'static str,
    pub object_index_without_activity_filter: Option<usize>,
    pub object_index_per_activity: Vec<(String, usize)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventPayloadTable {
    pub property_names: Vec<String>,
    pub payload_shapes: Vec<EventPayloadTableShape>,
    pub payload_objects: Vec<EventPayloadTableObject>,
    pub event_payloads: Vec<EventPayloadTableEvent>,
}

fn event_payload_table_of_reachable_shapes(
    table: &ReachableTable,
    entries: &[EventEntry],
) -> Result<EventPayloadTable, EventPayloadTableError> {
    checked_count("payload shape", table.shapes.len())?;
    checked_count("payload object", table.object_positions.len())?;
    checked_count("property name", table.property_names.len())?;
    let mut payload_shapes = Vec::new();
    let mut payload_objects = Vec::new();
    for (original, shape) in &table.shapes {
        payload_shapes.push(match shape {
            ProjectedShape::Any => EventPayloadTableShape::Any,
            ProjectedShape::Boolean => EventPayloadTableShape::Boolean,
            ProjectedShape::Number => EventPayloadTableShape::Number,
            ProjectedShape::String => EventPayloadTableShape::String,
            ProjectedShape::ArrayOf(element) => EventPayloadTableShape::ArrayOf {
                element_shape_index: table.shape_positions[element],
            },
            ProjectedShape::Object { properties, mapped } => {
                payload_objects.push(EventPayloadTableObject {
                    properties: properties
                        .values()
                        .map(|property| EventPayloadTableProperty {
                            property_name_index: table.property_name_positions[&property.spelling],
                            shape_index: table.shape_positions[&property.shape],
                        })
                        .collect(),
                    other_properties: match mapped {
                        Some(mapped) => EventPayloadTableOtherProperties::Typed {
                            shape_index: table.shape_positions[mapped],
                        },
                        None => EventPayloadTableOtherProperties::Undocumented,
                    },
                });
                EventPayloadTableShape::Object {
                    object_index: table.object_positions[original],
                }
            }
        });
    }
    Ok(EventPayloadTable {
        property_names: table.property_names.clone(),
        payload_shapes,
        payload_objects,
        event_payloads: entries
            .iter()
            .map(|entry| EventPayloadTableEvent {
                event: entry.event,
                object_index_without_activity_filter: entry
                    .without_activity_filter
                    .map(|shape| table.object_positions[&shape]),
                object_index_per_activity: entry
                    .activities
                    .iter()
                    .map(|(activity, shape)| (activity.clone(), table.object_positions[shape]))
                    .collect(),
            })
            .collect(),
    })
}

fn unformatted_source(table: &EventPayloadTable) -> String {
    let mut text = String::new();
    text.push_str(
        "// @generated by `mise run record:event-payloads` from upstream/actionlint internal/model/contexts/events/payload_catalogue.json.\n",
    );
    text.push_str(
        "use crate::github_event_payloads::event_payload_shapes::OtherPayloadProperties::{Typed, Undocumented};\n",
    );
    text.push_str(
        "use crate::github_event_payloads::event_payload_shapes::PayloadShape::{Any, ArrayOf, Boolean, Number, Object, String};\n",
    );
    text.push_str(indoc! {r#"
            use crate::github_event_payloads::event_payload_shapes::{EventPayload, PayloadObject, PayloadShape};

        "#});
    let _ = writeln!(
        text,
        "pub(crate) static PROPERTY_NAMES: [&str; {}] = [",
        table.property_names.len()
    );
    for name in &table.property_names {
        let _ = write!(text, "{name:?},");
    }
    text.push_str(indoc! {r#"
        ];

    "#});
    let _ = writeln!(
        text,
        "pub(crate) static PAYLOAD_SHAPES: [PayloadShape; {}] = [",
        table.payload_shapes.len()
    );
    for shape in &table.payload_shapes {
        let _ = match shape {
            EventPayloadTableShape::Any => write!(text, "Any,"),
            EventPayloadTableShape::Boolean => write!(text, "Boolean,"),
            EventPayloadTableShape::Number => write!(text, "Number,"),
            EventPayloadTableShape::String => write!(text, "String,"),
            EventPayloadTableShape::ArrayOf {
                element_shape_index,
            } => write!(text, "ArrayOf({element_shape_index}),"),
            EventPayloadTableShape::Object { object_index } => {
                write!(text, "Object({object_index}),")
            }
        };
    }
    text.push_str(indoc! {r#"
        ];

    "#});
    let _ = writeln!(
        text,
        "pub(crate) static PAYLOAD_OBJECTS: [PayloadObject; {}] = [",
        table.payload_objects.len()
    );
    for object in &table.payload_objects {
        text.push_str("PayloadObject(&[");
        for property in &object.properties {
            let _ = write!(
                text,
                "({}, {}),",
                property.property_name_index, property.shape_index
            );
        }
        let _ = match object.other_properties {
            EventPayloadTableOtherProperties::Typed { shape_index } => {
                write!(text, "], Typed({shape_index})),")
            }
            EventPayloadTableOtherProperties::Undocumented => write!(text, "], Undocumented),"),
        };
    }
    text.push_str(indoc! {r#"
        ];

    "#});
    let _ = writeln!(
        text,
        "pub(crate) static EVENT_PAYLOADS: [EventPayload; {}] = [",
        table.event_payloads.len()
    );
    for event in &table.event_payloads {
        let _ = write!(
            text,
            "EventPayload {{ event: {:?}, without_activity_filter: {}, activities: &[",
            event.event,
            event
                .object_index_without_activity_filter
                .map_or_else(|| "None".to_owned(), |index| format!("Some({index})"))
        );
        for (activity, object_index) in &event.object_index_per_activity {
            let _ = write!(text, "({activity:?}, {object_index}),");
        }
        text.push_str("] },");
    }
    text.push_str("];\n");
    text
}

pub(crate) fn formatted_with_rustfmt(source: &str) -> Result<String, EventPayloadTableError> {
    let mut child = Command::new("rustfmt")
        .args(["--edition", "2024", "--emit", "stdout"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| EventPayloadTableError::Formatting(error.to_string()))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| EventPayloadTableError::Formatting("stdin is closed".to_owned()))?;
    let input = source.to_owned();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let output = child
        .wait_with_output()
        .map_err(|error| EventPayloadTableError::Formatting(error.to_string()))?;
    writer
        .join()
        .map_err(|_| EventPayloadTableError::Formatting("the writer thread panicked".to_owned()))?
        .map_err(|error| EventPayloadTableError::Formatting(error.to_string()))?;
    if !output.status.success() {
        return Err(EventPayloadTableError::Formatting(
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|error| EventPayloadTableError::Formatting(error.to_string()))
}

pub fn event_payload_table_of_catalogue(
    catalogue_json: &str,
) -> Result<EventPayloadTable, EventPayloadTableError> {
    let catalogue: Value =
        serde_json::from_str(catalogue_json).map_err(EventPayloadTableError::CatalogueSyntax)?;
    let mut interner = ShapeInterner::new();
    let entries = event_entries(&catalogue, &mut interner)?;
    event_payload_table_of_reachable_shapes(&reachable_table(&interner, &entries), &entries)
}

pub fn generate_event_payload_table(
    catalogue_json: &str,
) -> Result<String, EventPayloadTableError> {
    formatted_with_rustfmt(&unformatted_source(&event_payload_table_of_catalogue(
        catalogue_json,
    )?))
}
