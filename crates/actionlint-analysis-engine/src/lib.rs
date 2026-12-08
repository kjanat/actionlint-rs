//! Experimental text-only actionlint slice. An empty diagnostic list is not a
//! complete actionlint verdict: inspect `coverage` on every result.

mod workflow;

use serde::{Deserialize, Serialize};

/// A diagnostic with one-based Go-reference-style source coordinates. See
/// coverage for known Unicode prefix and multiline scalar position limitations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub message: String,
    pub filepath: String,
    pub line: usize,
    pub column: usize,
    pub kind: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    pub complete: bool,
    pub supported: Vec<&'static str>,
    pub unsupported: Vec<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LintResult {
    pub diagnostics: Vec<Diagnostic>,
    pub coverage: Coverage,
}

/// Lint in memory, without reading configuration, resolving actions, or spawning
/// external linters. The filepath is a diagnostic label only.
pub fn lint_text(source: &str, filepath: &str) -> LintResult {
    let mut supported = actionlint_expression_syntax::COVERAGE.to_vec();
    supported.extend_from_slice(workflow::COVERAGE);
    let mut unsupported = actionlint_expression_syntax::UNSUPPORTED.to_vec();
    unsupported.extend_from_slice(workflow::UNSUPPORTED);
    unsupported.extend_from_slice(&[
        "project/configuration discovery and policy rules",
        "action metadata, reusable workflows, and cross-file validation",
        "external shellcheck/pyflakes and Windows subprocess compatibility",
        "Go CLI flags, text/SARIF templates, and Go library API compatibility",
        "native JavaScript NAPI-RS and Python PyO3 bindings",
    ]);
    let mut diagnostics = workflow::lint_workflow(source, filepath);
    diagnostics.sort_by(|a, b| {
        (a.line, a.column, &a.kind, &a.message).cmp(&(b.line, b.column, &b.kind, &b.message))
    });
    diagnostics.dedup();
    LintResult {
        diagnostics,
        coverage: Coverage {
            complete: false,
            supported,
            unsupported,
        },
    }
}
