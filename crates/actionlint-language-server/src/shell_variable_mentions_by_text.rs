use std::ops::Range;

use actionlint_expression_syntax::scan_template_expressions;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShellVariableMentionForm {
    PlainExpansion,
    Assignment,
    OtherForm,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShellVariableMention {
    pub(crate) name: String,
    pub(crate) byte_range: Range<usize>,
    pub(crate) form: ShellVariableMentionForm,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComputedNameRead {
    IndirectExpansion,
    CommandReadingVariablesByName(String),
    VariableListing(String),
    UnsetOfAComputedName,
    AssignmentToAComputedName(String),
    /// `read` without a name operand assigns `REPLY`, and `mapfile` without one assigns
    /// `MAPFILE`.
    ///
    /// - [Bash Reference Manual, Bash Builtin Commands][builtins]
    ///
    /// [builtins]: https://www.gnu.org/software/bash/manual/html_node/Bash-Builtins.html
    ImplicitAssignment {
        command: String,
        variable: &'static str,
    },
    /// `${!PREFIX*}` and `${!PREFIX@}` list the names that start with the prefix.
    NamesWithPrefix(String),
}

impl ComputedNameRead {
    pub fn can_name(&self, name: &str) -> bool {
        match self {
            Self::NamesWithPrefix(prefix) => name.starts_with(prefix.as_str()),
            Self::IndirectExpansion
            | Self::CommandReadingVariablesByName(_)
            | Self::VariableListing(_)
            | Self::UnsetOfAComputedName
            | Self::AssignmentToAComputedName(_) => true,
            Self::ImplicitAssignment { variable, .. } => name == *variable,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShellComputedNameRead {
    pub(crate) read: ComputedNameRead,
    pub(crate) byte_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ShellVariableMentions {
    pub(crate) mentions: Vec<ShellVariableMention>,
    pub(crate) computed_name_reads: Vec<ShellComputedNameRead>,
}

const COMMANDS_READING_VARIABLES_BY_NAME: [&str; 4] = ["eval", "printenv", "env", "envsubst"];

const COMMANDS_LISTING_VARIABLES_WITH_P: [&str; 3] = ["declare", "typeset", "export"];

const UNSET: &str = "unset";

/// The Bash builtins that assign the variables their operands name, with the options of each that
/// take an argument.
///
/// - [Bash Reference Manual, Bash Builtin Commands][builtins]
///
/// [builtins]: https://www.gnu.org/software/bash/manual/html_node/Bash-Builtins.html
const COMMANDS_ASSIGNING_NAMED_VARIABLES: [(&str, &[u8]); 10] = [
    ("read", b"adinNptu"),
    ("declare", b""),
    ("typeset", b""),
    ("export", b""),
    ("local", b""),
    ("readonly", b""),
    ("getopts", b""),
    ("mapfile", b"dnOsuCc"),
    ("readarray", b"dnOsuCc"),
    ("printf", b"v"),
];

const WORDS_BEFORE_A_COMMAND: [&str; 10] = [
    "builtin", "command", "exec", "then", "do", "else", "if", "elif", "while", "until",
];

/// Bash removes a backslash before a line break, outside single quotes, before it splits words.
///
/// - [Bash Reference Manual, Escape Character][escape]
///
/// [escape]: https://www.gnu.org/software/bash/manual/html_node/Escape-Character.html
const LINE_CONTINUATION: &[u8] = b"\\\n";

struct ScannedName {
    end: usize,
    name: String,
    split_by_line_continuation: bool,
}

pub(crate) fn shell_variable_mentions_by_text(script: &str) -> ShellVariableMentions {
    let template_ranges = template_expression_ranges(script);
    let bytes = script.as_bytes();
    let mut found = ShellVariableMentions::default();
    let mut mention = |name_range: Range<usize>, scanned: ScannedName, form| {
        found.mentions.push(ShellVariableMention {
            name: scanned.name,
            byte_range: name_range,
            form: if scanned.split_by_line_continuation {
                ShellVariableMentionForm::OtherForm
            } else {
                form
            },
        });
    };
    let mut computed_name_reads: Vec<ShellComputedNameRead> = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if let Some(range) = template_ranges.iter().find(|range| range.start == index) {
            index = range.end;
            continue;
        }
        let byte = bytes[index];
        if byte == b'$' {
            let after_dollar = after_line_continuations(bytes, index + 1);
            index = match bytes.get(after_dollar) {
                Some(b'$') => after_dollar + 1,
                Some(b'{') => {
                    let after_brace = after_dollar + 1;
                    let indirect = bytes.get(after_brace) == Some(&b'!');
                    let prefixed = matches!(bytes.get(after_brace), Some(b'#' | b'!'));
                    let name_start = after_brace + usize::from(prefixed);
                    match scanned_name(bytes, name_start) {
                        Some(scanned) => {
                            let name_end = scanned.end;
                            let lists_names_with_this_prefix =
                                indirect && matches!(bytes.get(name_end), Some(b'*' | b'@'));
                            if lists_names_with_this_prefix {
                                computed_name_reads.push(ShellComputedNameRead {
                                    read: ComputedNameRead::NamesWithPrefix(scanned.name.clone()),
                                    byte_range: index..name_end + 1,
                                });
                            } else if indirect {
                                computed_name_reads.push(ShellComputedNameRead {
                                    read: ComputedNameRead::IndirectExpansion,
                                    byte_range: index..name_end,
                                });
                            }
                            mention(
                                name_start..name_end,
                                scanned,
                                if lists_names_with_this_prefix {
                                    ShellVariableMentionForm::OtherForm
                                } else {
                                    ShellVariableMentionForm::PlainExpansion
                                },
                            );
                            name_end
                        }
                        None if indirect => {
                            let parameter_end = name_start
                                + bytes[name_start..]
                                    .iter()
                                    .take_while(|byte| **byte != b'}')
                                    .count();
                            computed_name_reads.push(ShellComputedNameRead {
                                read: ComputedNameRead::IndirectExpansion,
                                byte_range: index..parameter_end,
                            });
                            parameter_end
                        }
                        None => after_brace,
                    }
                }
                Some(_) => match scanned_name(bytes, after_dollar) {
                    Some(scanned) => {
                        let name_end = scanned.end;
                        let split = after_dollar != index + 1;
                        mention(
                            after_dollar..name_end,
                            ScannedName {
                                split_by_line_continuation: scanned.split_by_line_continuation
                                    || split,
                                ..scanned
                            },
                            ShellVariableMentionForm::PlainExpansion,
                        );
                        name_end
                    }
                    None => after_dollar,
                },
                None => after_dollar,
            };
            continue;
        }
        if !is_identifier_byte(byte) {
            index += 1;
            continue;
        }
        let Some(scanned) = scanned_name(bytes, index) else {
            index += bytes[index..]
                .iter()
                .take_while(|byte| is_identifier_byte(**byte))
                .count();
            continue;
        };
        let run_end = scanned.end;
        let starts_a_word = index == 0
            || matches!(
                bytes[index - 1],
                b' ' | b'\t' | b'\n' | b'\r' | b';' | b'&' | b'|' | b'(' | b'`'
            );
        let rest = &bytes[run_end..];
        let assigns = starts_a_word && (rest.starts_with(b"=") || rest.starts_with(b"+="));
        if starts_a_word && !assigns && at_command_position(bytes, index) {
            computed_name_reads.extend(computed_name_read_of_command(
                bytes,
                &scanned.name,
                index..run_end,
            ));
        }
        mention(
            index..run_end,
            scanned,
            if assigns {
                ShellVariableMentionForm::Assignment
            } else {
                ShellVariableMentionForm::OtherForm
            },
        );
        index = run_end;
    }
    found.computed_name_reads = computed_name_reads;
    found
}

fn computed_name_read_of_command(
    bytes: &[u8],
    command: &str,
    command_range: Range<usize>,
) -> Option<ShellComputedNameRead> {
    if COMMANDS_READING_VARIABLES_BY_NAME.contains(&command) {
        return Some(ShellComputedNameRead {
            read: ComputedNameRead::CommandReadingVariablesByName(command.to_owned()),
            byte_range: command_range,
        });
    }
    let arguments_end = command_range.end
        + bytes[command_range.end..]
            .iter()
            .take_while(|byte| !matches!(byte, b'\n' | b';' | b'&' | b'|' | b')'))
            .count();
    let arguments = &bytes[command_range.end..arguments_end];
    let words = || {
        arguments
            .split(|byte| matches!(byte, b' ' | b'\t'))
            .filter(|word| !word.is_empty())
    };
    let lists_with_p = |word: &[u8]| {
        let unquoted: Vec<u8> = word
            .iter()
            .copied()
            .filter(|byte| !matches!(byte, b'"' | b'\'' | b'\\'))
            .collect();
        unquoted.starts_with(b"-") && unquoted.contains(&b'p')
    };
    if COMMANDS_LISTING_VARIABLES_WITH_P.contains(&command) && words().any(lists_with_p) {
        return Some(ShellComputedNameRead {
            read: ComputedNameRead::VariableListing(command.to_owned()),
            byte_range: command_range.start..arguments_end,
        });
    }
    let names_no_variable_as_written = |word: &[u8]| {
        word.strip_prefix(b"\"").unwrap_or(word).starts_with(b"$")
            || word.iter().any(|byte| matches!(byte, b'"' | b'\'' | b'\\'))
    };
    if command == UNSET && words().any(names_no_variable_as_written) {
        return Some(ShellComputedNameRead {
            read: ComputedNameRead::UnsetOfAComputedName,
            byte_range: command_range.start..arguments_end,
        });
    }
    let (words, words_end) = shell_words(bytes, command_range.end);
    if assigned_names(command, &words).any(|name| !is_a_name_as_written(name)) {
        return Some(ShellComputedNameRead {
            read: ComputedNameRead::AssignmentToAComputedName(command.to_owned()),
            byte_range: command_range.start..words_end,
        });
    }
    let implicit_variable = match command {
        "read" => Some("REPLY"),
        "mapfile" | "readarray" => Some("MAPFILE"),
        _ => None,
    };
    if let Some(variable) = implicit_variable
        && assigned_names(command, &words).next().is_none()
    {
        return Some(ShellComputedNameRead {
            read: ComputedNameRead::ImplicitAssignment {
                command: command.to_owned(),
                variable,
            },
            byte_range: command_range.start..words_end,
        });
    }
    None
}

fn assigned_names<'script>(
    command: &str,
    words: &[&'script [u8]],
) -> impl Iterator<Item = &'script [u8]> {
    let options_with_an_argument = COMMANDS_ASSIGNING_NAMED_VARIABLES
        .iter()
        .find(|(name, _)| *name == command)
        .map(|(_, options)| *options);
    let mut names: Vec<&[u8]> = Vec::new();
    let mut operands: Vec<&[u8]> = Vec::new();
    if let Some(options_with_an_argument) = options_with_an_argument {
        let mut index = 0;
        let mut options_end = false;
        while let Some(word) = words.get(index) {
            index += 1;
            let unquoted = without_quotes(word);
            if options_end || !unquoted.starts_with(b"-") || unquoted == b"-" {
                operands.push(word);
                options_end = true;
                continue;
            }
            if unquoted == b"--" {
                options_end = true;
                continue;
            }
            let letters = &unquoted[1..];
            let Some(position) = letters
                .iter()
                .position(|letter| options_with_an_argument.contains(letter))
            else {
                continue;
            };
            let letter = letters[position];
            let names_a_variable = matches!((command, letter), ("read", b'a') | ("printf", b'v'));
            let attached = word
                .iter()
                .position(|byte| *byte == letter)
                .map_or(&word[word.len()..], |at| &word[at + 1..]);
            let argument: Option<&[u8]> = if attached.is_empty() {
                let next = words.get(index).copied();
                index += 1;
                next
            } else {
                Some(attached)
            };
            if names_a_variable {
                names.extend(argument);
            }
        }
        match command {
            "printf" => {}
            "getopts" => names.extend(operands.get(1).copied()),
            "mapfile" | "readarray" => names.extend(operands.last().copied()),
            "read" => names.extend(operands),
            _ => names.extend(operands.into_iter().map(|word| {
                let name_length = word
                    .iter()
                    .position(|byte| *byte == b'=')
                    .unwrap_or(word.len());
                word[..name_length]
                    .strip_suffix(b"+")
                    .unwrap_or(&word[..name_length])
            })),
        }
    }
    names.into_iter()
}

fn is_a_name_as_written(word: &[u8]) -> bool {
    let name = &word[..word
        .iter()
        .position(|byte| *byte == b'[')
        .unwrap_or(word.len())];
    name.iter().copied().all(is_identifier_byte)
}

fn without_quotes(word: &[u8]) -> Vec<u8> {
    word.iter()
        .copied()
        .filter(|byte| !matches!(byte, b'"' | b'\'' | b'\\'))
        .collect()
}

fn push_unless_a_redirection_target<'script>(
    words: &mut Vec<&'script [u8]>,
    word: &'script [u8],
    skips_a_redirection_target: &mut bool,
) {
    if !std::mem::take(skips_a_redirection_target) {
        words.push(word);
    }
}

fn shell_words(bytes: &[u8], start: usize) -> (Vec<&[u8]>, usize) {
    let mut words: Vec<&[u8]> = Vec::new();
    let mut word_start: Option<usize> = None;
    let mut quote: Option<u8> = None;
    let mut skips_a_redirection_target = false;
    let mut index = start;
    while let Some(&byte) = bytes.get(index) {
        match quote {
            Some(b'\'') if byte == b'\'' => quote = None,
            Some(b'"') if byte == b'"' => quote = None,
            Some(b'"') if byte == b'\\' => index += 1,
            Some(_) => {}
            None => match byte {
                b'\n' | b';' | b'&' | b'|' | b')' => break,
                b'<' | b'>' => {
                    if let Some(word_start) = word_start.take() {
                        let word = &bytes[word_start..index];
                        if !word.iter().all(u8::is_ascii_digit) {
                            push_unless_a_redirection_target(
                                &mut words,
                                word,
                                &mut skips_a_redirection_target,
                            );
                        }
                    }
                    while bytes
                        .get(index + 1)
                        .is_some_and(|next| matches!(next, b'<' | b'>' | b'&' | b'|' | b'-'))
                    {
                        index += 1;
                    }
                    skips_a_redirection_target = bytes[index] != b'-';
                }
                b' ' | b'\t' => {
                    if let Some(word_start) = word_start.take() {
                        push_unless_a_redirection_target(
                            &mut words,
                            &bytes[word_start..index],
                            &mut skips_a_redirection_target,
                        );
                    }
                }
                _ => {
                    word_start.get_or_insert(index);
                    match byte {
                        b'\'' | b'"' => quote = Some(byte),
                        b'\\' => index += 1,
                        _ => {}
                    }
                }
            },
        }
        index += 1;
    }
    let end = index.min(bytes.len());
    if let Some(word_start) = word_start {
        push_unless_a_redirection_target(
            &mut words,
            &bytes[word_start..end],
            &mut skips_a_redirection_target,
        );
    }
    let blanks = bytes[start..end]
        .iter()
        .rev()
        .take_while(|byte| matches!(byte, b' ' | b'\t'))
        .count();
    (words, end - blanks)
}

fn at_command_position(bytes: &[u8], word_start: usize) -> bool {
    let before = word_start
        - bytes[..word_start]
            .iter()
            .rev()
            .take_while(|byte| matches!(byte, b' ' | b'\t'))
            .count();
    let Some(previous) = before.checked_sub(1).map(|index| bytes[index]) else {
        return true;
    };
    if matches!(
        previous,
        b'\n' | b';' | b'&' | b'|' | b'(' | b')' | b'`' | b'{' | b'!'
    ) {
        return true;
    }
    let previous_word_start = before
        - bytes[..before]
            .iter()
            .rev()
            .take_while(|byte| !matches!(byte, b' ' | b'\t' | b'\n' | b';' | b'&' | b'|'))
            .count();
    let previous_word = &bytes[previous_word_start..before];
    let is_a_keyword = WORDS_BEFORE_A_COMMAND
        .iter()
        .any(|word| word.as_bytes() == previous_word);
    (is_a_keyword || may_be_an_assignment(previous_word))
        && at_command_position(bytes, previous_word_start)
}

/// An assignment such as `LC_ALL=C` before a command sets a variable for that command. A word
/// that ends in a quote may close a quoted value with spaces, such as `A="b c"`.
fn may_be_an_assignment(word: &[u8]) -> bool {
    let name_length = word
        .iter()
        .take_while(|byte| is_identifier_byte(**byte))
        .count();
    let assigns = name_length > 0
        && !word[0].is_ascii_digit()
        && (word[name_length..].starts_with(b"=") || word[name_length..].starts_with(b"+="));
    assigns || word.ends_with(b"\"") || word.ends_with(b"'")
}

fn after_line_continuations(bytes: &[u8], mut index: usize) -> usize {
    while bytes[index..].starts_with(LINE_CONTINUATION) {
        index += LINE_CONTINUATION.len();
    }
    index
}

fn scanned_name(bytes: &[u8], start: usize) -> Option<ScannedName> {
    let first = *bytes.get(start)?;
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return None;
    }
    let mut name = String::new();
    let mut index = start;
    let mut split_by_line_continuation = false;
    loop {
        while let Some(byte) = bytes.get(index).filter(|byte| is_identifier_byte(**byte)) {
            name.push(char::from(*byte));
            index += 1;
        }
        let continued = after_line_continuations(bytes, index);
        if continued == index
            || !bytes
                .get(continued)
                .is_some_and(|byte| is_identifier_byte(*byte))
        {
            break;
        }
        split_by_line_continuation = true;
        index = continued;
    }
    Some(ScannedName {
        end: index,
        name,
        split_by_line_continuation,
    })
}

fn template_expression_ranges(script: &str) -> Vec<Range<usize>> {
    let scan = scan_template_expressions(script);
    let mut ranges: Vec<Range<usize>> = scan
        .terminated_expressions
        .iter()
        .map(|location| {
            location.delimited_span.start().to_usize()..location.delimited_span.end().to_usize()
        })
        .collect();
    if let Some(unterminated) = scan.unterminated_expression {
        ranges.push(unterminated.opening_delimiter_span.start().to_usize()..script.len());
    }
    ranges
}

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::*;

    fn forms_and_texts(script: &str) -> Vec<(ShellVariableMentionForm, &str)> {
        shell_variable_mentions_by_text(script)
            .mentions
            .into_iter()
            .map(|mention| (mention.form, &script[mention.byte_range]))
            .collect()
    }

    #[test]
    fn a_parameter_expansion_is_a_plain_expansion_of_the_name_alone() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(r#"echo "$HEAD_REF" ${HEAD_REF}x $HEAD_REFS"#),
            expected: [
                (OtherForm, "echo"),
                (PlainExpansion, "HEAD_REF"),
                (PlainExpansion, "HEAD_REF"),
                (OtherForm, "x"),
                (PlainExpansion, "HEAD_REFS"),
            ]
        );
        similar_asserts::assert_eq!(
            actual: forms_and_texts("${A:-b} ${B#x} ${#C} ${!D} ${E[0]}"),
            expected: [
                (PlainExpansion, "A"),
                (OtherForm, "b"),
                (PlainExpansion, "B"),
                (OtherForm, "x"),
                (PlainExpansion, "C"),
                (PlainExpansion, "D"),
                (PlainExpansion, "E"),
            ]
        );
    }

    #[test]
    fn a_listing_of_names_by_prefix_and_bare_words_name_the_variable_in_another_form() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts("${!A*} ${!B@} unset C; jq -n '$ENV.D'"),
            expected: [
                (OtherForm, "A"),
                (OtherForm, "B"),
                (OtherForm, "unset"),
                (OtherForm, "C"),
                (OtherForm, "jq"),
                (OtherForm, "n"),
                (PlainExpansion, "ENV"),
                (OtherForm, "D"),
            ]
        );
    }

    #[test]
    fn a_name_before_an_equals_sign_at_the_start_of_a_word_is_an_assignment() {
        use ShellVariableMentionForm::{Assignment, OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts(indoc! {r#"
                A=1
                export B+=x;C=2
                echo --flag=D
                (E=3)
            "#}),
            expected: [
                (Assignment, "A"),
                (OtherForm, "export"),
                (Assignment, "B"),
                (OtherForm, "x"),
                (Assignment, "C"),
                (OtherForm, "echo"),
                (OtherForm, "flag"),
                (OtherForm, "D"),
                (Assignment, "E"),
            ]
        );
        similar_asserts::assert_eq!(
            actual: forms_and_texts("$A=1"),
            expected: [(PlainExpansion, "A")]
        );
    }

    fn computed_name_reads_and_texts(script: &str) -> Vec<(ComputedNameRead, &str)> {
        shell_variable_mentions_by_text(script)
            .computed_name_reads
            .into_iter()
            .map(|computed| (computed.read, &script[computed.byte_range]))
            .collect()
    }

    #[test]
    fn indirect_expansions_and_commands_at_command_position_read_computed_names() {
        use ComputedNameRead::{
            CommandReadingVariablesByName, IndirectExpansion, NamesWithPrefix,
            UnsetOfAComputedName, VariableListing,
        };
        similar_asserts::assert_eq!(
            actual: computed_name_reads_and_texts(indoc! {r#"
                echo "${!name}" ${!PREFIX*} env
                if printenv; then builtin eval "$x"; fi
                export -p | sort; declare -r A=1
                unset "$name" B
                unset C
                LC_ALL=C envsubst < template.txt
                A="b c" printenv
            "#}),
            expected: [
                (IndirectExpansion, "${!name"),
                (NamesWithPrefix("PREFIX".to_owned()), "${!PREFIX*"),
                (CommandReadingVariablesByName("printenv".to_owned()), "printenv"),
                (CommandReadingVariablesByName("eval".to_owned()), "eval"),
                (VariableListing("export".to_owned()), "export -p "),
                (UnsetOfAComputedName, r#"unset "$name" B"#),
                (CommandReadingVariablesByName("envsubst".to_owned()), "envsubst"),
                (CommandReadingVariablesByName("printenv".to_owned()), "printenv"),
            ]
        );
    }

    #[test]
    fn a_command_at_the_start_of_a_case_arm_is_at_command_position() {
        use ComputedNameRead::CommandReadingVariablesByName;
        similar_asserts::assert_eq!(
            actual: computed_name_reads_and_texts("case x in x) envsubst < template.txt;; esac\n"),
            expected: [(CommandReadingVariablesByName("envsubst".to_owned()), "envsubst")]
        );
    }

    #[test]
    fn a_quoted_listing_flag_lists_the_variables() {
        use ComputedNameRead::VariableListing;
        similar_asserts::assert_eq!(
            actual: computed_name_reads_and_texts(indoc! {r#"
                export "-p" > saved.env
                declare '-p'
            "#}),
            expected: [
                (VariableListing("export".to_owned()), "export \"-p\" > saved.env"),
                (VariableListing("declare".to_owned()), "declare '-p'"),
            ]
        );
    }

    #[test]
    fn an_indirect_positional_parameter_and_a_quoted_unset_name_read_computed_names() {
        use ComputedNameRead::{IndirectExpansion, UnsetOfAComputedName};
        similar_asserts::assert_eq!(
            actual: computed_name_reads_and_texts(indoc! {r#"
                echo "${!1}"
                unset HEA"D_REF"
                unset B\C
            "#}),
            expected: [
                (IndirectExpansion, "${!1"),
                (UnsetOfAComputedName, r#"unset HEA"D_REF""#),
                (UnsetOfAComputedName, r"unset B\C"),
            ]
        );
    }

    #[test]
    fn a_quoted_or_expanded_name_that_a_builtin_assigns_is_a_computed_name() {
        use ComputedNameRead::{AssignmentToAComputedName, ImplicitAssignment};
        similar_asserts::assert_eq!(
            actual: computed_name_reads_and_texts(indoc! {r#"
                read -r HEA"D_REF" <<< changed
                read -r -p "Enter a name: " NAME
                declare "$name"=1 B=2
                local msg="a b" count+=1
                printf -v "$target" '%s' x
                printf '%s\n' HEA"D_REF"
                getopts "ab:" opt
                mapfile -t B\C < lines.txt
                read -r <<< changed HEA"D_REF"
                read -r 2> errors.log NAME
                read -r 2>&- "$key" <<< changed
                read <<< changed
                env=production
            "#}),
            expected: [
                (AssignmentToAComputedName("read".to_owned()), r#"read -r HEA"D_REF" <<< changed"#),
                (AssignmentToAComputedName("declare".to_owned()), r#"declare "$name"=1 B=2"#),
                (AssignmentToAComputedName("printf".to_owned()), r#"printf -v "$target" '%s' x"#),
                (AssignmentToAComputedName("mapfile".to_owned()), r"mapfile -t B\C < lines.txt"),
                (AssignmentToAComputedName("read".to_owned()), r#"read -r <<< changed HEA"D_REF""#),
                (AssignmentToAComputedName("read".to_owned()), r#"read -r 2>&- "$key" <<< changed"#),
                (
                    ImplicitAssignment { command: "read".to_owned(), variable: "REPLY" },
                    "read <<< changed",
                ),
            ]
        );
    }

    #[test]
    fn a_line_continuation_inside_a_name_joins_it_in_another_form() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        let script = concat!("echo $HEA\\\n", "D_REF $\\\n", "B ${C}\n");
        similar_asserts::assert_eq!(
            actual: shell_variable_mentions_by_text(script)
                .mentions
                .into_iter()
                .map(|mention| (mention.form, mention.name))
                .collect::<Vec<_>>(),
            expected: [
                (OtherForm, "echo".to_owned()),
                (OtherForm, "HEAD_REF".to_owned()),
                (OtherForm, "B".to_owned()),
                (PlainExpansion, "C".to_owned()),
            ]
        );
    }

    #[test]
    fn templates_digits_and_special_parameters_hold_no_name() {
        use ShellVariableMentionForm::{OtherForm, PlainExpansion};
        similar_asserts::assert_eq!(
            actual: forms_and_texts("${{ env.A }}$B $1 2C $$D $? ${1} ${{ env.E"),
            expected: [(PlainExpansion, "B"), (OtherForm, "D")]
        );
        similar_asserts::assert_eq!(actual: forms_and_texts("echo $"), expected: [(OtherForm, "echo")]);
    }
}
