#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(js_name = lintText, unchecked_return_type = "LintResult")]
pub fn lint_text_js(
    source: &str,
    filepath: Option<String>,
) -> Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue> {
    serde_wasm_bindgen::to_value(&actionlint_analysis_engine::lint_text(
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
