mod collections;
mod documents;

use std::collections::HashMap;
use std::collections::HashSet;

use actionlint_diagnostics::source_text::Span;

use crate::positions::empty_span_at;
use crate::scalar_source_map::ScalarSourceMap;
use crate::scanner::Scanner;
use crate::syntax_problems::GithubYamlVerdict;
use crate::syntax_problems::NodePropertyKind;
use crate::syntax_problems::YamlSyntaxProblem;
use crate::syntax_problems::YamlSyntaxProblemKind;
use crate::syntax_tree::AliasNode;
use crate::syntax_tree::Anchor;
use crate::syntax_tree::AnchorDefinition;
use crate::syntax_tree::AnchorDefinitionId;
use crate::syntax_tree::Node;
use crate::syntax_tree::NodeKind;
use crate::syntax_tree::NodeProperties;
use crate::syntax_tree::OmissionReason;
use crate::syntax_tree::ScalarNode;
use crate::syntax_tree::ScalarStyle;
use crate::syntax_tree::Tag;
use crate::syntax_tree::TagNotation;
use crate::tokens::Token;
use crate::tokens::TokenKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseLimits {
    pub maximum_nesting_depth: usize,
    pub maximum_node_count: usize,
}

impl Default for ParseLimits {
    fn default() -> Self {
        Self {
            maximum_nesting_depth: 256,
            maximum_node_count: 200_000,
        }
    }
}

#[derive(Debug, Default)]
struct DocumentState {
    anchor_definitions: Vec<AnchorDefinition>,
    used_anchor_definitions: HashSet<AnchorDefinitionId>,
    anchors_by_name: HashMap<String, AnchorDefinitionId>,
    tag_handles: Vec<(String, String)>,
}

pub(crate) struct Parser<'text> {
    scanner: Scanner<'text>,
    limits: ParseLimits,
    problems: Vec<YamlSyntaxProblem>,
    reasons_for_incompleteness: Vec<OmissionReason>,
    node_count: usize,
    depth: usize,
    node_count_limit_exceeded: bool,
    previous_token_end: usize,
    document: DocumentState,
    tag_handles_of_earlier_documents: Vec<(String, String)>,
}

impl<'text> Parser<'text> {
    pub(crate) fn new(text: &'text str, limits: ParseLimits) -> Self {
        Self {
            scanner: Scanner::new(text, limits.maximum_nesting_depth),
            limits,
            problems: Vec::new(),
            reasons_for_incompleteness: Vec::new(),
            node_count: 0,
            depth: 0,
            node_count_limit_exceeded: false,
            previous_token_end: 0,
            document: DocumentState::default(),
            tag_handles_of_earlier_documents: Vec::new(),
        }
    }

    pub(crate) fn into_scanner_and_problems(
        self,
    ) -> (Scanner<'text>, Vec<YamlSyntaxProblem>, Vec<OmissionReason>) {
        (self.scanner, self.problems, self.reasons_for_incompleteness)
    }

    fn peek(&mut self) -> &TokenKind {
        &self.scanner.peek_token().kind
    }

    fn peek_span(&mut self) -> Span {
        self.scanner.peek_token().span
    }

    fn take(&mut self) -> Token {
        let token = self.scanner.next_token();
        if token.kind != TokenKind::BlockEnd {
            self.previous_token_end = token.span.end().to_usize();
        }
        token
    }

    fn report(&mut self, kind: YamlSyntaxProblemKind, span: Span) {
        if kind.github_verdict() == GithubYamlVerdict::RejectsTheFile {
            let required_key_problem =
                recent_problems_from(&self.scanner.problems, span).position(|problem| {
                    problem.span == span
                        && problem.kind == YamlSyntaxProblemKind::MissingMappingValueIndicator
                });
            if let Some(offset_from_end) = required_key_problem {
                let index = self.scanner.problems.len() - 1 - offset_from_end;
                self.scanner.problems.remove(index);
            }
        }
        self.problems.push(YamlSyntaxProblem { span, kind });
    }

    fn report_unless_reported_at(&mut self, kind: YamlSyntaxProblemKind, span: Span) {
        let already_reported = recent_problems_from(&self.problems, span)
            .chain(recent_problems_from(&self.scanner.problems, span))
            .any(|problem| problem.span == span);
        if !already_reported {
            self.report(kind, span);
        }
    }

    fn record_incompleteness(&mut self, reason: OmissionReason) {
        if !self.reasons_for_incompleteness.contains(&reason) {
            self.reasons_for_incompleteness.push(reason);
        }
    }

    fn empty_node_at(&self, position: usize) -> Node {
        Node {
            span: empty_span_at(position),
            properties: NodeProperties::default(),
            kind: NodeKind::Scalar(empty_scalar_at(position)),
        }
    }

    fn put_back(&mut self, token: Token, previous_token_end: usize) {
        self.scanner.put_back_token(token);
        self.previous_token_end = previous_token_end;
    }

    fn parse_properties(&mut self) -> (NodeProperties, Option<Span>) {
        let mut properties = NodeProperties::default();
        let mut covered: Option<Span> = None;
        loop {
            let previous_token_end = self.previous_token_end;
            let token = self.take();
            match token.kind {
                TokenKind::Anchor(_) if properties.anchor.is_some() => {
                    self.report(
                        YamlSyntaxProblemKind::DuplicateNodeProperty {
                            property: NodePropertyKind::Anchor,
                        },
                        token.span,
                    );
                }
                TokenKind::Anchor(name) => {
                    let definition = self.define_anchor(&name, token.span);
                    properties.anchor = Some(Anchor {
                        name,
                        span: token.span,
                        definition,
                    });
                }
                TokenKind::Tag(_) if properties.tag.is_some() => {
                    self.report(
                        YamlSyntaxProblemKind::DuplicateNodeProperty {
                            property: NodePropertyKind::Tag,
                        },
                        token.span,
                    );
                }
                TokenKind::Tag(notation) => {
                    let resolved = self.resolve_tag(&notation, token.span);
                    properties.tag = Some(Tag {
                        span: token.span,
                        notation,
                        resolved,
                    });
                }
                kind @ (TokenKind::StreamStart
                | TokenKind::StreamEnd
                | TokenKind::Directive(_)
                | TokenKind::DocumentStart
                | TokenKind::DocumentEnd
                | TokenKind::BlockSequenceStart
                | TokenKind::BlockMappingStart
                | TokenKind::BlockEnd
                | TokenKind::FlowSequenceStart
                | TokenKind::FlowSequenceEnd
                | TokenKind::FlowMappingStart
                | TokenKind::FlowMappingEnd
                | TokenKind::BlockEntry
                | TokenKind::FlowEntry
                | TokenKind::Key { .. }
                | TokenKind::Value
                | TokenKind::Alias(_)
                | TokenKind::Scalar(_)) => {
                    self.put_back(
                        Token {
                            kind,
                            span: token.span,
                        },
                        previous_token_end,
                    );
                    break;
                }
            }
            covered = Some(covered.map_or(token.span, |span| span.cover(token.span)));
        }
        (properties, covered)
    }

    fn define_anchor(&mut self, name: &str, span: Span) -> AnchorDefinitionId {
        let identifier = AnchorDefinitionId(self.document.anchor_definitions.len());
        if self
            .document
            .anchors_by_name
            .insert(name.to_owned(), identifier)
            .is_some()
        {
            self.report(
                YamlSyntaxProblemKind::DuplicateAnchor {
                    name: name.to_owned(),
                },
                span,
            );
        }
        self.document.anchor_definitions.push(AnchorDefinition {
            name: name.to_owned(),
            anchor_span: span,
            node_span: span,
        });
        identifier
    }

    fn resolve_tag(&mut self, notation: &TagNotation, span: Span) -> Option<String> {
        let (handle, suffix) = match notation {
            TagNotation::Verbatim { uri } => return Some(uri.clone()),
            TagNotation::NonSpecific => return None,
            TagNotation::Shorthand { handle, suffix } => (handle, suffix),
        };
        let find = |handles: &[(String, String)]| {
            handles
                .iter()
                .find(|(declared_handle, _)| declared_handle == handle)
                .map(|(_, prefix)| prefix.clone())
        };
        let declared = find(&self.document.tag_handles);
        let inherited = declared
            .is_none()
            .then(|| find(&self.tag_handles_of_earlier_documents))
            .flatten();
        if inherited.is_some() {
            // YamlDotNet 5.3.0 keeps `%TAG` directives for later documents without directives.
            //
            // - [`Parser.cs`, lines 346 to 353][kept-tag-directives]
            //
            // [kept-tag-directives]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Parser.cs#L346-L353
            self.report(
                YamlSyntaxProblemKind::TagHandleDeclaredInAnEarlierDocument {
                    handle: handle.clone(),
                },
                span,
            );
        }
        let prefix = declared.or(inherited).or(match handle.as_str() {
            "!" => Some("!".to_owned()),
            "!!" => Some("tag:yaml.org,2002:".to_owned()),
            _ => None,
        });
        match prefix {
            Some(prefix) => Some(format!("{prefix}{suffix}")),
            None => {
                self.report(
                    YamlSyntaxProblemKind::UndefinedTagHandle {
                        handle: handle.clone(),
                    },
                    span,
                );
                None
            }
        }
    }

    fn parse_node(&mut self, indentless_sequence_allowed: bool) -> Node {
        if self.node_count_limit_exceeded {
            return Node {
                span: empty_span_at(self.previous_token_end),
                properties: NodeProperties::default(),
                kind: NodeKind::Omitted(OmissionReason::NodeCountLimitExceeded),
            };
        }
        let (properties, properties_span) = self.parse_properties();
        let (kind, content_span) = match self.peek() {
            TokenKind::BlockSequenceStart => self.parse_collection(Self::parse_block_sequence),
            TokenKind::BlockMappingStart => self.parse_collection(Self::parse_block_mapping),
            TokenKind::FlowSequenceStart => self.parse_collection(Self::parse_flow_sequence),
            TokenKind::FlowMappingStart => self.parse_collection(Self::parse_flow_mapping),
            TokenKind::BlockEntry if indentless_sequence_allowed => {
                self.parse_collection(Self::parse_indentless_sequence)
            }
            TokenKind::StreamStart
            | TokenKind::StreamEnd
            | TokenKind::Directive(_)
            | TokenKind::DocumentStart
            | TokenKind::DocumentEnd
            | TokenKind::BlockEnd
            | TokenKind::FlowSequenceEnd
            | TokenKind::FlowMappingEnd
            | TokenKind::BlockEntry
            | TokenKind::FlowEntry
            | TokenKind::Key { .. }
            | TokenKind::Value
            | TokenKind::Alias(_)
            | TokenKind::Anchor(_)
            | TokenKind::Tag(_)
            | TokenKind::Scalar(_) => self.parse_leaf(properties_span),
        };
        let span = properties_span.map_or(content_span, |span| span.cover(content_span));
        if let Some(anchor) = &properties.anchor
            && let Some(definition) = self
                .document
                .anchor_definitions
                .get_mut(anchor.definition.0)
        {
            definition.node_span = span;
        }
        self.count_node(span);
        Node {
            span,
            properties,
            kind,
        }
    }

    fn parse_leaf(&mut self, properties_span: Option<Span>) -> (NodeKind, Span) {
        let previous_token_end = self.previous_token_end;
        let token = self.take();
        match token.kind {
            TokenKind::Scalar(scalar) => (
                NodeKind::Scalar(ScalarNode {
                    style: scalar.style,
                    content_span: token.span,
                    value: scalar.value,
                    source_map: scalar.source_map,
                }),
                token.span,
            ),
            TokenKind::Alias(name) => {
                if let Some(span) = properties_span {
                    self.report(YamlSyntaxProblemKind::AliasWithProperties, span);
                }
                (
                    NodeKind::Alias(self.resolve_alias(name, token.span)),
                    token.span,
                )
            }
            kind @ (TokenKind::StreamStart
            | TokenKind::StreamEnd
            | TokenKind::Directive(_)
            | TokenKind::DocumentStart
            | TokenKind::DocumentEnd
            | TokenKind::BlockSequenceStart
            | TokenKind::BlockMappingStart
            | TokenKind::BlockEnd
            | TokenKind::FlowSequenceStart
            | TokenKind::FlowSequenceEnd
            | TokenKind::FlowMappingStart
            | TokenKind::FlowMappingEnd
            | TokenKind::BlockEntry
            | TokenKind::FlowEntry
            | TokenKind::Key { .. }
            | TokenKind::Value
            | TokenKind::Anchor(_)
            | TokenKind::Tag(_)) => {
                self.put_back(
                    Token {
                        kind,
                        span: token.span,
                    },
                    previous_token_end,
                );
                let position =
                    properties_span.map_or(previous_token_end, |span| span.end().to_usize());
                (
                    NodeKind::Scalar(empty_scalar_at(position)),
                    empty_span_at(position),
                )
            }
        }
    }

    fn count_node(&mut self, span: Span) {
        self.node_count += 1;
        if self.node_count > self.limits.maximum_node_count && !self.node_count_limit_exceeded {
            self.node_count_limit_exceeded = true;
            let limit = self.limits.maximum_node_count;
            self.report(
                YamlSyntaxProblemKind::NodeCountLimitExceeded { limit },
                span,
            );
            self.record_incompleteness(OmissionReason::NodeCountLimitExceeded);
        }
    }

    fn resolve_alias(&mut self, name: String, span: Span) -> AliasNode {
        let anchor_definition = self.document.anchors_by_name.get(&name).copied();
        match anchor_definition {
            Some(identifier) => {
                self.document.used_anchor_definitions.insert(identifier);
            }
            None => self.report(
                YamlSyntaxProblemKind::UndefinedAlias { name: name.clone() },
                span,
            ),
        }
        AliasNode {
            name,
            anchor_definition,
        }
    }

    fn parse_collection(&mut self, parse: fn(&mut Self) -> (NodeKind, Span)) -> (NodeKind, Span) {
        if self.depth >= self.limits.maximum_nesting_depth {
            let span = self.skip_node();
            let limit = self.limits.maximum_nesting_depth;
            self.report(
                YamlSyntaxProblemKind::NestingDepthLimitExceeded { limit },
                span,
            );
            self.record_incompleteness(OmissionReason::NestingDepthLimitExceeded);
            return (
                NodeKind::Omitted(OmissionReason::NestingDepthLimitExceeded),
                span,
            );
        }
        self.depth += 1;
        let result = parse(self);
        self.depth -= 1;
        result
    }

    fn skip_node(&mut self) -> Span {
        let start = self.peek_span().start().to_usize();
        if matches!(self.peek(), TokenKind::BlockEntry) {
            loop {
                match self.peek() {
                    TokenKind::BlockEntry => {
                        self.take();
                    }
                    kind if kind.starts_node() => self.skip_balanced_tokens(),
                    TokenKind::StreamStart
                    | TokenKind::StreamEnd
                    | TokenKind::Directive(_)
                    | TokenKind::DocumentStart
                    | TokenKind::DocumentEnd
                    | TokenKind::BlockSequenceStart
                    | TokenKind::BlockMappingStart
                    | TokenKind::BlockEnd
                    | TokenKind::FlowSequenceStart
                    | TokenKind::FlowSequenceEnd
                    | TokenKind::FlowMappingStart
                    | TokenKind::FlowMappingEnd
                    | TokenKind::FlowEntry
                    | TokenKind::Key { .. }
                    | TokenKind::Value
                    | TokenKind::Alias(_)
                    | TokenKind::Anchor(_)
                    | TokenKind::Tag(_)
                    | TokenKind::Scalar(_) => break,
                }
            }
        } else {
            self.skip_balanced_tokens();
        }
        Span::between_offsets_saturating(start, self.previous_token_end.max(start))
    }

    fn skip_balanced_tokens(&mut self) {
        let mut depth = 0_usize;
        while !matches!(self.peek(), TokenKind::StreamEnd) {
            match self.peek() {
                TokenKind::Anchor(_) | TokenKind::Tag(_) => {}
                TokenKind::BlockSequenceStart
                | TokenKind::BlockMappingStart
                | TokenKind::FlowSequenceStart
                | TokenKind::FlowMappingStart => depth += 1,
                TokenKind::BlockEnd | TokenKind::FlowSequenceEnd | TokenKind::FlowMappingEnd => {
                    if depth == 0 {
                        break;
                    }
                    depth -= 1;
                    self.take();
                    if depth == 0 {
                        break;
                    }
                    continue;
                }
                TokenKind::Scalar(_) | TokenKind::Alias(_) if depth == 0 => {
                    self.take();
                    break;
                }
                _ if depth == 0 => break,
                TokenKind::StreamStart
                | TokenKind::StreamEnd
                | TokenKind::Directive(_)
                | TokenKind::DocumentStart
                | TokenKind::DocumentEnd
                | TokenKind::BlockEntry
                | TokenKind::FlowEntry
                | TokenKind::Key { .. }
                | TokenKind::Value
                | TokenKind::Alias(_)
                | TokenKind::Scalar(_) => {}
            }
            self.take();
        }
    }
}

fn recent_problems_from(
    problems: &[YamlSyntaxProblem],
    span: Span,
) -> impl Iterator<Item = &YamlSyntaxProblem> {
    problems
        .iter()
        .rev()
        .take_while(move |problem| problem.span.start() >= span.start())
}

fn empty_scalar_at(position: usize) -> ScalarNode {
    ScalarNode {
        style: ScalarStyle::Plain,
        content_span: empty_span_at(position),
        value: String::new(),
        source_map: ScalarSourceMap::empty_at(empty_span_at(position).start()),
    }
}
