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

pub(crate) fn shell_variable_mentions_by_text(script: &str) -> Vec<ShellVariableMention> {
    let template_ranges = template_expression_ranges(script);
    let bytes = script.as_bytes();
    let mut mentions = Vec::new();
    let mut mention = |name_range: Range<usize>, form| {
        mentions.push(ShellVariableMention {
            name: script[name_range.clone()].to_owned(),
            byte_range: name_range,
            form,
        });
    };
    let mut index = 0;
    while index < bytes.len() {
        if let Some(range) = template_ranges.iter().find(|range| range.start == index) {
            index = range.end;
            continue;
        }
        let byte = bytes[index];
        if byte == b'$' {
            index = match bytes.get(index + 1) {
                Some(b'$') => index + 2,
                Some(b'{') => {
                    let after_brace = index + 2;
                    let prefixed = matches!(bytes.get(after_brace), Some(b'#' | b'!'));
                    let name_start = after_brace + usize::from(prefixed);
                    match identifier_end(bytes, name_start) {
                        Some(name_end) => {
                            let lists_names_with_this_prefix = bytes.get(after_brace)
                                == Some(&b'!')
                                && matches!(bytes.get(name_end), Some(b'*' | b'@'));
                            mention(
                                name_start..name_end,
                                if lists_names_with_this_prefix {
                                    ShellVariableMentionForm::OtherForm
                                } else {
                                    ShellVariableMentionForm::PlainExpansion
                                },
                            );
                            name_end
                        }
                        None => after_brace,
                    }
                }
                Some(_) => match identifier_end(bytes, index + 1) {
                    Some(name_end) => {
                        mention(
                            index + 1..name_end,
                            ShellVariableMentionForm::PlainExpansion,
                        );
                        name_end
                    }
                    None => index + 1,
                },
                None => index + 1,
            };
            continue;
        }
        if !is_identifier_byte(byte) {
            index += 1;
            continue;
        }
        let run_end = index
            + bytes[index..]
                .iter()
                .take_while(|byte| is_identifier_byte(**byte))
                .count();
        if !byte.is_ascii_digit() {
            let starts_a_word = index == 0
                || matches!(
                    bytes[index - 1],
                    b' ' | b'\t' | b'\n' | b'\r' | b';' | b'&' | b'|' | b'(' | b'`'
                );
            let rest = &bytes[run_end..];
            let assigns = starts_a_word && (rest.starts_with(b"=") || rest.starts_with(b"+="));
            mention(
                index..run_end,
                if assigns {
                    ShellVariableMentionForm::Assignment
                } else {
                    ShellVariableMentionForm::OtherForm
                },
            );
        }
        index = run_end;
    }
    mentions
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

fn identifier_end(bytes: &[u8], start: usize) -> Option<usize> {
    let first = *bytes.get(start)?;
    if !(first.is_ascii_alphabetic() || first == b'_') {
        return None;
    }
    Some(
        start
            + bytes[start..]
                .iter()
                .take_while(|byte| is_identifier_byte(**byte))
                .count(),
    )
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
