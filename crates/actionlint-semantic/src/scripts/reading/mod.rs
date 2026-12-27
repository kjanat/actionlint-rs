mod javascript;
mod posix_shell;
mod python;
mod runner_files;
mod rust_language;

use std::ops::Range;

use crate::shells::ScriptLanguage;
use crate::shells::ShellDialect;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScriptReaderLanguage {
    PosixShell(ShellDialect),
    Python,
    JavaScript,
    Rust,
}

impl ScriptReaderLanguage {
    pub(crate) fn of_script_language(language: &ScriptLanguage) -> Option<Self> {
        Some(match language.as_str() {
            "bash" => Self::PosixShell(ShellDialect::Bash),
            "sh" => Self::PosixShell(ShellDialect::Sh),
            "python" | "python3" => Self::Python,
            "javascript" | "js" | "typescript" | "ts" | "node" | "deno" | "bun" => Self::JavaScript,
            "rust" => Self::Rust,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EnvironmentVariableAccess {
    Read,
    ReadWithEscapedSpelling,
    Set,
    OtherForm,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvironmentVariableMention {
    pub name: String,
    pub name_byte_range: Range<usize>,
    pub access: EnvironmentVariableAccess,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum UnlistedEnvironmentReadForm {
    ComputedName,
    WholeEnvironment,
    NamesWithPrefix(String),
    EvaluatedCode,
    IndirectExpansion,
    EnvironmentListingCommand,
    UnsetOfAComputedName,
    AssignmentToAComputedName(String),
    NestingDeeperThanTheReaderFollows,
    ScriptFailsToParse { message: String },
    UnclosedOpeningBracesPastTheReadingLimit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlistedEnvironmentRead {
    pub form: UnlistedEnvironmentReadForm,
    pub byte_range: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CopiedText {
    text_start: usize,
    script_start: usize,
    length: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WrittenLiteral {
    text: String,
    copied: Vec<CopiedText>,
}

impl WrittenLiteral {
    pub fn decoded(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            copied: Vec::new(),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn push(&mut self, other: &Self) {
        let offset = self.text.len();
        self.text.push_str(&other.text);
        self.copied
            .extend(other.copied.iter().map(|copied| CopiedText {
                text_start: copied.text_start + offset,
                ..*copied
            }));
    }

    pub fn push_decoded(&mut self, text: &str) {
        self.text.push_str(text);
    }

    pub fn push_copied(&mut self, script: &str, range: Range<usize>) -> Option<()> {
        let text = script.get(range.clone())?;
        self.push_piece(text, Some(range.start));
        Some(())
    }

    pub fn push_part_of(&mut self, other: &Self, range: Range<usize>) -> Option<()> {
        let text = other.text.get(range.clone())?;
        self.push_piece(
            text,
            other.script_range_of(range).map(|script| script.start),
        );
        Some(())
    }

    fn push_piece(&mut self, text: &str, script_start: Option<usize>) {
        let text_start = self.text.len();
        self.text.push_str(text);
        let Some(script_start) = script_start.filter(|_| !text.is_empty()) else {
            return;
        };
        if let Some(last) = self.copied.last_mut()
            && last.text_start + last.length == text_start
            && last.script_start + last.length == script_start
        {
            last.length += text.len();
            return;
        }
        self.copied.push(CopiedText {
            text_start,
            script_start,
            length: text.len(),
        });
    }

    pub fn script_range_of(&self, range: Range<usize>) -> Option<Range<usize>> {
        let copied = self.copied.iter().find(|copied| {
            copied.text_start <= range.start && range.end <= copied.text_start + copied.length
        })?;
        let start = copied.script_start + (range.start - copied.text_start);
        Some(start..start + range.len())
    }
}

impl std::ops::Deref for WrittenLiteral {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WrittenText {
    Literal(WrittenLiteral),
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardOutputWrite {
    pub text: WrittenText,
    pub byte_range: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RunnerFile {
    Output,
    Environment,
    State,
    StepSummary,
    Path,
}

impl RunnerFile {
    pub const ALL: [Self; 5] = [
        Self::Output,
        Self::Environment,
        Self::State,
        Self::StepSummary,
        Self::Path,
    ];

    pub fn variable_name(self) -> &'static str {
        match self {
            Self::Output => "GITHUB_OUTPUT",
            Self::Environment => "GITHUB_ENV",
            Self::State => "GITHUB_STATE",
            Self::StepSummary => "GITHUB_STEP_SUMMARY",
            Self::Path => "GITHUB_PATH",
        }
    }

    pub fn named(variable_name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|file| file.variable_name() == variable_name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunnerFileWriteMode {
    Append,
    Truncate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerFileWrite {
    pub file: RunnerFile,
    pub mode: RunnerFileWriteMode,
    pub text: WrittenText,
    pub destination_byte_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScriptReading {
    pub environment_variables: Vec<EnvironmentVariableMention>,
    pub unlisted_environment_reads: Vec<UnlistedEnvironmentRead>,
    pub standard_output: Vec<StandardOutputWrite>,
    pub runner_file_writes: Vec<RunnerFileWrite>,
}

impl ScriptReading {
    pub(crate) fn mention(
        &mut self,
        name: &str,
        name_byte_range: Range<usize>,
        access: EnvironmentVariableAccess,
    ) {
        self.environment_variables.push(EnvironmentVariableMention {
            name: name.to_owned(),
            name_byte_range,
            access,
        });
    }

    pub(crate) fn unlisted(&mut self, form: UnlistedEnvironmentReadForm, byte_range: Range<usize>) {
        self.unlisted_environment_reads
            .push(UnlistedEnvironmentRead { form, byte_range });
    }

    pub(crate) fn print(&mut self, text: WrittenText, byte_range: Range<usize>) {
        self.standard_output
            .push(StandardOutputWrite { text, byte_range });
    }

    pub(crate) fn write_runner_file(
        &mut self,
        file: RunnerFile,
        mode: RunnerFileWriteMode,
        text: WrittenText,
        destination_byte_range: Range<usize>,
    ) {
        self.runner_file_writes.push(RunnerFileWrite {
            file,
            mode,
            text,
            destination_byte_range,
        });
    }

    fn sorted(mut self) -> Self {
        self.environment_variables
            .sort_by_key(|mention| mention.name_byte_range.start);
        self.unlisted_environment_reads
            .sort_by_key(|read| read.byte_range.start);
        self
    }
}

pub fn read_script(text: &str, language: ScriptReaderLanguage) -> ScriptReading {
    let reading = match language {
        ScriptReaderLanguage::PosixShell(dialect) => posix_shell::read(text, dialect),
        ScriptReaderLanguage::Python => python::read(text),
        ScriptReaderLanguage::JavaScript => javascript::read(text),
        ScriptReaderLanguage::Rust => rust_language::read(text),
    };
    reading.sorted()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandardOutputLine {
    pub text: String,
    pub byte_range: Range<usize>,
}

/// The runner reads the output of a step line by line, and a line ends at a carriage return, a
/// line feed, or a carriage return and a line feed.
///
/// - [`StreamReader.ReadLine`][read-line]
///
/// [read-line]: https://learn.microsoft.com/en-us/dotnet/api/system.io.streamreader.readline
pub fn literal_standard_output_lines(writes: &[StandardOutputWrite]) -> Vec<StandardOutputLine> {
    let mut lines = Vec::new();
    let mut pending: Option<StandardOutputLine> = None;
    let mut after_a_carriage_return = false;
    for write in writes {
        let WrittenText::Literal(text) = &write.text else {
            return lines;
        };
        for character in text.chars() {
            let follows_a_carriage_return = after_a_carriage_return;
            after_a_carriage_return = character == '\r';
            if character == '\n' && follows_a_carriage_return {
                continue;
            }
            let line = pending.get_or_insert_with(|| StandardOutputLine {
                text: String::new(),
                byte_range: write.byte_range.clone(),
            });
            match character {
                '\r' | '\n' => lines.extend(pending.take()),
                _ => line.text.push(character),
            }
        }
    }
    lines.extend(pending);
    lines
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerFileContents {
    pub file: RunnerFile,
    pub text: String,
    pub destination_byte_range: Range<usize>,
}

pub fn literal_runner_file_contents(writes: &[RunnerFileWrite]) -> Vec<RunnerFileContents> {
    let mut contents: Vec<(RunnerFile, Option<String>, Range<usize>)> = Vec::new();
    for write in writes {
        let index = match contents.iter().position(|(file, ..)| *file == write.file) {
            Some(index) => index,
            None => {
                contents.push((
                    write.file,
                    Some(String::new()),
                    write.destination_byte_range.clone(),
                ));
                contents.len() - 1
            }
        };
        let (_, known_text, destination_byte_range) = &mut contents[index];
        if write.mode == RunnerFileWriteMode::Truncate {
            *known_text = Some(String::new());
            *destination_byte_range = write.destination_byte_range.clone();
        }
        match (&write.text, known_text) {
            (WrittenText::Literal(text), Some(known)) => known.push_str(text),
            (WrittenText::Unknown, known) => *known = None,
            (WrittenText::Literal(_), None) => {}
        }
    }
    contents
        .into_iter()
        .filter_map(|(file, text, destination_byte_range)| {
            Some(RunnerFileContents {
                file,
                text: text?,
                destination_byte_range,
            })
        })
        .collect()
}
