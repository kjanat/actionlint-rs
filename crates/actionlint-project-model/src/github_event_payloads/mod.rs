mod event_payload_shapes;
mod event_payload_table;
mod event_payload_typing;

pub(crate) use crate::github_event_payloads::event_payload_typing::documented_event_payload_type;
pub use crate::github_event_payloads::event_payload_typing::{
    EventPayloadCoverage, UntypedEventPayload, declared_event_names, event_payload_coverage,
    events_that_alone_carry_the_property,
};
