use actionlint_source_text::{ByteOffset, Span};
use actionlint_workflow_model::{MappingPosition, PermissionScope, UnknownUsesReason};

use crate::dialects::{DialectViolation, DocumentKind};

#[derive(Debug, Clone, PartialEq)]
pub struct Lowered<T> {
    pub value: Option<T>,
    pub problems: Vec<LoweringProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoweringProblem {
    pub span: Span,
    pub kind: LoweringProblemKind,
}

impl LoweringProblem {
    // The runner reader throws "Expected document start parse event" for a stream without a document at upstream/actions-runner src/Sdk/WorkflowParser/Conversion/YamlObjectReader.cs:215.
    pub fn source_without_yaml_document() -> Self {
        Self {
            span: Span::empty_at(ByteOffset::ZERO),
            kind: LoweringProblemKind::NoYamlDocument,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoweringProblemKind {
    UnknownKey {
        key: String,
        position: MappingPosition,
        valid_keys: &'static [&'static str],
        acceptance: GithubAcceptance,
    },
    MissingRequiredKey {
        key: &'static str,
        position: MappingPosition,
    },
    MissingOneOfKeys {
        keys: &'static [&'static str],
        position: MappingPosition,
    },
    AmbiguousStepKind {
        keys: Vec<&'static str>,
        position: MappingPosition,
    },
    WrongValueShape {
        expected: &'static [ExpectedShape],
        found: FoundShape,
    },
    EmptyString,
    ExpressionNotAllowed {
        usage: ExpressionUsage,
    },
    DuplicateKey {
        key: String,
        first_occurrence: Span,
    },
    DisallowedValue {
        domain: ValueDomain,
        found: String,
        allowed: &'static [&'static str],
    },
    InvalidUsesReference {
        reason: UnknownUsesReason,
    },
    ContainerImageNeitherDockerfileNorRegistry,
    NoYamlDocument,
    UnknownEvent {
        name: String,
    },
    DialectViolation {
        violation: DialectViolation,
        document: DocumentKind,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GithubAcceptance {
    Rejected,
    Ignored,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExpectedShape {
    Mapping,
    Sequence,
    String,
    Boolean,
    Number,
    Null,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FoundShape {
    Null,
    Boolean,
    Number,
    String,
    Sequence,
    Mapping,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExpressionUsage {
    Value,
    MappingKey,
    InsertDirective,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValueDomain {
    PermissionsShorthand,
    PermissionLevel { scope: PermissionScope },
    WorkflowCallInputType,
    WorkflowDispatchInputType,
    ConcurrencyQueue,
    CacheMode,
    ActionRuntime,
    BrandingColor,
    CalledWorkflowSecrets,
}
