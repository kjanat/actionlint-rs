mod alias_expansion;
mod comments;
mod core_schema;
mod node_at_span;
mod parser;
mod positions;
mod scalar_source_map;
mod scanner;
mod syntax_problems;
mod syntax_tree;
mod tokens;

use actionlint_source_text::{RangeLookup, SourceText, Span};

pub use crate::alias_expansion::{
    AliasExpansion, MAXIMUM_NODES_ADDED_BY_ALIASES, MAXIMUM_SOURCE_BYTES_ADDED_BY_ALIASES,
    measure_alias_expansion,
};
pub use crate::comments::{Comment, CommentPlacement};
pub use crate::core_schema::{CoreSchemaScalarKind, classify_plain_scalar};
pub use crate::node_at_span::{NodeAtSpan, NodePathSegment};
pub use crate::parser::ParseLimits;
pub use crate::scalar_source_map::{
    ScalarSourceMap, ScalarSourceSegment, ScalarSourceSegmentOrigin,
};
pub use crate::syntax_problems::{
    GithubYamlVerdict, NodePropertyKind, ScalarQuote, YamlSyntaxProblem, YamlSyntaxProblemKind,
    YamlTokenCategory,
};
pub use crate::syntax_tree::{
    AliasNode, Anchor, AnchorDefinition, AnchorDefinitionId, BlockScalarChompingIndicator,
    BlockScalarHeader, CollectionStyle, Directive, DirectiveKind, MappingEntry, MappingKeyOrigin,
    MappingNode, Node, NodeKind, NodeProperties, OmissionReason, ScalarNode, ScalarStyle,
    SequenceNode, Tag, TagNotation, YamlDocument, YamlStream,
};

pub fn parse_yaml(source: &SourceText) -> YamlStream {
    parse_yaml_with_limits(source, ParseLimits::default())
}

pub fn parse_yaml_with_limits(source: &SourceText, limits: ParseLimits) -> YamlStream {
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
    let (causes, misread_texts): (Vec<Span>, Vec<Span>) = distinct_problems
        .iter()
        .filter_map(|problem| Some((problem.span, problem.misread_text()?)))
        .unzip();
    let misread_texts = RangeLookup::of_spans(misread_texts);
    distinct_problems.retain(|problem| {
        !misread_texts
            .containing(problem.span)
            .any(|number| causes[number] != problem.span)
    });
    YamlStream {
        byte_order_mark: scanner.byte_order_mark,
        documents,
        comments: scanner.comments,
        syntax_problems: distinct_problems,
        reasons_for_incompleteness,
    }
}
