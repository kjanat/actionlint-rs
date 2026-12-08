use std::sync::OnceLock;

use actionlint_expression_semantics::{ObjectType, ValueType};
use actionlint_workflow_model::{
    TRIGGER_EVENT_NAMES, TriggerConfiguration, TriggerEvent, TriggerEventName, Workflow,
};

use crate::event_payload_shapes::{
    EventPayload, OtherPayloadProperties, PayloadObject, PayloadShape,
};
use crate::event_payload_table::{EVENT_PAYLOADS, PAYLOAD_OBJECTS, PAYLOAD_SHAPES, PROPERTY_NAMES};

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

fn selected_payload_shapes(
    payload: &EventPayload,
    configuration: &TriggerConfiguration,
) -> Option<Vec<u16>> {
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
                })
                .collect(),
            Some(_) | None => payload.without_activity_filter.map(|shape| vec![shape]),
        },
        TriggerConfiguration::Unconfigured
        | TriggerConfiguration::Schedule(_)
        | TriggerConfiguration::WorkflowCall(_)
        | TriggerConfiguration::WorkflowDispatch(_)
        | TriggerConfiguration::RepositoryDispatch(_) => {
            payload.without_activity_filter.map(|shape| vec![shape])
        }
    }
}

pub(crate) fn documented_event_payload_type(workflow: &Workflow) -> Option<ObjectType> {
    let triggers = &workflow.triggers.as_ref()?.triggers;
    let mut shapes = Vec::new();
    for trigger in triggers {
        let TriggerEventName::Known(event) = &trigger.event.value else {
            return None;
        };
        let name = trigger_event_name(*event);
        let payload = EVENT_PAYLOADS
            .iter()
            .find(|payload| payload.event == name)?;
        shapes.extend(selected_payload_shapes(payload, &trigger.configuration)?);
    }
    let materialized = materialized_payload_objects();
    shapes
        .into_iter()
        .map(|object| materialized[usize::from(object)].clone())
        .reduce(|merged, payload| merged.merged_with(&payload))
}
