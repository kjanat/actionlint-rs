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

use actionlint_diagnostics::source_text::RangeLookup;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;

pub use crate::alias_expansion::AliasExpansion;
pub use crate::alias_expansion::MAXIMUM_NODES_ADDED_BY_ALIASES;
pub use crate::alias_expansion::MAXIMUM_SOURCE_BYTES_ADDED_BY_ALIASES;
pub use crate::alias_expansion::measure_alias_expansion;
pub use crate::comments::Comment;
pub use crate::comments::CommentPlacement;
pub use crate::core_schema::CoreSchemaScalarKind;
pub use crate::core_schema::classify_plain_scalar;
pub use crate::node_at_span::NodeAtSpan;
pub use crate::node_at_span::NodePathSegment;
pub use crate::parser::ParseLimits;
pub use crate::scalar_source_map::ScalarSourceMap;
pub use crate::scalar_source_map::ScalarSourceSegment;
pub use crate::scalar_source_map::ScalarSourceSegmentOrigin;
pub use crate::syntax_problems::GithubYamlVerdict;
pub use crate::syntax_problems::NodePropertyKind;
pub use crate::syntax_problems::ScalarQuote;
pub use crate::syntax_problems::YamlSyntaxProblem;
pub use crate::syntax_problems::YamlSyntaxProblemKind;
pub use crate::syntax_problems::YamlTokenCategory;
pub use crate::syntax_tree::AliasNode;
pub use crate::syntax_tree::Anchor;
pub use crate::syntax_tree::AnchorDefinition;
pub use crate::syntax_tree::AnchorDefinitionId;
pub use crate::syntax_tree::BlockScalarChompingIndicator;
pub use crate::syntax_tree::BlockScalarHeader;
pub use crate::syntax_tree::CollectionStyle;
pub use crate::syntax_tree::Directive;
pub use crate::syntax_tree::DirectiveKind;
pub use crate::syntax_tree::MappingEntry;
pub use crate::syntax_tree::MappingKeyOrigin;
pub use crate::syntax_tree::MappingNode;
pub use crate::syntax_tree::Node;
pub use crate::syntax_tree::NodeKind;
pub use crate::syntax_tree::NodeProperties;
pub use crate::syntax_tree::OmissionReason;
pub use crate::syntax_tree::ScalarNode;
pub use crate::syntax_tree::ScalarStyle;
pub use crate::syntax_tree::SequenceNode;
pub use crate::syntax_tree::Tag;
pub use crate::syntax_tree::TagNotation;
pub use crate::syntax_tree::YamlDocument;
pub use crate::syntax_tree::YamlStream;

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
