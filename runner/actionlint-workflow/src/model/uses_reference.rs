use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;

use crate::model::source_values::Spanned;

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
    pub reference: UsesReference,
}

impl UsesSpecification {
    /// The bytes after `@` when YAML preserves the spelling of this repository reference.
    pub fn written_ref_span(&self, source: &SourceText) -> Option<Span> {
        let UsesReference::Repository(repository) = &self.reference else {
            return None;
        };
        let git_ref = repository.git_ref.as_deref()?;
        let span = self.text.text_span?;
        let written = source.slice(span)?;
        if written != self.text.value {
            return None;
        }
        let prefix = written.strip_suffix(git_ref)?.strip_suffix('@')?;
        Span::new(
            ByteOffset::from_usize(span.start().to_usize() + prefix.len() + 1)?,
            span.end(),
        )
    }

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

impl RepositoryReference {
    /// The text of the reference without a commit id, which tells a reader nothing.
    pub fn name_with_a_readable_ref(&self) -> String {
        let subpath = self
            .subpath
            .as_ref()
            .map_or_else(String::new, |subpath| format!("/{subpath}"));
        let git_ref = self
            .git_ref
            .as_ref()
            .filter(|git_ref| !is_full_commit_object_id(git_ref))
            .map_or_else(String::new, |git_ref| format!("@{git_ref}"));
        format!("{}/{}{subpath}{git_ref}", self.owner, self.repository)
    }
}

/// Git object ids are 40 hexadecimal digits for SHA-1 and 64 for SHA-256.
///
/// - [the hash function transition of Git][hash-function-transition]
///
/// [hash-function-transition]: https://git-scm.com/docs/hash-function-transition
pub fn is_full_commit_object_id(git_ref: &str) -> bool {
    matches!(git_ref.len(), 40 | 64) && git_ref.bytes().all(|byte| byte.is_ascii_hexdigit())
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
    MissingRef,
    RepeatedAtSign,
    MissingOwner,
    EmptyOwnerRepositoryOrRef,
    UnusableHostUrl,
    PathDoesNotIdentifyRepository,
}
