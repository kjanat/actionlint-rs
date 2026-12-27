use std::fmt;

use serde::Deserialize;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CaseIdentifier(String);

impl CaseIdentifier {
    pub fn new(identifier: impl Into<String>) -> Self {
        Self(identifier.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CaseIdentifier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputKind {
    Workflow,
    ActionManifest,
    YamlStream,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReferenceExpectation {
    Accepted,
    Rejected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FixtureLimit {
    MaximumObjectDepth,
    MaximumFileSize,
    MaximumJobCount,
    MaximumResultSize,
    MaximumNestedReusableWorkflowsDepth,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComparisonCriterion {
    Acceptance,
    ProblemsWhoseSourceTextContains { words: Vec<String> },
    RejectionByFixtureLimit { limit: FixtureLimit },
    CompletionWithoutPanic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceCase {
    pub identifier: CaseIdentifier,
    pub input: String,
    pub input_kind: InputKind,
    pub reference_expectation: ReferenceExpectation,
    pub criterion: ComparisonCriterion,
}
