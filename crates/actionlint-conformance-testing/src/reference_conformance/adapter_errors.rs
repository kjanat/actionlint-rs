use std::io::ErrorKind;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdapterError {
    MissingCheckout {
        path: PathBuf,
    },
    UnreadablePath {
        path: PathBuf,
        error_kind: ErrorKind,
    },
    NoFixtureFiles {
        directory: PathBuf,
    },
    FixtureStructureChanged {
        fixture: String,
        problem: FixtureStructureProblem,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixtureStructureProblem {
    FewerThanThreeDocuments { document_count: usize },
    UnreadableMetadata,
    MoreThanOneLimitInMetadata,
    MalformedExpectedErrors,
    UnexpectedTestBlockCount { expected: usize, found: usize },
    NotExactlyOneLiteralTemplate,
    UnrecognizedAssertion,
    ContradictoryExpectations,
}
