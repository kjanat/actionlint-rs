mod scalar_reading;
mod template_problems;
mod template_scalar;
mod template_tree;
mod tree_reading;

pub use crate::template_problems::{TemplateProblem, TemplateProblemKind};
pub use crate::template_scalar::{
    ExpressionStringLiteral, InsertDirective, InterpolatedString, InterpolationSegment,
    LiteralScalar, TemplateExpression, TemplateScalar, TextSegment,
};
pub use crate::template_tree::{
    AliasUse, ExpressionMappingKey, KeyComparison, MappingKey, SubtreeExpressions,
    TemplateDocument, TemplateMapping, TemplateMappingEntry, TemplateNode, TemplateNodeKind,
    TemplateSequence, UnavailableReason,
};
pub use crate::tree_reading::{
    RUNNER_TEMPLATE_NESTING_DEPTH_LIMIT, RUNNER_YAML_EVENT_LIMIT, read_template_tree,
};
