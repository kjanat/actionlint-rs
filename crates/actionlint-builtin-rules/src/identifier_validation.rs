use actionlint_diagnostic::DiagnosticWording;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdentifierDefect {
    Empty,
    InvalidFirstCharacter { character: char },
    InvalidCharacter { character: char },
    TooLong { length: usize },
    ReservedPrefix,
}

/// The limits follow `IdBuilder.TryAddKnownId` in the runner.
///
/// - [`IdBuilder.cs`, lines 132 to 143][try-add-known-id]
///
/// [try-add-known-id]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/IdBuilder.cs#L132-L143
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
) -> DiagnosticWording {
    match defect {
        IdentifierDefect::Empty => DiagnosticWording::stating(format!("{kind} id is empty")),
        IdentifierDefect::InvalidFirstCharacter { character } => {
            DiagnosticWording::stating(format!(
                "{kind} id \"{identifier}\" starts with {}",
                character_name(character)
            ))
            .with_help("an id starts with an ASCII letter or \"_\"")
        }
        IdentifierDefect::InvalidCharacter { character } => DiagnosticWording::stating(format!(
            "{kind} id \"{identifier}\" contains {}",
            character_name(character)
        ))
        .with_help("an id holds only ASCII letters, digits, \"_\" and \"-\""),
        IdentifierDefect::TooLong { length } => DiagnosticWording::stating(format!(
            "{kind} id \"{identifier}\" is {length} characters long, and GitHub Actions accepts ids of at most {MAXIMUM_IDENTIFIER_LENGTH} characters"
        )),
        IdentifierDefect::ReservedPrefix => DiagnosticWording::stating(format!(
            "{kind} id \"{identifier}\" starts with \"__\", a prefix GitHub Actions reserves for ids it generates"
        )),
    }
}

pub(crate) fn character_name(character: char) -> String {
    if character.is_ascii_graphic() {
        format!("\"{character}\"")
    } else {
        format!("U+{:04X}", u32::from(character))
    }
}
