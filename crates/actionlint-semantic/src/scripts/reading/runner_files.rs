use std::ops::Range;

use crate::scripts::variables::mask_templates;
use crate::scripts::variables::template_ranges;
use crate::scripts::variables::templates_in_range;

use super::RunnerFile;
use super::RunnerFileWriteMode;
use super::ScriptReading;
use super::WrittenLiteral;
use super::WrittenText;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunnerFileReference {
    Path(RunnerFile),
    OpenHandle(RunnerFile),
}

impl RunnerFileReference {
    pub(crate) fn file(self) -> RunnerFile {
        match self {
            Self::Path(file) | Self::OpenHandle(file) => file,
        }
    }
}

/// A variable that holds the path of a runner file or a handle open on one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RunnerFileBinding {
    pub(crate) reference: RunnerFileReference,
    pub(crate) bound_under_a_condition: bool,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct RunnerFileBindings {
    bindings: Vec<(String, RunnerFileBinding)>,
}

impl RunnerFileBindings {
    pub(crate) fn bind(&mut self, variable: &str, binding: RunnerFileBinding) {
        self.unbind(variable);
        self.bindings.push((variable.to_owned(), binding));
    }

    pub(crate) fn unbind(&mut self, variable: &str) {
        self.bindings.retain(|(bound, _)| bound != variable);
    }

    pub(crate) fn lookup(&self, variable: &str) -> Option<RunnerFileBinding> {
        self.bindings
            .iter()
            .find(|(bound, _)| bound == variable)
            .map(|(_, binding)| *binding)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpenMode {
    ReadOnly,
    Write(RunnerFileWriteMode),
    /// `r+` writes over the start of the file, and a computed mode is unknown until run time.
    UnknownWrites,
}

/// Python `open` reads the mode as letters: `a` appends, `w` and `x` truncate, and `+` writes
/// without truncating.
///
/// - [Python `open`][open]
///
/// [open]: https://docs.python.org/3/library/functions.html#open
pub(crate) fn open_mode_of_letters(letters: &str) -> OpenMode {
    if letters.contains('a') {
        OpenMode::Write(RunnerFileWriteMode::Append)
    } else if letters.contains('w') || letters.contains('x') {
        OpenMode::Write(RunnerFileWriteMode::Truncate)
    } else if letters.contains('+') {
        OpenMode::UnknownWrites
    } else {
        OpenMode::ReadOnly
    }
}

/// Opening a runner file for writing without appending empties it.
pub(crate) fn bind_opened_file(
    reading: &mut ScriptReading,
    bindings: &mut RunnerFileBindings,
    handle: &str,
    file: RunnerFile,
    mode: OpenMode,
    known: bool,
    range: Range<usize>,
) {
    let binding = RunnerFileBinding {
        reference: RunnerFileReference::OpenHandle(file),
        bound_under_a_condition: !known,
    };
    match mode {
        OpenMode::ReadOnly => bindings.unbind(handle),
        OpenMode::Write(RunnerFileWriteMode::Append) => bindings.bind(handle, binding),
        OpenMode::Write(RunnerFileWriteMode::Truncate) => {
            let text = if known {
                WrittenText::Literal(WrittenLiteral::default())
            } else {
                WrittenText::Unknown
            };
            reading.write_runner_file(file, RunnerFileWriteMode::Truncate, text, range);
            bindings.bind(handle, binding);
        }
        OpenMode::UnknownWrites => {
            reading.write_runner_file(
                file,
                RunnerFileWriteMode::Append,
                WrittenText::Unknown,
                range,
            );
            bindings.bind(handle, binding);
        }
    }
}

pub(crate) fn known_or_unknown(text: WrittenText, known: bool) -> WrittenText {
    if known { text } else { WrittenText::Unknown }
}

pub(crate) fn with_newline(text: WrittenText) -> WrittenText {
    match text {
        WrittenText::Literal(mut text) => {
            text.push_decoded("\n");
            WrittenText::Literal(text)
        }
        WrittenText::Unknown => WrittenText::Unknown,
    }
}

pub(crate) fn join_literals(
    parts: impl IntoIterator<Item = WrittenText>,
    separator: &str,
) -> WrittenText {
    let mut joined = WrittenLiteral::default();
    for (index, part) in parts.into_iter().enumerate() {
        let WrittenText::Literal(text) = part else {
            return WrittenText::Unknown;
        };
        if index > 0 {
            joined.push_decoded(separator);
        }
        joined.push(&text);
    }
    WrittenText::Literal(joined)
}

fn simple_escape(escaped: char) -> Option<char> {
    match escaped {
        'n' => Some('\n'),
        't' => Some('\t'),
        'r' => Some('\r'),
        '0' => Some('\0'),
        '\\' | '\'' | '"' | '`' => Some(escaped),
        _ => None,
    }
}

pub(crate) fn quoted_literal(script: &str, range: Range<usize>, value: &str) -> WrittenLiteral {
    let Some(raw) = script.get(range.clone()) else {
        return WrittenLiteral::decoded(value);
    };
    let quote_length = if raw.starts_with("\"\"\"") || raw.starts_with("'''") {
        3
    } else if raw.starts_with(['\'', '"', '`']) {
        1
    } else {
        return WrittenLiteral::decoded(value);
    };
    let Some(inner) = raw.get(quote_length..raw.len().saturating_sub(quote_length)) else {
        return WrittenLiteral::decoded(value);
    };
    let inner_start = range.start + quote_length;
    let mut literal = WrittenLiteral::default();
    let mut offset = 0;
    let mut rest = value;
    while let Some(value_character) = rest.chars().next() {
        let width = value_character.len_utf8();
        let source_character = inner[offset..].chars().next();
        let escaped = (source_character == Some('\\'))
            .then(|| inner[offset + 1..].chars().next())
            .flatten();
        match (source_character, escaped.and_then(simple_escape)) {
            (Some('\\'), Some(decoded)) if decoded == value_character => {
                literal.push_decoded(&rest[..width]);
                offset += 1 + escaped.map_or(0, char::len_utf8);
            }
            (Some(source), None) if source == value_character && source != '\\' => {
                literal.push_copied(&rest[..width], inner_start + offset);
                offset += width;
            }
            _ => {
                literal.push_decoded(rest);
                return literal;
            }
        }
        rest = &rest[width..];
    }
    literal
}

const WRITING_CALL_NAME_PARTS: [&str; 12] = [
    "write", "append", "put", "print", "copy", "move", "rename", "dump", "save", "truncate",
    "seek", "rewind",
];

/// A call whose name says that it writes, such as `copyFileSync` or `seek`, writes text that the
/// reader cannot know when it receives a runner file.
pub(crate) fn names_writing_call(name: &str) -> bool {
    let lowercase = name.to_ascii_lowercase();
    WRITING_CALL_NAME_PARTS
        .iter()
        .any(|part| lowercase.contains(part))
}

pub(crate) fn is_standard_stream(name: &str) -> bool {
    matches!(name, "stdout" | "stderr")
}

/// The byte ranges of the `${{ }}` templates of a run script, and the script with each template
/// byte replaced by `_`, which every reader parses as part of an identifier.
pub(crate) struct TemplateMaskedScript {
    pub(crate) text: String,
    pub(crate) template_ranges: Vec<Range<usize>>,
}

impl TemplateMaskedScript {
    pub(crate) fn of(script: &str) -> Self {
        let template_ranges = template_ranges(script);
        Self {
            text: mask_templates(script, &template_ranges, b'_'),
            template_ranges,
        }
    }

    pub(crate) fn holds_template(&self, range: &Range<usize>) -> bool {
        !templates_in_range(&self.template_ranges, range).is_empty()
    }
}
