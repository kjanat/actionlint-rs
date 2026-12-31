use crate::DocumentId;
use crate::Host;
use crate::Id;
use std::ops::Range;
use std::sync::Arc;

/// A checkout can contain the same path at several revisions.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Repository {
    pub host: Host,
    pub owner: String,
    pub name: String,
}

/// Several call sites can select the same repository snapshot through different refs.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Revision {
    pub repository: Arc<Repository>,
    pub commit: Commit,
}
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Commit(pub String);
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum RevisionRequest {
    Named(String),
    Pinned(Commit),
    DefaultBranch,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum DocumentKind {
    Workflow,
    ActionManifest,
    Script,
    Dockerfile,
    Other,
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub enum FileOrigin {
    Local,
    Checkout(Arc<Revision>),
    Remote(Arc<Revision>),
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub struct File {
    pub kind: DocumentKind,
    pub origin: FileOrigin,
    pub path: String,
}

/// One immutable file snapshot. Cloning the source shares its identity and text.
#[derive(Clone)]
pub struct Source(Arc<(File, String, DocumentId)>);

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.file().fmt(f)
    }
}

impl Source {
    pub fn new(path: impl Into<String>, text: impl Into<String>) -> Self {
        Self::local(DocumentKind::Other, path, text)
    }

    pub fn local(kind: DocumentKind, path: impl Into<String>, text: impl Into<String>) -> Self {
        Self::from_file(
            File {
                kind,
                origin: FileOrigin::Local,
                path: path.into(),
            },
            text,
        )
    }

    pub fn from_file(file: File, text: impl Into<String>) -> Self {
        Self(Arc::new((file, text.into(), Id::fresh())))
    }

    pub fn key(&self) -> DocumentId {
        self.0.2
    }

    pub fn file(&self) -> &File {
        &self.0.0
    }

    pub fn text(&self) -> &str {
        &self.0.1
    }

    pub fn size(&self) -> usize {
        self.text().len()
    }

    /// Byte offsets are local to this snapshot and must bound valid UTF-8.
    pub fn span(&self, bytes: Range<usize>) -> Option<Span> {
        self.text().get(bytes.clone())?;
        Some(Span {
            source: self.clone(),
            bytes,
        })
    }

    pub fn whole(&self) -> Span {
        Span {
            source: self.clone(),
            bytes: 0..self.size(),
        }
    }
}

/// A checked half-open range that can always recover its original spelling.
#[derive(Clone, Debug)]
pub struct Span {
    source: Source,
    bytes: Range<usize>,
}

impl PartialEq for Span {
    fn eq(&self, other: &Self) -> bool {
        self.source.key() == other.source.key() && self.bytes == other.bytes
    }
}
impl Eq for Span {}

impl Span {
    pub fn source(&self) -> &Source {
        &self.source
    }

    pub fn bytes(&self) -> Range<usize> {
        self.bytes.clone()
    }

    pub fn text(&self) -> &str {
        &self.source.text()[self.bytes.clone()]
    }

    pub fn line(&self) -> usize {
        let bytes = self.source.text().as_bytes();
        bytes[..self.bytes.start]
            .iter()
            .enumerate()
            .filter(|&(i, &b)| b == b'\n' || (b == b'\r' && bytes.get(i + 1) != Some(&b'\n')))
            .count()
            + 1
    }

    pub fn bind<T>(&self, value: T) -> Located<T> {
        Located {
            key: Id::fresh(),
            span: self.clone(),
            value,
        }
    }
}

/// A decoded value and the source that supplied it.
#[derive(Debug, PartialEq, Eq)]
pub struct Located<T> {
    key: Id<Located<T>>,
    pub span: Span,
    pub value: T,
}

impl<T: Clone> Located<T> {
    /// Allocates a distinct occurrence for subsequent edits. Borrow this
    /// occurrence when referring to the original declaration.
    pub fn detached(&self) -> Self {
        self.span.bind(self.value.clone())
    }
}

impl<T> Located<T> {
    /// Distinguishes two occurrences even at the same alias expansion site.
    pub fn key(&self) -> Id<Located<T>> {
        self.key
    }
}

/// Source fragments rejected by a front end. Keep these alongside the
/// successfully constructed declarations, never as placeholder valid jobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fragment {
    pub source: Span,
    pub problem: SyntaxProblem,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyntaxProblem {
    MissingField(String),
    UnexpectedField(String),
    ConflictingFields(Vec<String>),
    Malformed,
    Unsupported(String),
    Incomplete,
}
