use std::sync::Arc;

use crate::model::DocumentKind;
use crate::model::MappingPosition;
use crate::model::PermissionScope;
use crate::model::UnknownUsesReason;
use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::Span;
use actionlint_yaml_syntax::YamlStream;

use crate::file_dialects::AdditionalYamlDocuments;
use crate::file_dialects::DialectViolation;
use crate::file_dialects::file_dialect;
use crate::lowering::loose_mapping_definitions::LooseMappingDefinition;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Lowered<T> {
    pub value: Option<T>,
    pub problems: Vec<LoweringProblem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoweringProblem {
    pub span: Span,
    pub kind: LoweringProblemKind,
}

impl LoweringProblem {
    /// The runner reader throws `Expected document start parse event` for a stream without a
    /// document.
    ///
    /// - [`YamlObjectReader.cs`, lines 215 to 222][document-start]
    ///
    /// [document-start]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/WorkflowParser/Conversion/YamlObjectReader.cs#L215-L222
    pub(crate) fn source_without_yaml_document() -> Self {
        Self {
            span: Span::empty_at(ByteOffset::ZERO),
            kind: LoweringProblemKind::NoYamlDocument,
        }
    }

    pub(crate) fn additional_yaml_documents(
        stream: &YamlStream,
        document: DocumentKind,
    ) -> Vec<Self> {
        let handling = file_dialect(document).additional_yaml_documents.value;
        stream
            .documents
            .iter()
            .skip(1)
            .map(|document| Self {
                span: document
                    .start_marker
                    .unwrap_or_else(|| Span::empty_at(document.span.start())),
                kind: LoweringProblemKind::AdditionalYamlDocument { handling },
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoweringProblemKind {
    UnknownKey {
        key: String,
        position: MappingPosition,
        valid_keys: &'static [&'static str],
        valid_keys_in_the_mapping: Vec<&'static str>,
        unknown_keys_in_the_mapping: Arc<[String]>,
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
    /// The runner schema gives an action input `loose-value-type: any`, and the runner reads the
    /// `default` and the `deprecationMessage` of an input and no other value of it.
    ///
    /// - the schema: `input` in [`action_yaml.json`][input-schema]
    /// - the reader: [`ActionManifestManager.cs`, lines 532 to 549][convert-inputs]
    ///
    /// [input-schema]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/action_yaml.json
    /// [convert-inputs]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Runner.Worker/ActionManifestManager.cs#L532-L549
    WrongShapeOfAValueTheRunnerNeverReads {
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
    AdditionalYamlDocument {
        handling: AdditionalYamlDocuments,
    },
    UnknownEvent {
        name: String,
    },
    DialectViolation {
        violation: DialectViolation,
        document: DocumentKind,
    },
    InsertedCollectionNotExpected {
        collection: InsertedCollection,
        definition: LooseMappingDefinition,
        document: DocumentKind,
    },
    InsertedKeyRepeatsAKey {
        key: String,
        first_occurrence: Span,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InsertedCollection {
    Mapping,
    Sequence,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GithubAcceptance {
    Rejected,
    Ignored,
    /// The runner schema `action_yaml.json` gives the mapping a `loose-key-type`.
    AcceptedAsAnExtraKey,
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
    CalledWorkflowSecrets,
}
