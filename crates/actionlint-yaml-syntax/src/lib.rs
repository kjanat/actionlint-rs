mod comments;
mod core_schema;
mod diagnostic_messages;
mod parser;
mod positions;
mod scalar_source_map;
mod scanner;
mod syntax_problems;
mod syntax_tree;
mod tokens;

use actionlint_diagnostic::{Completeness, Parsed};
use actionlint_source_text::SourceText;

pub use crate::comments::{Comment, CommentPlacement};
pub use crate::core_schema::{CoreSchemaScalarKind, classify_plain_scalar};
pub use crate::parser::ParseLimits;
pub use crate::scalar_source_map::{
    ScalarSourceMap, ScalarSourceSegment, ScalarSourceSegmentOrigin,
};
pub use crate::syntax_problems::{
    GithubYamlVerdict, NodePropertyKind, YamlSyntaxProblem, YamlSyntaxProblemKind,
    YamlTokenCategory,
};
pub use crate::syntax_tree::{
    AliasNode, Anchor, AnchorDefinition, AnchorDefinitionId, BlockScalarChompingIndicator,
    BlockScalarHeader, CollectionStyle, Directive, DirectiveKind, MappingEntry, MappingNode, Node,
    NodeKind, NodeProperties, OmissionReason, ScalarNode, ScalarStyle, SequenceNode, Tag,
    TagNotation, YamlDocument, YamlStream,
};

pub fn parse_yaml(source: &SourceText) -> Parsed<YamlStream> {
    parse_yaml_with_limits(source, ParseLimits::default())
}

pub fn parse_yaml_with_limits(source: &SourceText, limits: ParseLimits) -> Parsed<YamlStream> {
    let mut parser = parser::Parser::new(source.text(), limits);
    let documents = parser.parse_stream();
    let (scanner, mut problems, reasons_for_incompleteness) = parser.into_scanner_and_problems();
    problems.extend(scanner.problems);
    problems.sort_by_key(|problem| (problem.span.start(), problem.span.end()));
    let mut distinct_problems: Vec<YamlSyntaxProblem> = Vec::with_capacity(problems.len());
    for problem in problems {
        let already_kept = distinct_problems
            .iter()
            .rev()
            .take_while(|kept| kept.span == problem.span)
            .any(|kept| *kept == problem);
        if !already_kept {
            distinct_problems.push(problem);
        }
    }
    let problems = distinct_problems;
    let diagnostics = problems
        .iter()
        .filter_map(|problem| diagnostic_messages::syntax_diagnostic(problem, source.id()))
        .collect();
    let completeness = reasons_for_incompleteness
        .into_iter()
        .map(|reason| Completeness::incomplete(diagnostic_messages::incompleteness_reason(reason)))
        .fold(Completeness::complete(), Completeness::combined_with);
    Parsed {
        value: Some(YamlStream {
            byte_order_mark: scanner.byte_order_mark,
            documents,
            comments: scanner.comments,
            syntax_problems: problems,
        }),
        diagnostics,
        completeness,
    }
}
