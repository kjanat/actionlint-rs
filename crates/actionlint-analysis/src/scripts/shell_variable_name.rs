/// A shell variable name holds ASCII letters, digits and underscores and starts with a letter or
/// an underscore.
///
/// - [Name in POSIX][posix-name]
///
/// [posix-name]: https://pubs.opengroup.org/onlinepubs/9799919799/basedefs/V1_chap03.html#tag_03_216
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ShellVariableName(String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidShellVariableName;

impl ShellVariableName {
    pub fn parse(text: &str) -> Result<Self, InvalidShellVariableName> {
        let mut characters = text.chars();
        let starts_a_name = characters
            .next()
            .is_some_and(|first| first == '_' || first.is_ascii_alphabetic());
        if starts_a_name
            && characters.all(|character| character == '_' || character.is_ascii_alphanumeric())
        {
            Ok(Self(text.to_owned()))
        } else {
            Err(InvalidShellVariableName)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_variable_names_start_with_a_letter_or_underscore_and_hold_word_characters() {
        let names: Vec<(&str, Result<ShellVariableName, InvalidShellVariableName>)> =
            ["ok", "_under_score9", "1bad", "bad=value", "", "ünicode"]
                .into_iter()
                .map(|name| (name, ShellVariableName::parse(name)))
                .collect();
        similar_asserts::assert_eq!(
            actual: names,
            expected: [
                ("ok", Ok(ShellVariableName("ok".to_owned()))),
                ("_under_score9", Ok(ShellVariableName("_under_score9".to_owned()))),
                ("1bad", Err(InvalidShellVariableName)),
                ("bad=value", Err(InvalidShellVariableName)),
                ("", Err(InvalidShellVariableName)),
                ("ünicode", Err(InvalidShellVariableName)),
            ]
        );
    }
}
