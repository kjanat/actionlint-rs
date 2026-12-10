use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptComment {
    pub byte_range: Range<usize>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptWriteTarget {
    StandardOutput,
    StandardError,
    File { path_byte_range: Range<usize> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptWrite {
    pub target: ScriptWriteTarget,
    pub written_byte_ranges: Vec<Range<usize>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScriptCommentsAndWrites {
    pub comments: Vec<ScriptComment>,
    pub writes: Vec<ScriptWrite>,
}

pub trait ScriptCommentAndWriteReader {
    type Script<'text>;

    fn comments_and_writes(&self, script: &Self::Script<'_>) -> ScriptCommentsAndWrites;
}
