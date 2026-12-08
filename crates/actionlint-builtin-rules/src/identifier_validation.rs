#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdentifierDefect {
    Empty,
    InvalidFirstCharacter { character: char },
    InvalidCharacter { character: char },
    TooLong { length: usize },
    ReservedPrefix,
}

// The limits follow IdBuilder.TryAddKnownId in upstream/actions-runner src/Sdk/WorkflowParser/Conversion/IdBuilder.cs:129.
const MAXIMUM_IDENTIFIER_LENGTH: usize = 99;

pub(crate) fn identifier_defect(identifier: &str) -> Option<IdentifierDefect> {
    if identifier.is_empty() {
        return Some(IdentifierDefect::Empty);
    }
    let mut characters = identifier.chars();
    let first = characters.next()?;
    if !(first.is_ascii_alphabetic() || first == '_') {
        return Some(IdentifierDefect::InvalidFirstCharacter { character: first });
    }
    if let Some(character) = characters
        .find(|character| !(character.is_ascii_alphanumeric() || matches!(character, '_' | '-')))
    {
        return Some(IdentifierDefect::InvalidCharacter { character });
    }
    let length = identifier.encode_utf16().count();
    if length > MAXIMUM_IDENTIFIER_LENGTH {
        return Some(IdentifierDefect::TooLong { length });
    }
    identifier
        .starts_with("__")
        .then_some(IdentifierDefect::ReservedPrefix)
}

pub(crate) fn describe_identifier_defect(
    kind: &str,
    identifier: &str,
    defect: IdentifierDefect,
) -> String {
    match defect {
        IdentifierDefect::Empty => format!("{kind} id is empty"),
        IdentifierDefect::InvalidFirstCharacter { character } => format!(
            "{kind} id \"{identifier}\" starts with {}; an id starts with an ASCII letter or \"_\"",
            character_name(character)
        ),
        IdentifierDefect::InvalidCharacter { character } => format!(
            "{kind} id \"{identifier}\" contains {}; an id holds only ASCII letters, digits, \"_\" and \"-\"",
            character_name(character)
        ),
        IdentifierDefect::TooLong { length } => format!(
            "{kind} id \"{identifier}\" is {length} characters long; GitHub Actions accepts ids of at most {MAXIMUM_IDENTIFIER_LENGTH} characters"
        ),
        IdentifierDefect::ReservedPrefix => format!(
            "{kind} id \"{identifier}\" starts with \"__\", a prefix GitHub Actions reserves for ids it generates"
        ),
    }
}

pub(crate) fn character_name(character: char) -> String {
    if character.is_ascii_graphic() {
        format!("\"{character}\"")
    } else {
        format!("U+{:04X}", u32::from(character))
    }
}
