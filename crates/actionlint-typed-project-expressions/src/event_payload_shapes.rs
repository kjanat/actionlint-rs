#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PayloadShape {
    Any,
    Boolean,
    Number,
    String,
    ArrayOf(u16),
    Object(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PayloadObject(
    pub(crate) &'static [(u16, u16)],
    pub(crate) OtherPayloadProperties,
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OtherPayloadProperties {
    Undocumented,
    Typed(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EventPayload {
    pub(crate) event: &'static str,
    pub(crate) without_activity_filter: Option<u16>,
    pub(crate) activities: &'static [(&'static str, u16)],
}
