use actionlint_diagnostics::source_text::Span;
use actionlint_yaml_syntax::CoreSchemaScalarKind;
use actionlint_yaml_syntax::ScalarStyle;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateProblem {
    pub span: Span,
    pub kind: TemplateProblemKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateProblemKind {
    UnterminatedExpression { opening_delimiter_span: Span },
    InsertDirectiveWithParameters { parameter_count: usize },
    InsertDirectiveWithSurroundingText,
    InsertDirectiveOutsideMappingKey,
    NonScalarMappingKey,
    RecursiveAlias { anchor_span: Span },
    RunnerYamlEventLimitExceeded { limit: usize },
    ExpandedNestingDepthLimitExceeded { limit: usize },
    TagNotAllowedOnScalarStyle { style: ScalarStyle },
    UnsupportedScalarTag { resolved_tag: Option<String> },
    ScalarValueDoesNotMatchTag { tag_kind: CoreSchemaScalarKind },
}
