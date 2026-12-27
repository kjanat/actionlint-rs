use std::error::Error;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidIdentifier {
    pub kind: &'static str,
    pub text: String,
}

impl fmt::Display for InvalidIdentifier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?} is an invalid {}", self.text, self.kind)
    }
}

impl Error for InvalidIdentifier {}

fn is_lowercase_words_joined_by_hyphens(text: &str) -> bool {
    let mut characters = text.chars();
    let starts_with_lowercase_letter = characters
        .next()
        .is_some_and(|first| first.is_ascii_lowercase());
    let rest_is_valid = characters.all(|character| {
        character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
    });
    starts_with_lowercase_letter && rest_is_valid && !text.ends_with('-')
}

const NAMESPACE_SEPARATOR: char = ':';

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RuleNamespace(Box<str>);

impl RuleNamespace {
    pub fn new(text: &str) -> Result<Self, InvalidIdentifier> {
        if is_lowercase_words_joined_by_hyphens(text) {
            Ok(Self(text.into()))
        } else {
            Err(InvalidIdentifier {
                kind: "rule namespace",
                text: text.to_owned(),
            })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RuleNamespace {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RuleId(Box<str>);

impl RuleId {
    pub fn new(text: &str) -> Result<Self, InvalidIdentifier> {
        if is_lowercase_words_joined_by_hyphens(text) {
            Ok(Self(text.into()))
        } else {
            Err(InvalidIdentifier {
                kind: "rule id",
                text: text.to_owned(),
            })
        }
    }

    pub fn from_text_with_optional_namespace(text: &str) -> Result<Self, InvalidIdentifier> {
        match text.split_once(NAMESPACE_SEPARATOR) {
            Some((namespace, local)) => Ok(Self::in_namespace(
                &RuleNamespace::new(namespace)?,
                &Self::new(local)?,
            )),
            None => Self::new(text),
        }
    }

    pub fn in_namespace(namespace: &RuleNamespace, local: &Self) -> Self {
        Self(format!("{namespace}{NAMESPACE_SEPARATOR}{local}").into())
    }

    pub fn namespace(&self) -> Option<&str> {
        self.0
            .split_once(NAMESPACE_SEPARATOR)
            .map(|(namespace, _)| namespace)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RuleId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DiagnosticCode(Box<str>);

impl DiagnosticCode {
    pub fn new(text: &str) -> Result<Self, InvalidIdentifier> {
        let mut characters = text.chars();
        let starts_with_letter_or_digit = characters
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric());
        let rest_is_valid = characters
            .all(|character| character.is_ascii_alphanumeric() || "-_.".contains(character));
        if starts_with_letter_or_digit && rest_is_valid {
            Ok(Self(text.into()))
        } else {
            Err(InvalidIdentifier {
                kind: "diagnostic code",
                text: text.to_owned(),
            })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DiagnosticCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_ids_are_lowercase_words_joined_by_hyphens() {
        similar_asserts::assert_eq!(
            actual: RuleId::new("unpinned-reference").unwrap().as_str(),
            expected: "unpinned-reference"
        );
        similar_asserts::assert_eq!(
            actual: RuleId::new("sha256").unwrap().to_string(),
            expected: "sha256"
        );
        let invalid = ["", "Unpinned", "9lives", "-lead", "trail-", "a_b", "a/b"];
        let errors: Vec<(&str, Option<InvalidIdentifier>)> = invalid
            .iter()
            .map(|text| (*text, RuleId::new(text).err()))
            .collect();
        let expected: Vec<(&str, Option<InvalidIdentifier>)> = invalid
            .iter()
            .map(|text| {
                (
                    *text,
                    Some(InvalidIdentifier {
                        kind: "rule id",
                        text: (*text).to_owned(),
                    }),
                )
            })
            .collect();
        similar_asserts::assert_eq!(actual: errors, expected: expected);
        similar_asserts::assert_eq!(
            actual: RuleId::new("Invalid").unwrap_err().to_string(),
            expected: "\"Invalid\" is an invalid rule id"
        );
    }

    #[test]
    fn a_namespaced_rule_id_cannot_equal_a_rule_id_without_a_namespace() {
        let namespace = RuleNamespace::new("example").unwrap();
        let local = RuleId::new("step-name-required").unwrap();
        let namespaced = RuleId::in_namespace(&namespace, &local);
        similar_asserts::assert_eq!(actual: namespaced.as_str(), expected: "example:step-name-required");
        similar_asserts::assert_eq!(actual: namespaced.namespace(), expected: Some("example"));
        similar_asserts::assert_eq!(actual: local.namespace(), expected: None);
        similar_asserts::assert_eq!(actual: namespace.to_string(), expected: "example");
        similar_asserts::assert_eq!(actual: namespace.as_str(), expected: "example");
        assert!(RuleId::new(namespaced.as_str()).is_err());
        for invalid in ["", "Example", "a:b", "trail-", "a_b"] {
            let error = RuleNamespace::new(invalid).unwrap_err();
            similar_asserts::assert_eq!(actual: error.kind, expected: "rule namespace");
            similar_asserts::assert_eq!(actual: error.text, expected: invalid);
        }
    }

    #[test]
    fn a_rule_id_reads_back_from_its_text_with_or_without_a_namespace() {
        let namespace = RuleNamespace::new("example").unwrap();
        let local = RuleId::new("step-name-required").unwrap();
        let invalid = |kind, text: &str| InvalidIdentifier {
            kind,
            text: text.to_owned(),
        };
        let texts = [
            "step-name-required",
            "example:step-name-required",
            "",
            "Example:step-name-required",
            "example:",
            "example:other:step-name-required",
        ];
        similar_asserts::assert_eq!(
            actual: texts.map(RuleId::from_text_with_optional_namespace),
            expected: [
                Ok(local.clone()),
                Ok(RuleId::in_namespace(&namespace, &local)),
                Err(invalid("rule id", "")),
                Err(invalid("rule namespace", "Example")),
                Err(invalid("rule id", "")),
                Err(invalid("rule id", "other:step-name-required")),
            ]
        );
    }

    #[test]
    fn diagnostic_codes_accept_tool_codes_and_reject_separators_first() {
        for valid in ["SC2086", "unknown-key", "E501", "a.b_c", "2xx"] {
            similar_asserts::assert_eq!(actual: DiagnosticCode::new(valid).unwrap().as_str(), expected: valid);
        }
        for invalid in ["", "-lead", "a b", "a/b", ".dot"] {
            similar_asserts::assert_eq!(
                actual: DiagnosticCode::new(invalid).unwrap_err().kind,
                expected: "diagnostic code"
            );
        }
        similar_asserts::assert_eq!(
            actual: DiagnosticCode::new("a b").unwrap_err().to_string(),
            expected: "\"a b\" is an invalid diagnostic code"
        );
    }
}
