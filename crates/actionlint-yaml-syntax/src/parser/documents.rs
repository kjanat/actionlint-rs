use crate::parser::{DocumentState, Parser};
use crate::syntax_problems::YamlSyntaxProblemKind;
use crate::syntax_tree::{AnchorDefinitionId, Directive, DirectiveKind, YamlDocument};
use crate::tokens::{Token, TokenKind};

impl Parser<'_> {
    pub(crate) fn parse_stream(&mut self) -> Vec<YamlDocument> {
        self.take();
        let mut documents = Vec::new();
        while !self.node_count_limit_exceeded {
            match self.peek() {
                TokenKind::StreamEnd => break,
                TokenKind::DocumentEnd => {
                    self.take();
                }
                _ => documents.push(self.parse_document()),
            }
        }
        documents
    }

    fn parse_directives(&mut self) -> Vec<Directive> {
        let mut directives = Vec::new();
        let mut yaml_directive_seen = false;
        loop {
            let previous_token_end = self.previous_token_end;
            let token = self.take();
            let kind = match token.kind {
                TokenKind::Directive(kind) => kind,
                kind => {
                    self.put_back(
                        Token {
                            kind,
                            span: token.span,
                        },
                        previous_token_end,
                    );
                    break;
                }
            };
            match &kind {
                DirectiveKind::YamlVersion { major, minor } => {
                    if yaml_directive_seen {
                        self.report(YamlSyntaxProblemKind::DuplicateYamlDirective, token.span);
                    }
                    yaml_directive_seen = true;
                    if *major != 1 {
                        let (major, minor) = (*major, *minor);
                        self.report(
                            YamlSyntaxProblemKind::UnsupportedYamlVersion { major, minor },
                            token.span,
                        );
                    }
                }
                DirectiveKind::TagHandle { handle, prefix } => {
                    if self
                        .document
                        .tag_handles
                        .iter()
                        .any(|(declared, _)| declared == handle)
                    {
                        self.report(
                            YamlSyntaxProblemKind::DuplicateTagDirective {
                                handle: handle.clone(),
                            },
                            token.span,
                        );
                    }
                    self.document
                        .tag_handles
                        .push((handle.clone(), prefix.clone()));
                }
                DirectiveKind::Reserved { .. } => {}
            }
            directives.push(Directive {
                span: token.span,
                kind,
            });
        }
        directives
    }

    fn parse_document(&mut self) -> YamlDocument {
        self.document = DocumentState::default();
        let directives = self.parse_directives();
        let start_marker = if matches!(self.peek(), TokenKind::DocumentStart) {
            Some(self.take().span)
        } else {
            if let Some(last) = directives.last() {
                self.report(
                    YamlSyntaxProblemKind::DirectiveWithoutDocumentStart,
                    last.span,
                );
            }
            None
        };
        let root = self.parse_node(false);
        let mut content_after_root_reported = false;
        while !self.node_count_limit_exceeded && !self.peek().ends_document() {
            if !content_after_root_reported {
                let span = self.peek_span();
                self.report(YamlSyntaxProblemKind::ContentAfterDocumentRoot, span);
                content_after_root_reported = true;
            }
            if self.peek().starts_node() {
                self.parse_node(false);
            } else {
                self.take();
            }
        }
        let end_marker = matches!(self.peek(), TokenKind::DocumentEnd).then(|| self.take().span);
        let state = std::mem::take(&mut self.document);
        for (index, definition) in state.anchor_definitions.iter().enumerate() {
            if !state
                .used_anchor_definitions
                .contains(&AnchorDefinitionId(index))
            {
                self.report(
                    YamlSyntaxProblemKind::UnusedAnchor {
                        name: definition.name.clone(),
                    },
                    definition.anchor_span,
                );
            }
        }
        let first = directives
            .first()
            .map(|directive| directive.span)
            .or(start_marker)
            .unwrap_or(root.span);
        let last = end_marker.unwrap_or(root.span);
        YamlDocument {
            span: first.cover(last).cover(start_marker.unwrap_or(root.span)),
            directives,
            start_marker,
            root,
            end_marker,
            anchor_definitions: state.anchor_definitions,
        }
    }
}
