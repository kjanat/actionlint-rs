mod check;

pub use crate::check::{CheckError, CheckVerdict, CheckedProject, check_paths, check_verdict};
pub use actionlint_analysis_engine::{
    AnalysisReport, Coverage, Diagnostic, LintResult, analyze, lint_text,
};
pub use actionlint_host_interfaces::{
    FileSystem, GitCommandLine, GitRepository, InMemoryFileSystem, NativeFileSystem,
};
pub use actionlint_report_rendering::{
    JsonReport, ProjectAnalysis, TerminalColors, json_report, render_json_report,
    render_pretty_report, render_summary_line,
};
