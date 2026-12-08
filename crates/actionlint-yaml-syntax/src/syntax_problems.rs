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
