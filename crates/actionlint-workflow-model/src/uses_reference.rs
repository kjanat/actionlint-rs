use actionlint_source_text::Span;

use crate::source_values::Spanned;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UsesOccurrenceIndex(u32);

impl UsesOccurrenceIndex {
    pub fn new(index: u32) -> Self {
        Self(index)
    }

    pub fn value(self) -> u32 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsesSpecification {
    pub occurrence: UsesOccurrenceIndex,
    pub text: Spanned<String>,
    pub alias_use_span: Option<Span>,
    pub verbatim_text_span: Option<Span>,
    pub reference: UsesReference,
}

impl UsesSpecification {
    pub fn occurrence_span(&self) -> Span {
        self.alias_use_span.unwrap_or(self.text.span)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsesReference {
    Repository(RepositoryReference),
    UnresolvableRepository(UnresolvableRepositoryReference),
    Workspace { path: String },
    SelfRepository { path: String },
    ContainerImage { image: String },
    Builtin { name: String },
    Unknown(UnknownUsesReason),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryReference {
    pub host: ActionHost,
    pub owner: String,
    pub repository: String,
    pub subpath: Option<String>,
    pub git_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnresolvableRepositoryReference {
    pub host: ActionHost,
    pub path: String,
    pub git_ref: Option<String>,
    pub defect: RepositoryReferenceDefect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepositoryReferenceDefect {
    CharacterNotAllowedInRepositoryPath { character: char },
    DotSegmentInRepositoryPath,
    WhitespaceInGitRef { character: char },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionHost {
    DefaultHost,
    SelfHost,
    ExplicitHost {
        scheme: HostScheme,
        authority: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostScheme {
    Http,
    Https,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownUsesReason {
    Empty,
    ContainsExpression,
    SelfRepositoryPathWithRef,
    EmptyBuiltinName,
    MissingRef,
    RepeatedAtSign,
    MissingOwner,
    EmptyOwnerRepositoryOrRef,
    UnusableHostUrl,
    PathDoesNotIdentifyRepository,
}
