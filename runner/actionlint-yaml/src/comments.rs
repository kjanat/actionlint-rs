use actionlint_diagnostics::source_text::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentPlacement {
    AloneOnLine,
    TrailingContent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Comment {
    pub span: Span,
    pub text_span: Span,
    pub placement: CommentPlacement,
    pub one_based_line: u32,
}
