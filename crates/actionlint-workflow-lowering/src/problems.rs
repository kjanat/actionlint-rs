use actionlint_glob_matching::FilterPatternProblemKind;
use actionlint_source_text::Span;
use actionlint_workflow_model::{
    MappingPosition, PermissionScope, TriggerFilterKind, UnknownUsesReason,
};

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
    InvalidFilterPattern {
        filter: TriggerFilterKind,
        problem: FilterPatternProblemKind,
    },
    ContainerImageNeitherDockerfileNorRegistry,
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
