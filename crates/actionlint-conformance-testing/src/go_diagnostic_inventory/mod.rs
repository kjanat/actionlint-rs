mod go_source_diagnostics;
mod go_tokens;

use std::io::ErrorKind;
use std::path::Path;
use std::path::PathBuf;

use serde::Deserialize;
use serde::Serialize;

pub use go_source_diagnostics::GoRuleAndCode;
pub use go_source_diagnostics::GoSourceDiagnostics;
pub use go_source_diagnostics::GoSourceLocation;
pub use go_source_diagnostics::GoSourceScanError;
pub use go_source_diagnostics::UnrecognizedCodeValue;
pub use go_source_diagnostics::scan_go_source_diagnostics;

pub const RECORDED_GO_DIAGNOSTIC_INVENTORY_FILE: &str = "go_diagnostic_inventory.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum GoDiagnosticClassification {
    Covered,
    CoveredWithoutFixture,
    Missing,
    DeliberatelyDifferent,
    Unreachable,
    Unresolved,
}

impl GoDiagnosticClassification {
    pub const ALL: [Self; 6] = [
        Self::Covered,
        Self::CoveredWithoutFixture,
        Self::Missing,
        Self::DeliberatelyDifferent,
        Self::Unreachable,
        Self::Unresolved,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Covered => "covered",
            Self::CoveredWithoutFixture => "covered-without-fixture",
            Self::Missing => "missing",
            Self::DeliberatelyDifferent => "deliberately-different",
            Self::Unreachable => "unreachable",
            Self::Unresolved => "unresolved",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GoDiagnosticRow {
    pub rule: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub message: Option<String>,
    pub source: Option<String>,
    pub classification: GoDiagnosticClassification,
    pub rust: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixture: Option<String>,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedGoDiagnosticInventory {
    pub upstream_actionlint_commit: String,
    pub rows: Vec<GoDiagnosticRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedGoDiagnosticInventoryError {
    UnreadableFile {
        path: PathBuf,
        error_kind: ErrorKind,
    },
    MalformedJson {
        line: usize,
        column: usize,
    },
}

pub fn read_recorded_go_diagnostic_inventory(
    path: &Path,
) -> Result<RecordedGoDiagnosticInventory, RecordedGoDiagnosticInventoryError> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        RecordedGoDiagnosticInventoryError::UnreadableFile {
            path: path.to_path_buf(),
            error_kind: error.kind(),
        }
    })?;
    serde_json::from_str(&text).map_err(|error| RecordedGoDiagnosticInventoryError::MalformedJson {
        line: error.line(),
        column: error.column(),
    })
}

/// Whether a Go message comes from a `fmt.Sprintf` format string: the literal parts of the format
/// occur in the message in order, and each verb stands for any text.
///
/// - [Package fmt, Printing][printing]
///
/// [printing]: https://pkg.go.dev/fmt#hdr-Printing
pub fn message_matches_go_format(message: &str, format: &str) -> bool {
    let mut literal_parts = Vec::new();
    let mut current = String::new();
    let mut characters = format.chars().peekable();
    while let Some(character) = characters.next() {
        if character != '%' {
            current.push(character);
            continue;
        }
        if characters.peek() == Some(&'%') {
            characters.next();
            current.push('%');
            continue;
        }
        while characters
            .peek()
            .is_some_and(|next| "+-# 0123456789.*[]".contains(*next))
        {
            characters.next();
        }
        characters.next();
        literal_parts.push(std::mem::take(&mut current));
    }
    literal_parts.push(current);
    let mut remaining = message;
    for part in literal_parts.iter().filter(|part| !part.is_empty()) {
        match remaining.find(part.as_str()) {
            Some(offset) => remaining = &remaining[offset + part.len()..],
            None => return false,
        }
    }
    true
}
