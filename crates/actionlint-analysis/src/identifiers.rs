use actionlint_diagnostics::DiagnosticWording;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdentifierDefect {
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

pub fn identifier_defect(identifier: &str) -> Option<IdentifierDefect> {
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

pub fn describe_identifier_defect(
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
            "{kind} id \"{identifier}\" has {length} characters, the maximum is {MAXIMUM_IDENTIFIER_LENGTH}"
        )),
        IdentifierDefect::ReservedPrefix => DiagnosticWording::stating(format!(
            "{kind} id \"{identifier}\" can't start with \"__\""
        )),
    }
}

pub fn character_name(character: char) -> String {
    match character {
        ' ' => "a space".to_owned(),
        '\t' => "a tab".to_owned(),
        visible if visible.is_ascii_graphic() => format!("\"{visible}\""),
        other => format!("U+{:04X}", u32::from(other)),
    }
}

pub fn invalid_job_id_wording(id: &str) -> Option<DiagnosticWording> {
    identifier_defect(id).map(|defect| describe_identifier_defect("job", id, defect))
}

/// The rejected characters follow `environmentNameDiagnostics` in the Go implementation.
///
/// - [`env-var.go`, line 62][environment-name-characters]
///
/// [environment-name-characters]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/checking/rules/correctness/env-var.go#L62
const REJECTED_CHARACTERS: [char; 4] = ['&', '=', ' ', '\t'];

pub fn invalid_environment_variable_name_wording(name: &str) -> Option<DiagnosticWording> {
    let character = name
        .chars()
        .find(|character| REJECTED_CHARACTERS.contains(character))?;
    Some(DiagnosticWording::stating(format!(
        "\"{name}\" can't be an environment variable name, it contains {}",
        character_name(character)
    )))
}
