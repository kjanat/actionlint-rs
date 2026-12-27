use actionlint_sdk::types::Fix;
use actionlint_sdk::types::FixApplicability;
use actionlint_sdk::types::RunScript;
use actionlint_sdk::types::TextEdit;

use crate::rshellcheck_run::ScriptReplacement;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScalarStyle {
    Plain,
    SingleQuoted,
    DoubleQuoted,
    Block,
}

impl ScalarStyle {
    /// A YAML node starts with its properties, an anchor `&name` and a tag `!tag` in any order,
    /// and the scalar indicator follows them, also after a comment and a line break.
    fn of(document_text: &str, node_start: u32) -> Option<Self> {
        let mut rest = document_text.get(usize::try_from(node_start).ok()?..)?;
        loop {
            if rest.starts_with(['&', '!']) {
                let property_end = rest.find(char::is_whitespace)?;
                rest = rest[property_end..].trim_start();
            } else if rest.starts_with('#') {
                let line_end = rest.find('\n')?;
                rest = rest[line_end..].trim_start();
            } else {
                break;
            }
        }
        Some(match rest.chars().next()? {
            '\'' => Self::SingleQuoted,
            '"' => Self::DoubleQuoted,
            '|' | '>' => Self::Block,
            _ => Self::Plain,
        })
    }

    /// The text to write in the scalar so that YAML reads `text`.
    ///
    /// A double-quoted scalar escapes `"` and `\`, and a single-quoted scalar doubles `'`. A plain
    /// scalar ends at `: ` and starts a comment at ` #`, also where the edit meets the characters
    /// beside it, and inside a flow collection it ends at `,`, `[`, `]`, `{` and `}`. Its first
    /// character must start no other node.
    fn scalar_text(
        self,
        text: &str,
        at_value_start: bool,
        beside: (Option<char>, Option<char>),
    ) -> Option<String> {
        if text.contains(['\n', '\r']) {
            return None;
        }
        match self {
            Self::Block => Some(text.to_owned()),
            Self::DoubleQuoted => Some(text.replace('\\', "\\\\").replace('"', "\\\"")),
            Self::SingleQuoted => Some(text.replace('\'', "''")),
            Self::Plain => {
                let starts_another_node = at_value_start
                    && text.starts_with([
                        '"', '\'', '[', ']', '{', '}', '>', '|', '*', '&', '!', '%', '@', '`', ',',
                        '?', ':', '-', '#',
                    ]);
                let (previous, next) = beside;
                let joined: String = previous
                    .into_iter()
                    .chain(text.chars())
                    .chain(next)
                    .collect();
                let ends_the_scalar = joined.contains(": ")
                    || joined.contains(":\t")
                    || joined.contains(" #")
                    || joined.contains("\t#")
                    || (next.is_none_or(char::is_whitespace) && joined.ends_with(':'))
                    || text.contains([',', '[', ']', '{', '}']);
                (!starts_another_node && !ends_the_scalar).then(|| text.to_owned())
            }
        }
    }
}

pub(crate) fn shellcheck_fix(
    script: &RunScript,
    document_text: &str,
    code: i64,
    replacements: &[ScriptReplacement],
) -> Option<Fix> {
    let style = ScalarStyle::of(document_text, script.span.start)?;
    let first_document_offset = script
        .segments
        .first()
        .map(|segment| segment.document.start)?;
    let edits = replacements
        .iter()
        .map(|replacement| {
            let span = script.exact_document_span(
                u32::try_from(replacement.byte_range.start).ok()?,
                u32::try_from(replacement.byte_range.end).ok()?,
            )?;
            let start = usize::try_from(span.start).ok()?;
            let end = usize::try_from(span.end).ok()?;
            let beside = (
                document_text.get(..start)?.chars().next_back(),
                document_text.get(end..)?.chars().next(),
            );
            Some(TextEdit {
                replacement: style.scalar_text(
                    &replacement.text,
                    span.start == first_document_offset,
                    beside,
                )?,
                span,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Fix {
        title: format!("Apply the ShellCheck fix of SC{code}"),
        applicability: FixApplicability::NeedsReview,
        edits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacement_fits_its_scalar_style_or_drops() {
        let scalar_text = |style: ScalarStyle, text: &str, at_value_start: bool| {
            style.scalar_text(text, at_value_start, (Some('a'), Some('b')))
        };
        let plain_beside = |text: &str, previous: char, next: char| {
            ScalarStyle::Plain.scalar_text(text, false, (Some(previous), Some(next)))
        };
        similar_asserts::assert_eq!(
            actual: [
                scalar_text(ScalarStyle::Plain, "\"", false),
                scalar_text(ScalarStyle::Plain, "\"", true),
                scalar_text(ScalarStyle::Plain, " # x", false),
                scalar_text(ScalarStyle::DoubleQuoted, "\"a\\", false),
                scalar_text(ScalarStyle::SingleQuoted, "'", false),
                scalar_text(ScalarStyle::Block, "\"", true),
                scalar_text(ScalarStyle::Block, "a\nb", false),
            ],
            expected: [
                Some("\"".to_owned()),
                None,
                None,
                Some("\\\"a\\\\".to_owned()),
                Some("''".to_owned()),
                Some("\"".to_owned()),
                None,
            ]
        );
        similar_asserts::assert_eq!(
            actual: [
                plain_beside("", ' ', '#'),
                plain_beside("", ':', ' '),
                plain_beside("\"", ' ', '$'),
                plain_beside("x,", ' ', 'y'),
            ],
            expected: [None, None, Some("\"".to_owned()), None]
        );
    }

    #[test]
    fn scalar_style_follows_node_anchor_tag_and_comment() {
        similar_asserts::assert_eq!(
            actual: [
                "\"echo $file\"",
                "&script \"echo $file\"",
                "!!str 'echo $file'",
                "&script !!str |",
                "&script echo $file",
                concat!("&script # reusable command\n", "  \"echo $file\""),
            ]
            .map(|value| ScalarStyle::of(value, 0)),
            expected: [
                Some(ScalarStyle::DoubleQuoted),
                Some(ScalarStyle::DoubleQuoted),
                Some(ScalarStyle::SingleQuoted),
                Some(ScalarStyle::Block),
                Some(ScalarStyle::Plain),
                Some(ScalarStyle::DoubleQuoted),
            ]
        );
    }
}
