use std::path::Path;

use serde::Serialize;
use tsify::Ts;
use tsify::Tsify;
use wasm_bindgen::JsError;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use actionlint::editor_features::document_snapshot::DocumentSnapshot;
use actionlint::editor_features::rename::RenamedSymbol;
use actionlint::editor_features::rename::rename_at;
use actionlint_diagnostics::serialized_findings::SerializedFix;
use actionlint_diagnostics::source_text::LineColumn;

use crate::javascript_error;
use crate::lint_result::ColumnUnitName;
use crate::lint_result::LINT_RESULT_COLUMN_UNIT;
use crate::lint_result::LintFix;
use crate::lint_result::ProjectFile;
use crate::lint_result::SourcePosition;
use crate::lint_result::TextReplacement;

const HELP_FOR_A_CHANGED_TEXT: &str = "make a DocumentSnapshot of the current text";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Tsify)]
#[serde(rename_all = "kebab-case")]
#[tsify(missing_as_null)]
pub enum RenamedSymbolName {
    EnvironmentVariable,
    JobId,
}

impl From<RenamedSymbol> for RenamedSymbolName {
    fn from(symbol: RenamedSymbol) -> Self {
        match symbol {
            RenamedSymbol::EnvironmentVariable => Self::EnvironmentVariable,
            RenamedSymbol::JobId => Self::JobId,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Tsify)]
#[serde(rename_all = "camelCase")]
#[tsify(missing_as_null)]
pub struct RenameEdits {
    pub column_unit: ColumnUnitName,
    pub symbol: RenamedSymbolName,
    pub name: String,
    pub edits: Vec<TextReplacement>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RenameProblem {
    pub(crate) statement: String,
    pub(crate) help: Option<String>,
}

pub(crate) fn rename_edits(
    snapshot: &DocumentSnapshot,
    current_text: &str,
    position: SourcePosition,
    new_name: &str,
) -> Result<Option<RenameEdits>, RenameProblem> {
    snapshot
        .ensure_text_is(current_text)
        .map_err(|changed| RenameProblem {
            statement: changed.to_string(),
            help: Some(HELP_FOR_A_CHANGED_TEXT.to_owned()),
        })?;
    let position = LineColumn {
        one_based_line: position.line,
        one_based_column: position.column,
    };
    let Some(cursor) = snapshot
        .source()
        .offset_at(position, LINT_RESULT_COLUMN_UNIT)
    else {
        return Ok(None);
    };
    let rename = rename_at(snapshot, cursor, new_name).map_err(|refusal| RenameProblem {
        statement: refusal.statement().to_owned(),
        help: refusal.help().map(str::to_owned),
    })?;
    Ok(rename.map(|rename| {
        let fix = LintFix::from(SerializedFix::new(
            &rename.fix,
            LINT_RESULT_COLUMN_UNIT,
            |source| snapshot.project().source(source),
        ));
        RenameEdits {
            column_unit: ColumnUnitName::Utf16CodeUnits,
            symbol: rename.target.symbol.into(),
            name: rename.target.name,
            edits: fix.edits,
        }
    }))
}

/// One file as it was read. Every request reads this snapshot, without a check of the file.
#[wasm_bindgen(js_name = DocumentSnapshot)]
pub struct WebAssemblyDocumentSnapshot {
    snapshot: DocumentSnapshot,
}

#[wasm_bindgen(js_class = DocumentSnapshot)]
impl WebAssemblyDocumentSnapshot {
    #[wasm_bindgen(constructor)]
    pub fn new(file: Ts<ProjectFile>) -> Result<WebAssemblyDocumentSnapshot, JsError> {
        let file = file.to_rust().map_err(JsError::from)?;
        DocumentSnapshot::new(&file.path, Path::new(&file.path), &file.text)
            .map(|snapshot| Self { snapshot })
            .map_err(|error| JsError::new(&error.to_string()))
    }

    /// Returns the edits that rename the environment variable or job ID at the position, or
    /// `undefined` where neither stands. A refused rename and a `currentText` other than the text
    /// of the snapshot throw an `Error` with `help`.
    #[wasm_bindgen]
    pub fn rename(
        &self,
        #[wasm_bindgen(js_name = currentText)] current_text: &str,
        position: Ts<SourcePosition>,
        #[wasm_bindgen(js_name = newName)] new_name: &str,
    ) -> Result<Option<Ts<RenameEdits>>, JsValue> {
        let position = position.to_rust().map_err(JsError::from)?;
        let edits = rename_edits(&self.snapshot, current_text, position, new_name)
            .map_err(|problem| javascript_error(&problem.statement, problem.help.as_deref()))?;
        Ok(edits
            .map(|edits| edits.into_ts().map_err(JsError::from))
            .transpose()?)
    }
}
