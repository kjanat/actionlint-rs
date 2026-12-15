mod csharp;
mod go_language;
mod javascript;
mod perl;
mod php;
mod posix_shell;
mod posix_shell_variables;
mod powershell;
mod python;
mod ruby;
mod rust_language;
mod source_tokens;
mod windows_command_prompt;

use std::ops::Range;

use actionlint_shell_command_analysis::ScriptLanguage;
use actionlint_shell_command_analysis::ShellDialect;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScriptReaderLanguage {
    PosixShell(ShellDialect),
    PowerShell,
    Python,
    JavaScript,
    Ruby,
    Perl,
    Php,
    Rust,
    Go,
    CSharp,
    WindowsCommandPrompt,
}

impl ScriptReaderLanguage {
    pub fn of_script_language(language: &ScriptLanguage) -> Option<Self> {
        Some(match language.as_str() {
            "bash" => Self::PosixShell(ShellDialect::Bash),
            "sh" => Self::PosixShell(ShellDialect::Sh),
            "pwsh" | "powershell" => Self::PowerShell,
            "python" | "python3" => Self::Python,
            "javascript" | "js" | "typescript" | "ts" | "node" | "deno" | "bun" => Self::JavaScript,
            "ruby" => Self::Ruby,
            "perl" => Self::Perl,
            "php" => Self::Php,
            "rust" => Self::Rust,
            "go" | "golang" => Self::Go,
            "csharp" | "c#" | "cs" => Self::CSharp,
            "cmd" => Self::WindowsCommandPrompt,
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
    NestingDeeperThanTheReaderFollows,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlistedEnvironmentRead {
    pub form: UnlistedEnvironmentReadForm,
    pub byte_range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WrittenText {
    Literal(String),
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
        ScriptReaderLanguage::PowerShell => powershell::read(text),
        ScriptReaderLanguage::Python => python::read(text),
        ScriptReaderLanguage::JavaScript => javascript::read(text),
        ScriptReaderLanguage::Ruby => ruby::read(text),
        ScriptReaderLanguage::Perl => perl::read(text),
        ScriptReaderLanguage::Php => php::read(text),
        ScriptReaderLanguage::Rust => rust_language::read(text),
        ScriptReaderLanguage::Go => go_language::read(text),
        ScriptReaderLanguage::CSharp => csharp::read(text),
        ScriptReaderLanguage::WindowsCommandPrompt => windows_command_prompt::read(text),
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
