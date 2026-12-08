use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShellDialect {
    Bash,
    Sh,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShellScript<'text> {
    pub text: &'text str,
    pub dialect: ShellDialect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScriptFindingSeverity {
    Error,
    Warning,
    Information,
    Style,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScriptFindingCode {
    ShellCheck(u32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptFinding {
    pub byte_range: Range<usize>,
    pub severity: ScriptFindingSeverity,
    pub code: ScriptFindingCode,
    pub description: String,
}

pub trait ScriptDiagnostics {
    type Script<'text>;

    fn diagnose(&self, script: &Self::Script<'_>) -> Vec<ScriptFinding>;
}
