use std::ops::Range;

use super::{RunnerFile, RunnerFileWriteMode, ScriptReading, WrittenText};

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
                WrittenText::Literal(String::new())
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
            text.push('\n');
            WrittenText::Literal(text)
        }
        WrittenText::Unknown => WrittenText::Unknown,
    }
}

pub(crate) fn joined_literals(
    parts: impl IntoIterator<Item = WrittenText>,
    separator: &str,
) -> WrittenText {
    let mut joined = Vec::new();
    for part in parts {
        match part {
            WrittenText::Literal(text) => joined.push(text),
            WrittenText::Unknown => return WrittenText::Unknown,
        }
    }
    WrittenText::Literal(joined.join(separator))
}

const WRITING_CALL_NAME_PARTS: [&str; 12] = [
    "write", "append", "put", "print", "copy", "move", "rename", "dump", "save", "truncate",
    "seek", "rewind",
];

/// A call whose name says that it writes, such as `copyFileSync` or `seek`, writes text that the
/// reader cannot know when it receives a runner file.
pub(crate) fn names_a_writing_call(name: &str) -> bool {
    let lowercase = name.to_ascii_lowercase();
    WRITING_CALL_NAME_PARTS
        .iter()
        .any(|part| lowercase.contains(part))
}

pub(crate) fn is_a_standard_stream(name: &str) -> bool {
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
        let template_ranges = crate::run_script_variables::template_ranges(script);
        let mut bytes = script.as_bytes().to_vec();
        for range in &template_ranges {
            if let Some(template) = bytes.get_mut(range.clone()) {
                template.fill(b'_');
            }
        }
        Self {
            text: String::from_utf8(bytes).unwrap_or_else(|_| script.to_owned()),
            template_ranges,
        }
    }

    pub(crate) fn holds_a_template(&self, range: &Range<usize>) -> bool {
        self.template_ranges
            .iter()
            .any(|template| template.start < range.end && range.start < template.end)
    }
}
