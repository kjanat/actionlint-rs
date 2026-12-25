use actionlint_diagnostic::{InvalidFix, RuleId};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleDefect {
    UndeclaredCode { rule: RuleId, code: String },
    InvalidFix { rule: RuleId, defect: InvalidFix },
    Panicked { rule: RuleId, payload: PanicPayload },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanicPayload {
    Text(String),
    NotText,
}

impl PanicPayload {
    pub fn text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::NotText => None,
        }
    }
}
