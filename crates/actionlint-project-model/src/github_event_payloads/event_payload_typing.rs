use std::sync::OnceLock;

use actionlint_github_actions_expressions::value_types::{ObjectType, ValueType};
use actionlint_workflow_documents::model::{
    TRIGGER_EVENT_NAMES, TriggerConfiguration, TriggerEvent, TriggerEventName, Workflow,
};

use crate::github_event_payloads::event_payload_shapes::{
    EventPayload, OtherPayloadProperties, PayloadObject, PayloadShape,
};
use crate::github_event_payloads::event_payload_table::{
    EVENT_PAYLOADS, PAYLOAD_OBJECTS, PAYLOAD_SHAPES, PROPERTY_NAMES,
};

fn trigger_event_name(event: TriggerEvent) -> &'static str {
    TRIGGER_EVENT_NAMES
        .iter()
        .find(|(known, _)| *known == event)
        .map_or("", |(_, name)| name)
}

pub fn declared_event_names(workflow: &Workflow) -> Vec<&'static str> {
    let mut names: Vec<&'static str> = workflow
        .triggers
        .iter()
        .flat_map(|triggers| &triggers.triggers)
        .filter_map(|trigger| match &trigger.event.value {
            TriggerEventName::Known(event) => Some(trigger_event_name(*event)),
            TriggerEventName::Unrecognized(_) => None,
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    names
}

fn materialized_payload_objects() -> &'static [ObjectType] {
    static MATERIALIZED: OnceLock<Vec<ObjectType>> = OnceLock::new();
    MATERIALIZED.get_or_init(|| {
        let mut materializer = PayloadTypeMaterializer {
            shapes: vec![None; PAYLOAD_SHAPES.len()],
            objects: vec![None; PAYLOAD_OBJECTS.len()],
        };
        (0..PAYLOAD_OBJECTS.len())
            .map(|index| materializer.object_type(index))
            .collect()
    })
}

struct PayloadTypeMaterializer {
    shapes: Vec<Option<ValueType>>,
    objects: Vec<Option<ObjectType>>,
}

impl PayloadTypeMaterializer {
    fn value_type(&mut self, index: usize) -> ValueType {
        if let Some(value_type) = &self.shapes[index] {
            return value_type.clone();
        }
        let value_type = match PAYLOAD_SHAPES[index] {
            PayloadShape::Any => ValueType::Any,
            PayloadShape::Boolean => ValueType::Boolean,
            PayloadShape::Number => ValueType::Number,
            PayloadShape::String => ValueType::String,
            PayloadShape::ArrayOf(element) => {
                ValueType::array_of(self.value_type(usize::from(element)))
            }
            PayloadShape::Object(object) => self.object_type(usize::from(object)).into_value_type(),
        };
        self.shapes[index] = Some(value_type.clone());
        value_type
    }

    fn object_type(&mut self, index: usize) -> ObjectType {
        if let Some(object_type) = &self.objects[index] {
            return object_type.clone();
        }
        let PayloadObject(properties, other_properties) = PAYLOAD_OBJECTS[index];
        let mut object_type = match other_properties {
            OtherPayloadProperties::Undocumented => ObjectType::documented_properties_only(),
            OtherPayloadProperties::Typed(shape) => {
                ObjectType::map_of(self.value_type(usize::from(shape)))
            }
        };
        for (name, shape) in properties {
            let property_type = self.value_type(usize::from(*shape));
            object_type =
                object_type.with_property(PROPERTY_NAMES[usize::from(*name)], property_type);
        }
        self.objects[index] = Some(object_type.clone());
        object_type
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventPayloadCoverage {
    Documented,
    Untyped(Vec<UntypedEventPayload>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UntypedEventPayload {
    NoTriggers,
    UnrecognizedEvent,
    CallersEvent,
    EventOutsideTheCatalogue {
        event: TriggerEvent,
        name: &'static str,
    },
    ActivityOutsideTheCatalogue {
        event: TriggerEvent,
        name: &'static str,
        activity: String,
    },
}

/// A trigger without an activity filter takes every activity payload of its event when the
/// catalogue holds no payload without one, as `FromTriggers` does in the Go implementation.
///
/// - [`projection.go`, lines 41 to 49][every-activity]
///
/// [every-activity]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/model/contexts/events/projection.go#L41-L49
fn unfiltered_payload_shapes(payload: &EventPayload) -> Vec<u16> {
    match payload.without_activity_filter {
        Some(shape) => vec![shape],
        None => payload.activities.iter().map(|(_, shape)| *shape).collect(),
    }
}

fn selected_payload_shapes(
    payload: &EventPayload,
    event: TriggerEvent,
    name: &'static str,
    configuration: &TriggerConfiguration,
) -> Result<Vec<u16>, UntypedEventPayload> {
    match configuration {
        TriggerConfiguration::Webhook(webhook) => match &webhook.activity_types {
            Some(activity_types) if !activity_types.types.is_empty() => activity_types
                .types
                .iter()
                .map(|entry| {
                    payload
                        .activities
                        .iter()
                        .find(|(activity, _)| *activity == entry.text.value)
                        .map(|(_, shape)| *shape)
                        .ok_or_else(|| UntypedEventPayload::ActivityOutsideTheCatalogue {
                            event,
                            name,
                            activity: entry.text.value.clone(),
                        })
                })
                .collect(),
            Some(_) | None => Ok(unfiltered_payload_shapes(payload)),
        },
        TriggerConfiguration::Unconfigured
        | TriggerConfiguration::Unreadable
        | TriggerConfiguration::Schedule(_)
        | TriggerConfiguration::WorkflowCall(_)
        | TriggerConfiguration::WorkflowDispatch(_)
        | TriggerConfiguration::RepositoryDispatch(_) => Ok(unfiltered_payload_shapes(payload)),
    }
}

fn typed_event_payload(workflow: &Workflow) -> Result<ObjectType, Vec<UntypedEventPayload>> {
    let triggers = &workflow
        .triggers
        .as_ref()
        .ok_or_else(|| vec![UntypedEventPayload::NoTriggers])?
        .triggers;
    let mut shapes = Vec::new();
    let mut untyped = Vec::new();
    for trigger in triggers {
        let event = match &trigger.event.value {
            TriggerEventName::Known(event) => *event,
            TriggerEventName::Unrecognized(_) => {
                untyped.push(UntypedEventPayload::UnrecognizedEvent);
                continue;
            }
        };
        if event == TriggerEvent::WorkflowCall {
            untyped.push(UntypedEventPayload::CallersEvent);
            continue;
        }
        let name = trigger_event_name(event);
        let Some(payload) = EVENT_PAYLOADS.iter().find(|payload| payload.event == name) else {
            untyped.push(UntypedEventPayload::EventOutsideTheCatalogue { event, name });
            continue;
        };
        match selected_payload_shapes(payload, event, name, &trigger.configuration) {
            Ok(selected) => shapes.extend(selected),
            Err(reason) => untyped.push(reason),
        }
    }
    if !untyped.is_empty() {
        return Err(untyped);
    }
    let materialized = materialized_payload_objects();
    shapes
        .into_iter()
        .map(|object| materialized[usize::from(object)].clone())
        .reduce(|merged, payload| merged.merged_with(&payload))
        .ok_or_else(|| vec![UntypedEventPayload::NoTriggers])
}

pub(crate) fn documented_event_payload_type(workflow: &Workflow) -> Option<ObjectType> {
    typed_event_payload(workflow).ok()
}

pub fn event_payload_coverage(workflow: &Workflow) -> EventPayloadCoverage {
    match typed_event_payload(workflow) {
        Ok(_) => EventPayloadCoverage::Documented,
        Err(untyped) => EventPayloadCoverage::Untyped(untyped),
    }
}
