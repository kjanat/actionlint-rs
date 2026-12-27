use crate::parser::DocumentState;
use crate::parser::Parser;
use crate::syntax_problems::YamlSyntaxProblemKind;
use crate::syntax_tree::AnchorDefinitionId;
use crate::syntax_tree::Directive;
use crate::syntax_tree::DirectiveKind;
use crate::syntax_tree::YamlDocument;
use crate::tokens::Token;
use crate::tokens::TokenKind;

impl Parser<'_> {
    pub(crate) fn parse_stream(&mut self) -> Vec<YamlDocument> {
        self.take();
        let mut documents = Vec::new();
        if matches!(self.peek(), TokenKind::DocumentEnd) {
            // YamlDotNet 5.3.0 reads a leading document end marker as an implicit document without
            // content.
            //
            // - The implicit document: [`Parser.cs`, lines 250 to 260][implicit-document]
            // - The missing content: [`Parser.cs`, lines 554 to 561][missing-content]
            //
            // [implicit-document]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Parser.cs#L250-L260
            // [missing-content]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Parser.cs#L554-L561
            let span = self.peek_span();
            self.report(
                YamlSyntaxProblemKind::DocumentEndMarkerBeforeAnyDocument,
                span,
            );
        }
        while !self.node_count_limit_exceeded {
            match self.peek() {
                TokenKind::StreamEnd => break,
                TokenKind::DocumentEnd => {
                    self.take();
                }
                TokenKind::StreamStart
                | TokenKind::Directive(_)
                | TokenKind::DocumentStart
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
                | TokenKind::Anchor(_)
                | TokenKind::Tag(_)
                | TokenKind::Scalar(_) => {
                    let first = documents.is_empty();
                    documents.push(self.parse_document(first));
                }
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
                kind @ (TokenKind::StreamStart
                | TokenKind::StreamEnd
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
                | TokenKind::Anchor(_)
                | TokenKind::Tag(_)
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
            };
            match &kind {
                DirectiveKind::YamlVersion { major, minor } => {
                    if yaml_directive_seen {
                        self.report(YamlSyntaxProblemKind::DuplicateYamlDirective, token.span);
                    }
                    yaml_directive_seen = true;
                    if (*major, *minor) != (1, 1) {
                        // YamlDotNet 5.3.0 reads only YAML version 1.1.
                        //
                        // - [`Parser.cs`, lines 321 to 324][yaml-version]
                        //
                        // [yaml-version]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Parser.cs#L321-L324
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

    fn parse_document(&mut self, first: bool) -> YamlDocument {
        self.document = DocumentState::default();
        let directives = self.parse_directives();
        let declares_directives = directives.iter().any(|directive| {
            matches!(
                directive.kind,
                DirectiveKind::YamlVersion { .. } | DirectiveKind::TagHandle { .. }
            )
        });
        if declares_directives {
            self.tag_handles_of_earlier_documents.clear();
        }
        let start_marker = if matches!(self.peek(), TokenKind::DocumentStart) {
            Some(self.take().span)
        } else {
            if let Some(last) = directives.last() {
                self.report(
                    YamlSyntaxProblemKind::DirectiveWithoutDocumentStart,
                    last.span,
                );
            } else if !first {
                // YamlDotNet 5.3.0 requires a document start marker on every document after the
                // first.
                //
                // - [`Parser.cs`, lines 264 to 274][document-start]
                //
                // [document-start]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Parser.cs#L264-L274
                let span = self.peek_span();
                self.report(YamlSyntaxProblemKind::MissingDocumentStartMarker, span);
            }
            None
        };
        let root = self.parse_node(false);
        let mut content_after_root_reported = false;
        while !self.node_count_limit_exceeded && !self.peek().ends_document() {
            if !content_after_root_reported {
                let span = self.peek_span();
                self.report_unless_reported_at(
                    YamlSyntaxProblemKind::ContentAfterDocumentRoot,
                    span,
                );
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
        if declares_directives {
            self.tag_handles_of_earlier_documents = state.tag_handles.clone();
        }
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
