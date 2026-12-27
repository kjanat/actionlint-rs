use std::fmt;

use actionlint_diagnostics::InvalidFix;
use actionlint_diagnostics::RuleId;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleDefect {
    UndeclaredCode { rule: RuleId, code: String },
    InvalidFix { rule: RuleId, defect: InvalidFix },
    Panicked { rule: RuleId, payload: PanicPayload },
}

impl RuleDefect {
    pub fn rule(&self) -> &RuleId {
        match self {
            Self::UndeclaredCode { rule, .. }
            | Self::InvalidFix { rule, .. }
            | Self::Panicked { rule, .. } => rule,
        }
    }
}

impl fmt::Display for RuleDefect {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UndeclaredCode { rule, code } => {
                write!(
                    formatter,
                    "rule {rule} reported code {code}, which it does not declare"
                )
            }
            Self::InvalidFix { rule, defect } => {
                write!(formatter, "rule {rule} proposed an invalid fix: {defect}")
            }
            Self::Panicked {
                rule,
                payload: PanicPayload::Text(message),
            } => write!(formatter, "rule {rule} panicked: {message}"),
            Self::Panicked {
                rule,
                payload: PanicPayload::NotText,
            } => write!(formatter, "rule {rule} panicked"),
        }
    }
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
