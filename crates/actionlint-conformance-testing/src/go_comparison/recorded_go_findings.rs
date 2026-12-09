use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::finding_differences::FindingPosition;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ComparisonInputIdentifier(String);

impl ComparisonInputIdentifier {
    pub fn new(identifier: impl Into<String>) -> Self {
        Self(identifier.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn input_file_name(&self) -> String {
        format!("inputs/{}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedGoFinding {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub line: u32,
    pub column: u32,
    pub rule: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub message: String,
}

impl RecordedGoFinding {
    pub fn position(&self) -> FindingPosition {
        FindingPosition {
            file: self.file.clone(),
            line: self.line,
            column: self.column,
            rule: self.rule.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedGoInput {
    pub id: ComparisonInputIdentifier,
    pub source: String,
    pub source_sha256: String,
    pub configuration: Option<String>,
    pub configuration_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixture_go_arguments: Vec<String>,
    pub findings: Vec<RecordedGoFinding>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedGoFindings {
    pub upstream_actionlint_commit: String,
    pub go_arguments: Vec<String>,
    pub assessment_date: String,
    pub inputs: Vec<RecordedGoInput>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedGoFindingsError {
    UnreadableFile {
        path: PathBuf,
        error_kind: ErrorKind,
    },
    MalformedJson {
        line: usize,
        column: usize,
    },
    InputRecordedTwice {
        input: ComparisonInputIdentifier,
    },
    InputTextChangedSinceRecording {
        input: ComparisonInputIdentifier,
        path: String,
    },
    MiseConfigurationWithoutUpstreamPin,
    RecordedCommitDiffersFromPin {
        recorded: String,
        pinned: String,
    },
}

pub fn read_recorded_go_findings(
    path: &Path,
) -> Result<RecordedGoFindings, RecordedGoFindingsError> {
    let text =
        std::fs::read_to_string(path).map_err(|error| RecordedGoFindingsError::UnreadableFile {
            path: path.to_path_buf(),
            error_kind: error.kind(),
        })?;
    let recorded: RecordedGoFindings =
        serde_json::from_str(&text).map_err(|error| RecordedGoFindingsError::MalformedJson {
            line: error.line(),
            column: error.column(),
        })?;
    let mut seen = std::collections::BTreeSet::new();
    for input in &recorded.inputs {
        if !seen.insert(&input.id) {
            return Err(RecordedGoFindingsError::InputRecordedTwice {
                input: input.id.clone(),
            });
        }
    }
    Ok(recorded)
}

pub fn sha256_hexadecimal(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub struct InputTexts {
    pub source: String,
    pub configuration: Option<String>,
}

fn read_recorded_text(
    repository_root: &Path,
    input: &ComparisonInputIdentifier,
    relative_path: &str,
    recorded_sha256: Option<&str>,
) -> Result<String, RecordedGoFindingsError> {
    let path = repository_root.join(relative_path);
    let text = std::fs::read_to_string(&path).map_err(|error| {
        RecordedGoFindingsError::UnreadableFile {
            path,
            error_kind: error.kind(),
        }
    })?;
    if recorded_sha256 != Some(sha256_hexadecimal(&text).as_str()) {
        return Err(RecordedGoFindingsError::InputTextChangedSinceRecording {
            input: input.clone(),
            path: relative_path.to_owned(),
        });
    }
    Ok(text)
}

pub fn read_input_texts(
    repository_root: &Path,
    input: &RecordedGoInput,
) -> Result<InputTexts, RecordedGoFindingsError> {
    let source = read_recorded_text(
        repository_root,
        &input.id,
        &input.source,
        Some(&input.source_sha256),
    )?;
    let configuration = match &input.configuration {
        Some(path) => Some(read_recorded_text(
            repository_root,
            &input.id,
            path,
            input.configuration_sha256.as_deref(),
        )?),
        None => None,
    };
    Ok(InputTexts {
        source,
        configuration,
    })
}

pub fn pinned_upstream_actionlint_commit(
    mise_configuration: &str,
) -> Result<String, RecordedGoFindingsError> {
    let document: toml_edit::DocumentMut = mise_configuration
        .parse()
        .map_err(|_| RecordedGoFindingsError::MiseConfigurationWithoutUpstreamPin)?;
    document
        .get("bootstrap")
        .and_then(|bootstrap| bootstrap.get("repos"))
        .and_then(|repositories| repositories.get("upstream/actionlint"))
        .and_then(|repository| repository.get("ref"))
        .and_then(|reference| reference.as_str())
        .map(str::to_owned)
        .ok_or(RecordedGoFindingsError::MiseConfigurationWithoutUpstreamPin)
}

pub fn check_recorded_commit_against_pin(
    recorded: &RecordedGoFindings,
    mise_configuration: &str,
) -> Result<(), RecordedGoFindingsError> {
    let pinned = pinned_upstream_actionlint_commit(mise_configuration)?;
    if recorded.upstream_actionlint_commit == pinned {
        Ok(())
    } else {
        Err(RecordedGoFindingsError::RecordedCommitDiffersFromPin {
            recorded: recorded.upstream_actionlint_commit.clone(),
            pinned,
        })
    }
}
