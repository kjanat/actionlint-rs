//! Experimental text-only actionlint slice. An empty diagnostic list is not a
//! complete actionlint verdict: inspect `coverage` on every result.

pub mod expression;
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
    let mut supported = expression::COVERAGE.to_vec();
    supported.extend_from_slice(workflow::COVERAGE);
    let mut unsupported = expression::UNSUPPORTED.to_vec();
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

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(js_name = lintText, unchecked_return_type = "LintResult")]
pub fn lint_text_js(
    source: &str,
    filepath: Option<String>,
) -> Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue> {
    serde_wasm_bindgen::to_value(&lint_text(
        source,
        filepath.as_deref().unwrap_or("workflow.yaml"),
    ))
    .map_err(|error| wasm_bindgen::JsValue::from_str(&error.to_string()))
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(typescript_custom_section)]
const TYPESCRIPT_TYPES: &str = r#"
export interface Diagnostic {
  message: string;
  filepath: string;
  /** One-based line. */
  line: number;
  /** One-based reference-style column; see coverage for position limitations. */
  column: number;
  kind: string;
}
export interface LintResult {
  diagnostics: Diagnostic[];
  coverage: { complete: false; supported: string[]; unsupported: string[] };
}
"#;
