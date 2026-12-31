//! Effective invocation and provenance of run steps.
use crate::*;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Interpreter {
    Bash,
    Sh,
    Cmd,
    Pwsh,
    PowerShell,
    Python,
    Custom(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialect {
    Bash,
    Posix,
    Batch,
    PowerShell,
    Python,
    Other(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShellOption {
    Errexit,
    Pipefail,
    Profiles,
    RcFile,
    Other(String),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delivery {
    TemporaryFile { extension: String },
    Stdin,
    Argument,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExitBehavior {
    LastCommand,
    ExitOnError,
    StopAndPropagateNativeExit,
    InterpreterDefined,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptEdit {
    Prepend(String),
    Append(String),
    NormalizeCrLf,
}

/// The template preserves quoting. Arguments record the actual argument
/// vector only when known, including custom interpreters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellInvocation {
    pub interpreter: Interpreter,
    pub dialect: Option<Dialect>,
    pub template: String,
    pub arguments: Option<Vec<String>>,
    pub enabled: Vec<ShellOption>,
    pub disabled: Vec<ShellOption>,
    pub delivery: Delivery,
    pub exit: ExitBehavior,
    pub edits: Vec<ScriptEdit>,
}
impl ShellInvocation {
    pub fn custom(executable: &str, template: &str) -> Self {
        Self {
            interpreter: Interpreter::Custom(executable.into()),
            dialect: None,
            template: template.into(),
            arguments: None,
            enabled: vec![],
            disabled: vec![],
            delivery: Delivery::TemporaryFile {
                extension: String::new(),
            },
            exit: ExitBehavior::InterpreterDefined,
            edits: vec![],
        }
    }

    /// Custom arguments replace the runner's default options. The interpreter
    /// still determines the file extension and the runner's script edits.
    fn set_template(&mut self, template: &str) {
        self.template = template.into();
        self.arguments = None;
        self.enabled.clear();
        self.disabled.clear();
        if self.exit == ExitBehavior::ExitOnError {
            self.exit = ExitBehavior::InterpreterDefined;
        }
    }

    fn builtin(interpreter: Interpreter, explicit: bool) -> Self {
        use ShellOption::Errexit;
        use ShellOption::Pipefail;
        use ShellOption::Profiles;
        use ShellOption::RcFile;
        let mut shell = Self::custom("", "");
        let (dialect, extension, args, exit) = match &interpreter {
            Interpreter::Bash if explicit => {
                shell.enabled.extend([Errexit, Pipefail]);
                shell.disabled.extend([Profiles, RcFile]);
                (
                    Dialect::Bash,
                    ".sh",
                    vec!["--noprofile", "--norc", "-e", "-o", "pipefail", "{0}"],
                    ExitBehavior::ExitOnError,
                )
            }
            Interpreter::Bash | Interpreter::Sh => {
                shell.enabled.push(Errexit);
                (
                    if interpreter == Interpreter::Bash {
                        Dialect::Bash
                    } else {
                        Dialect::Posix
                    },
                    ".sh",
                    vec!["-e", "{0}"],
                    ExitBehavior::ExitOnError,
                )
            }
            Interpreter::Pwsh | Interpreter::PowerShell => {
                shell.edits.extend([
                    ScriptEdit::Prepend("$ErrorActionPreference = 'stop'".into()),
                    ScriptEdit::Append(r"if ((Test-Path -LiteralPath variable:\LASTEXITCODE)) { exit $LASTEXITCODE }".into()),
                ]);
                (
                    Dialect::PowerShell,
                    ".ps1",
                    vec!["-command", ". '{0}'"],
                    ExitBehavior::StopAndPropagateNativeExit,
                )
            }
            Interpreter::Cmd => {
                shell.edits.push(ScriptEdit::Prepend("@echo off".into()));
                (
                    Dialect::Batch,
                    ".cmd",
                    vec!["/D", "/E:ON", "/V:OFF", "/S", "/C", r#"CALL "{0}""#],
                    ExitBehavior::LastCommand,
                )
            }
            Interpreter::Python => (
                Dialect::Python,
                ".py",
                vec!["{0}"],
                ExitBehavior::InterpreterDefined,
            ),
            Interpreter::Custom(_) => unreachable!("built-in interpreter"),
        };
        shell.template = match interpreter {
            Interpreter::Pwsh | Interpreter::PowerShell => r#"-command ". '{0}'""#.into(),
            Interpreter::Cmd => r#"/D /E:ON /V:OFF /S /C "CALL "{0}"""#.into(),
            Interpreter::Bash | Interpreter::Sh | Interpreter::Python => args.join(" "),
            Interpreter::Custom(_) => unreachable!("built-in interpreter"),
        };
        shell.dialect = Some(dialect);
        shell.interpreter = interpreter;
        shell.arguments = Some(args.into_iter().map(str::to_owned).collect());
        shell.delivery = Delivery::TemporaryFile {
            extension: extension.into(),
        };
        shell.exit = exit;
        shell
    }
}
#[derive(Clone, Debug)]
pub enum ShellResolution {
    /// The invocation template is known. Executable availability is separate.
    Selected(ShellInvocation),
    /// A differently cased executable can have a built-in argument template
    /// but require a distinct PATH lookup in the process namespace.
    UnverifiedSpelling {
        requested: String,
        builtin: Interpreter,
    },
    /// In preference order. The runner tries a fallback if lookup fails.
    Alternatives {
        candidates: Vec<ShellInvocation>,
        /// Lookup can fail when neither interpreter is established as present.
        missing_fallback: Option<Interpreter>,
    },
    Missing(Interpreter),
    Computed,
    UnknownPlatform,
    Unsupported(String),
    MissingDeclaration,
}
#[derive(Debug)]
pub struct EffectiveShell<'a> {
    pub origin: Shell<'a>,
    pub resolution: ShellResolution,
}

impl<'a> AtStep<'a> {
    /// An observed selection on this operation takes precedence over defaults.
    /// The caller can still inspect the declaration that led to that selection.
    pub fn effective_shell(&self) -> Option<EffectiveShell<'a>> {
        let origin = self.shell()?;
        let row = self.execution().scenario();
        if let Some(resolution) = row.shell_invocations.get(&self.id()) {
            return Some(EffectiveShell {
                origin,
                resolution: resolution.clone(),
            });
        }
        let process = self.process();
        let available = |i: &Interpreter| process.namespace()?.shells.get(i).copied();
        let builtin = |i, explicit| {
            let mut invocation = ShellInvocation::builtin(i, explicit);
            if row.runner.os == Some(Os::Windows) {
                invocation.edits.push(ScriptEdit::NormalizeCrLf);
            }
            invocation
        };
        let single = |i, explicit| {
            if available(&i) == Some(AvailabilityOnPath::Missing) {
                ShellResolution::Missing(i)
            } else {
                ShellResolution::Selected(builtin(i, explicit))
            }
        };
        let declared = |requested: &str, interpreter: Interpreter| {
            if requested == interpreter.executable() {
                return single(interpreter, true);
            }
            // ScriptHandlerHelpers recognizes argument templates without
            // regard to case. Its script prelude switch compares exactly.
            let resolution =
                if process.namespace().and_then(|n| n.case) == Some(CaseSensitivity::Insensitive) {
                    single(interpreter, true)
                } else {
                    let exact = Interpreter::Custom(requested.into());
                    match available(&exact) {
                        Some(AvailabilityOnPath::Missing) => ShellResolution::Missing(exact),
                        Some(AvailabilityOnPath::Available) => {
                            let mut invocation = builtin(interpreter, true);
                            invocation.interpreter = exact;
                            ShellResolution::Selected(invocation)
                        }
                        None => ShellResolution::UnverifiedSpelling {
                            requested: requested.into(),
                            builtin: interpreter,
                        },
                    }
                };
            let ShellResolution::Selected(mut invocation) = resolution else {
                return resolution;
            };
            invocation
                .edits
                .retain(|edit| matches!(edit, ScriptEdit::NormalizeCrLf));
            if invocation.exit == ExitBehavior::StopAndPropagateNativeExit {
                invocation.exit = ExitBehavior::InterpreterDefined;
            }
            ShellResolution::Selected(invocation)
        };
        let default = |primary, fallback| match available(&primary) {
            Some(AvailabilityOnPath::Available) => single(primary, false),
            Some(AvailabilityOnPath::Missing) => single(fallback, false),
            None => {
                let mut available_shells = vec![builtin(primary, false)];
                let status = available(&fallback);
                if status != Some(AvailabilityOnPath::Missing) {
                    available_shells.push(builtin(fallback.clone(), false));
                }
                ShellResolution::Alternatives {
                    candidates: available_shells,
                    missing_fallback: (status != Some(AvailabilityOnPath::Available))
                        .then_some(fallback),
                }
            }
        };
        let resolution = match &origin {
            Shell::UnixDefault => default(Interpreter::Bash, Interpreter::Sh),
            Shell::WindowsDefault => default(Interpreter::Pwsh, Interpreter::PowerShell),
            Shell::ContainerSh(_) => single(Interpreter::Sh, false),
            Shell::Undetermined(_) => ShellResolution::UnknownPlatform,
            Shell::MissingCompositeShell => ShellResolution::MissingDeclaration,
            Shell::UndeterminedContainer(_)
            | Shell::ComputedContainer(_)
            | Shell::ComputedDefaults(..) => ShellResolution::Computed,
            Shell::Declared(_, token) => match &token.value {
                Text::Expression(_) | Text::Template(_) => ShellResolution::Computed,
                Text::Literal(s) => {
                    let (exe, template) = s
                        .split_once(char::is_whitespace)
                        .map_or((s.as_str(), None), |(exe, args)| (exe, Some(args)));
                    let interpreter = Interpreter::named(exe);
                    if exe.is_empty() || template.is_some_and(|args| !args.contains("{0}")) {
                        ShellResolution::Unsupported(s.clone())
                    } else if let Some(interpreter) = interpreter {
                        let mut resolution = declared(exe, interpreter);
                        if let (ShellResolution::Selected(invocation), Some(template)) =
                            (&mut resolution, template)
                        {
                            invocation.set_template(template);
                        }
                        resolution
                    } else if let Some(template) = template {
                        let invocation = ShellInvocation::custom(exe, template);
                        if available(&invocation.interpreter) == Some(AvailabilityOnPath::Missing) {
                            ShellResolution::Missing(invocation.interpreter)
                        } else {
                            ShellResolution::Selected(invocation)
                        }
                    } else {
                        ShellResolution::Unsupported(s.clone())
                    }
                }
            },
        };
        Some(EffectiveShell { origin, resolution })
    }
}

impl Interpreter {
    fn named(executable: &str) -> Option<Self> {
        [
            Self::Bash,
            Self::Sh,
            Self::Pwsh,
            Self::PowerShell,
            Self::Python,
            Self::Cmd,
        ]
        .into_iter()
        .find(|i| i.executable().eq_ignore_ascii_case(executable))
    }

    /// Executable spelling, separate from the invocation's argument template.
    pub fn executable(&self) -> &str {
        match self {
            Self::Bash => "bash",
            Self::Sh => "sh",
            Self::Pwsh => "pwsh",
            Self::PowerShell => "powershell",
            Self::Cmd => "cmd",
            Self::Python => "python",
            Self::Custom(name) => name,
        }
    }
}
