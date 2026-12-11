use actionlint_plugin_sdk::types::{
    Fix, FixApplicability, RunScript, SourceSegmentKind, Span, TextEdit,
};

use crate::shellcheck_diagnosis::ScriptReplacement;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScalarStyle {
    Plain,
    SingleQuoted,
    DoubleQuoted,
    Block,
}

impl ScalarStyle {
    fn of(document_text: &str, value_start: u32) -> Option<Self> {
        let start = usize::try_from(value_start).ok()?;
        Some(match document_text.get(start..)?.chars().next()? {
            '\'' => Self::SingleQuoted,
            '"' => Self::DoubleQuoted,
            '|' | '>' => Self::Block,
            _ => Self::Plain,
        })
    }

    /// The text to write in the scalar so that YAML reads `text`.
    ///
    /// A double-quoted scalar escapes `"` and `\`, and a single-quoted scalar doubles `'`. A plain
    /// scalar ends at `: ` and starts a comment at ` #`, and its first character must start no
    /// other node.
    fn written(self, text: &str, at_value_start: bool) -> Option<String> {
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
                let ends_the_scalar =
                    text.contains(": ") || text.contains(" #") || text.ends_with(':');
                (!starts_another_node && !ends_the_scalar).then(|| text.to_owned())
            }
        }
    }
}

/// The document span of `start..end` of the script text, when both ends lie in one segment that
/// the document holds verbatim.
fn exact_document_span(script: &RunScript, start: u32, end: u32) -> Option<Span> {
    let segment = script.segments.iter().find(|segment| {
        segment.kind == SourceSegmentKind::Copied
            && segment.text.start <= start
            && end <= segment.text.end
    })?;
    Some(Span {
        start: segment.document.start + (start - segment.text.start),
        end: segment.document.start + (end - segment.text.start),
    })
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
            let span = exact_document_span(
                script,
                u32::try_from(replacement.byte_range.start).ok()?,
                u32::try_from(replacement.byte_range.end).ok()?,
            )?;
            Some(TextEdit {
                replacement: style
                    .written(&replacement.text, span.start == first_document_offset)?,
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
    use actionlint_plugin_sdk::types::{
        EnvironmentNames, RunnerPlatform, ShellCommand, ShellOrigin, SourceSegment, TextRange,
    };

    use super::*;

    fn segment(text: (u32, u32), document: (u32, u32), kind: SourceSegmentKind) -> SourceSegment {
        SourceSegment {
            text: TextRange {
                start: text.0,
                end: text.1,
            },
            document: Span {
                start: document.0,
                end: document.1,
            },
            kind,
        }
    }

    #[test]
    fn a_replacement_maps_only_inside_one_segment_that_the_document_holds_verbatim() {
        let script = RunScript {
            step: Span { start: 0, end: 30 },
            span: Span { start: 9, end: 22 },
            text: "echo\tx $a".to_owned(),
            segments: vec![
                segment((0, 4), (10, 14), SourceSegmentKind::Copied),
                segment((4, 5), (14, 16), SourceSegmentKind::EscapeSequence),
                segment((5, 10), (16, 21), SourceSegmentKind::Copied),
            ],
            templates: Vec::new(),
            language: "bash".to_owned(),
            shell: ShellCommand {
                command_line: "bash".to_owned(),
                origin: ShellOrigin::RunnerDefault,
                interpreter: "bash".to_owned(),
                sh_family: None,
            },
            platform: RunnerPlatform::LinuxOrMacos,
            environment: EnvironmentNames {
                names: Vec::new(),
                complete: true,
            },
        };
        let span = |start, end| {
            exact_document_span(&script, start, end).map(|span| (span.start, span.end))
        };
        similar_asserts::assert_eq!(
            actual: [span(1, 3), span(4, 4), span(4, 5), span(3, 6), span(8, 10), span(10, 10)],
            expected: [
                Some((11, 13)),
                Some((14, 14)),
                None,
                None,
                Some((19, 21)),
                Some((21, 21)),
            ]
        );
    }

    #[test]
    fn a_replacement_is_written_for_its_scalar_style_or_dropped() {
        let written = |style: ScalarStyle, text: &str, at_value_start: bool| {
            style.written(text, at_value_start)
        };
        similar_asserts::assert_eq!(
            actual: [
                written(ScalarStyle::Plain, "\"", false),
                written(ScalarStyle::Plain, "\"", true),
                written(ScalarStyle::Plain, " # x", false),
                written(ScalarStyle::DoubleQuoted, "\"a\\", false),
                written(ScalarStyle::SingleQuoted, "'", false),
                written(ScalarStyle::Block, "\"", true),
                written(ScalarStyle::Block, "a\nb", false),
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
    }
}
