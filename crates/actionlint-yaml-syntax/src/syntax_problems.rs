use actionlint_source_text::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YamlSyntaxProblemKind {
    UnterminatedQuotedScalar,
    InvalidEscape { sequence: String },
    TabInIndentation,
    UnexpectedCharacter { character: char },
    MappingValueNotAllowed,
    MappingKeyNotAllowed,
    SequenceEntryNotAllowed,
    UnterminatedFlowCollection,
    UnmatchedFlowCollectionEnd { character: char },
    MismatchedFlowCollectionEnd { expected: char, found: char },
    InvalidBlockScalarHeader,
    InvalidDirective,
    EmptyAnchorName,
    EmptyAliasName,
    InvalidTag,
    UnterminatedVerbatimTag,
    BadIndentation,
    MissingMappingValueIndicator,
    MissingSequenceEntryIndicator,
    MissingFlowEntrySeparator,
    UnexpectedToken { found: YamlTokenCategory },
    ContentAfterDocumentRoot,
    UndefinedAlias { name: String },
    DuplicateAnchor { name: String },
    UnusedAnchor { name: String },
    AliasWithProperties,
    DuplicateNodeProperty { property: NodePropertyKind },
    DuplicateYamlDirective,
    UnsupportedYamlVersion { major: u32, minor: u32 },
    DirectiveWithoutDocumentStart,
    UndefinedTagHandle { handle: String },
    DuplicateTagDirective { handle: String },
    NestingDepthLimitExceeded { limit: usize },
    NodeCountLimitExceeded { limit: usize },
    UnknownDirective { name: String },
    NonSpecificTag,
    ColonInsideFlowPlainScalar,
    UnsupportedAnchorNameCharacter { character: char },
    ValueIndicatorWithoutKey,
    DocumentEndMarkerBeforeAnyDocument,
    MissingDocumentStartMarker,
    CommentWithoutPrecedingWhitespace,
    EscapedSingleQuoteInDoubleQuotedScalar,
    FlowContentLineNotIndented,
    PlainScalarDashBeforeFlowIndicator,
    TagSuffixCharacterOutsideTheYamlSpecification { character: char },
    TagHandleDeclaredInAnEarlierDocument { handle: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GithubYamlVerdict {
    RejectsTheFile,
    RunnerRejectsAndWorkflowServiceAccepts,
    AcceptsAgainstTheYamlSpecification,
    AcceptsLikeTheYamlSpecification,
}

impl YamlSyntaxProblemKind {
    pub fn github_verdict(&self) -> GithubYamlVerdict {
        match self {
            Self::DuplicateAnchor { .. } | Self::UnusedAnchor { .. } => {
                GithubYamlVerdict::AcceptsLikeTheYamlSpecification
            }
            Self::ColonInsideFlowPlainScalar => {
                GithubYamlVerdict::RunnerRejectsAndWorkflowServiceAccepts
            }
            Self::CommentWithoutPrecedingWhitespace
            | Self::EscapedSingleQuoteInDoubleQuotedScalar
            | Self::FlowContentLineNotIndented
            | Self::PlainScalarDashBeforeFlowIndicator
            | Self::TagSuffixCharacterOutsideTheYamlSpecification { .. }
            | Self::TagHandleDeclaredInAnEarlierDocument { .. } => {
                GithubYamlVerdict::AcceptsAgainstTheYamlSpecification
            }
            Self::UnterminatedQuotedScalar
            | Self::InvalidEscape { .. }
            | Self::TabInIndentation
            | Self::UnexpectedCharacter { .. }
            | Self::MappingValueNotAllowed
            | Self::MappingKeyNotAllowed
            | Self::SequenceEntryNotAllowed
            | Self::UnterminatedFlowCollection
            | Self::UnmatchedFlowCollectionEnd { .. }
            | Self::MismatchedFlowCollectionEnd { .. }
            | Self::InvalidBlockScalarHeader
            | Self::InvalidDirective
            | Self::EmptyAnchorName
            | Self::EmptyAliasName
            | Self::InvalidTag
            | Self::UnterminatedVerbatimTag
            | Self::BadIndentation
            | Self::MissingMappingValueIndicator
            | Self::MissingSequenceEntryIndicator
            | Self::MissingFlowEntrySeparator
            | Self::UnexpectedToken { .. }
            | Self::ContentAfterDocumentRoot
            | Self::UndefinedAlias { .. }
            | Self::AliasWithProperties
            | Self::DuplicateNodeProperty { .. }
            | Self::DuplicateYamlDirective
            | Self::UnsupportedYamlVersion { .. }
            | Self::DirectiveWithoutDocumentStart
            | Self::UndefinedTagHandle { .. }
            | Self::DuplicateTagDirective { .. }
            | Self::NestingDepthLimitExceeded { .. }
            | Self::NodeCountLimitExceeded { .. }
            | Self::UnknownDirective { .. }
            | Self::NonSpecificTag
            | Self::UnsupportedAnchorNameCharacter { .. }
            | Self::ValueIndicatorWithoutKey
            | Self::DocumentEndMarkerBeforeAnyDocument
            | Self::MissingDocumentStartMarker => GithubYamlVerdict::RejectsTheFile,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodePropertyKind {
    Anchor,
    Tag,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YamlTokenCategory {
    StreamStart,
    StreamEnd,
    Directive,
    DocumentStart,
    DocumentEnd,
    BlockSequenceStart,
    BlockMappingStart,
    BlockEnd,
    FlowSequenceStart,
    FlowSequenceEnd,
    FlowMappingStart,
    FlowMappingEnd,
    BlockEntry,
    FlowEntry,
    Key,
    Value,
    Alias,
    Anchor,
    Tag,
    Scalar,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YamlSyntaxProblem {
    pub span: Span,
    pub kind: YamlSyntaxProblemKind,
}

impl YamlSyntaxProblem {
    pub fn github_verdict(&self) -> GithubYamlVerdict {
        self.kind.github_verdict()
    }
}
