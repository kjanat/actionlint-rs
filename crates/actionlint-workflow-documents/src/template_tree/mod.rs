mod scalar_reading;
mod template_nodes;
mod template_problems;
mod template_scalar;
#[cfg(test)]
mod tests;
mod tree_reading;

pub(crate) use scalar_reading::without_whitespace_at_the_ends;
pub(crate) use template_nodes::{
    ExpressionMappingKey, KeyComparison, MappingKey, TemplateDocument, TemplateMapping,
    TemplateMappingEntry, TemplateNode, TemplateNodeKind,
};
pub use template_problems::{TemplateProblem, TemplateProblemKind};
pub(crate) use template_scalar::{
    ExpressionStringLiteral, InterpolatedString, InterpolationSegment, LiteralScalar,
    TemplateExpression, TemplateScalar,
};
pub(crate) use tree_reading::read_template_tree;
