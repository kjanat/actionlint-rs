use std::collections::BTreeMap;
use std::fmt;
use std::io::ErrorKind;
use std::path::Path;
use std::path::PathBuf;

use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::SourceTextTooLarge;
use actionlint_yaml_syntax::GithubYamlVerdict;
use actionlint_yaml_syntax::parse_yaml;
use serde::Deserialize;
use serde::Serialize;

use super::adapter_errors::AdapterError;
use super::fixture_files::read_fixture_text;
use super::reference_cases::CaseIdentifier;
use super::reference_projects::ReferenceProject;
use super::yamldotnet_probe_inputs::yamldotnet_probe_inputs;

pub const YAMLDOTNET_PROBE_PREFIX: &str = "yamldotnet-probe";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct InputFingerprint(String);

impl InputFingerprint {
    pub fn of_input(input: &str) -> Self {
        const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
        const PRIME: u64 = 0x0000_0100_0000_01b3;
        let hash = input.bytes().fold(OFFSET_BASIS, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(PRIME)
        });
        Self(format!("fnv1a64:{hash:016x}"))
    }
}

impl fmt::Display for InputFingerprint {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenceCaseInput {
    pub identifier: CaseIdentifier,
    pub input_fingerprint: InputFingerprint,
    pub input: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReferenceCaseInputs {
    pub reference_revisions: BTreeMap<String, String>,
    pub cases: Vec<ReferenceCaseInput>,
}

fn checked_out_revision(checkout: &Path) -> Result<String, AdapterError> {
    let head = read_fixture_text(&checkout.join(".git").join("HEAD"))?;
    Ok(head.trim().to_owned())
}

pub fn reference_case_inputs() -> Result<ReferenceCaseInputs, AdapterError> {
    let mut reference_revisions = BTreeMap::new();
    let mut cases = Vec::new();
    for reference in ReferenceProject::ALL {
        let checkout = reference.checkout_directory();
        let loaded = reference.load_cases_from(&checkout)?;
        cases.extend(loaded.into_iter().map(|case| ReferenceCaseInput {
            input_fingerprint: InputFingerprint::of_input(&case.input),
            identifier: case.identifier,
            input: case.input,
        }));
        reference_revisions.insert(
            reference.case_identifier_prefix().to_owned(),
            checked_out_revision(&checkout)?,
        );
    }
    cases.extend(
        yamldotnet_probe_inputs()
            .into_iter()
            .map(|(name, input)| ReferenceCaseInput {
                identifier: CaseIdentifier::new(format!("{YAMLDOTNET_PROBE_PREFIX}/{name}")),
                input_fingerprint: InputFingerprint::of_input(&input),
                input,
            }),
    );
    cases.sort_by(|left, right| left.identifier.cmp(&right.identifier));
    Ok(ReferenceCaseInputs {
        reference_revisions,
        cases,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct YamlDotNetMark {
    pub line: u32,
    pub column: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum YamlDotNetVerdict {
    Accepted,
    Rejected {
        start: YamlDotNetMark,
        end: YamlDotNetMark,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct YamlDotNetCaseVerdict {
    pub input_fingerprint: InputFingerprint,
    pub verdict: YamlDotNetVerdict,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct YamlDotNetVerdicts {
    pub parser: String,
    pub reference_revisions: BTreeMap<String, String>,
    pub cases: BTreeMap<CaseIdentifier, YamlDotNetCaseVerdict>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YamlDotNetVerdictsError {
    UnreadableFile {
        path: PathBuf,
        error_kind: ErrorKind,
    },
    MalformedJson {
        line: usize,
        column: usize,
    },
}

pub fn read_yamldotnet_verdicts(
    path: &Path,
) -> Result<YamlDotNetVerdicts, YamlDotNetVerdictsError> {
    let text =
        std::fs::read_to_string(path).map_err(|error| YamlDotNetVerdictsError::UnreadableFile {
            path: path.to_path_buf(),
            error_kind: error.kind(),
        })?;
    serde_json::from_str(&text).map_err(|error| YamlDotNetVerdictsError::MalformedJson {
        line: error.line(),
        column: error.column(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParserVerdict {
    Accepted,
    Rejected,
}

impl From<&YamlDotNetVerdict> for ParserVerdict {
    fn from(verdict: &YamlDotNetVerdict) -> Self {
        match verdict {
            YamlDotNetVerdict::Accepted => Self::Accepted,
            YamlDotNetVerdict::Rejected { .. } => Self::Rejected,
        }
    }
}

pub fn rust_parser_verdict(input: &str) -> Result<ParserVerdict, SourceTextTooLarge> {
    let source = SourceText::new(SourceId::new(0), "input.yml", input)?;
    let stream = parse_yaml(&source);
    let rejects = stream.syntax_problems.iter().any(|problem| {
        matches!(
            problem.github_verdict(),
            GithubYamlVerdict::RejectsTheFile
                | GithubYamlVerdict::RunnerRejectsAndWorkflowServiceAccepts
        )
    });
    Ok(if rejects {
        ParserVerdict::Rejected
    } else {
        ParserVerdict::Accepted
    })
}
