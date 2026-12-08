//! A bounded YAML front end for the expression experiment.
//!
//! Coordinates deliberately follow actionlint's decoded-scalar convention.
//! In particular, its template prefix is a byte count, while positions inside
//! an expression count Unicode scalar values. This is not a source map for
//! folded, escaped, or multiline YAML strings.

use std::collections::{HashMap, HashSet};

use yaml_rust2::parser::{Event, Parser};
use yaml_rust2::scanner::{Marker, Scanner, TScalarStyle, Token, TokenType};

use crate::Diagnostic;
use actionlint_expression_syntax::{check_expression, expression_end};

pub const COVERAGE: &[&str] = &[
    "YAML syntax parsing with native parser diagnostics",
    "expressions in decoded YAML scalar values; comments and mapping keys excluded",
    "implicit expressions in job and step if conditions",
    "plain, quoted, literal, and folded YAML scalars",
    "YAML anchors and aliases with bounded traversal and recursion diagnostics",
];

pub const UNSUPPORTED: &[&str] = &[
    "complete workflow schema, field-specific expression availability, and type rules",
    "exact Go YAML parser error wording and YAML tag semantics",
    "expression checks in env mapping keys and source locations of tag-prefixed scalars",
    "multiple YAML documents and YAML merge-key semantics",
    "source-exact expression locations after YAML escapes, folding, and multiline content",
    "Unicode template-prefix columns preserve Go byte-offset quirks",
];

const MAX_SOURCE_BYTES: usize = 4 * 1024 * 1024;
const MAX_NODES: usize = 100_000;
const MAX_DEPTH: usize = 128;
const MAX_VISITS: usize = 100_000;

#[derive(Clone, Copy, Debug)]
struct Position {
    line: usize,
    column: usize,
}

impl Position {
    const START: Self = Self { line: 1, column: 1 };

    fn from_marker(marker: Marker) -> Self {
        // yaml-rust2 0.12 starts lines at 1 and columns at 0. Its Marker
        // documentation currently claims both are one-based.
        Self {
            line: marker.line(),
            column: marker.col() + 1,
        }
    }

    fn diagnostic(self, filepath: &str, kind: &str, message: impl Into<String>) -> Diagnostic {
        Diagnostic {
            message: message.into(),
            filepath: filepath.into(),
            kind: kind.into(),
            line: self.line,
            column: self.column,
        }
    }
}

#[derive(Debug)]
enum NodeKind {
    Scalar { value: String, style: TScalarStyle },
    Mapping(Vec<usize>),
    Sequence(Vec<usize>),
    Alias(usize),
    InvalidAlias,
}

#[derive(Debug)]
struct Node {
    kind: NodeKind,
    position: Position,
}

struct Anchor {
    name: String,
    position: Position,
}

struct Document {
    nodes: Vec<Node>,
    root: Option<usize>,
    diagnostics: Vec<Diagnostic>,
}

fn parse_document(source: &str, filepath: &str) -> Result<Document, Diagnostic> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(Position::START.diagnostic(
            filepath,
            "prototype-limit",
            format!("workflow exceeds prototype input limit of {MAX_SOURCE_BYTES} bytes"),
        ));
    }

    // The event parser assigns increasing anchor IDs but discards anchor names
    // and their locations. Retain only those tokens in a separate scan. This
    // also lets anchored scalar locations match the Go node's anchor location.
    let mut anchor_tokens = Vec::new();
    for (index, Token(marker, token)) in Scanner::new(source.chars()).enumerate() {
        if index == MAX_NODES * 4 {
            return Err(Position::from_marker(marker).diagnostic(
                filepath,
                "prototype-limit",
                "workflow exceeds prototype YAML token limit",
            ));
        }
        if let TokenType::Anchor(name) = token {
            anchor_tokens.push(Anchor {
                name,
                position: Position::from_marker(marker),
            });
        }
    }

    let mut parser = Parser::new_from_str(source);
    let mut nodes: Vec<Node> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    let mut anchors = HashMap::new();
    let mut used_anchors = HashSet::new();
    let mut root = None;
    let mut documents = 0;
    let mut diagnostics = Vec::new();
    let source_lines: Vec<&str> = source.lines().collect();

    loop {
        let (event, marker) = parser.next_token().map_err(|error| {
            Position::from_marker(*error.marker()).diagnostic(
                filepath,
                "syntax-check",
                format!("could not parse as YAML: {}", error.info()),
            )
        })?;
        let mut position = Position::from_marker(marker);
        let (kind, anchor, container) = match event {
            Event::StreamEnd => break,
            Event::DocumentStart => {
                documents += 1;
                if documents > 1 {
                    return Err(position.diagnostic(
                        filepath,
                        "prototype-unsupported",
                        "multiple YAML documents are outside prototype coverage",
                    ));
                }
                continue;
            }
            Event::SequenceEnd | Event::MappingEnd => {
                stack.pop();
                continue;
            }
            Event::Scalar(value, style, anchor, _) => {
                if matches!(style, TScalarStyle::Literal | TScalarStyle::Folded) {
                    position = block_header_position(&source_lines, position, style);
                }
                (NodeKind::Scalar { value, style }, anchor, false)
            }
            Event::MappingStart(anchor, _) => (NodeKind::Mapping(Vec::new()), anchor, true),
            Event::SequenceStart(anchor, _) => (NodeKind::Sequence(Vec::new()), anchor, true),
            Event::Alias(anchor) => {
                used_anchors.insert(anchor);
                if let Some(definition) = anchor_tokens.get(anchor - 1)
                    && definition.name.contains('+')
                {
                    diagnostics.push(position.diagnostic(
                        filepath,
                        "syntax-check",
                        format!(
                            "alias name {:?} contains '+' which is not allowed by GitHub Actions",
                            definition.name
                        ),
                    ));
                }
                let Some(&target) = anchors.get(&anchor) else {
                    return Err(position.diagnostic(
                        filepath,
                        "syntax-check",
                        "unresolved YAML alias",
                    ));
                };
                let kind = if stack.contains(&target) {
                    let definition = &anchor_tokens[anchor - 1];
                    diagnostics.push(position.diagnostic(
                        filepath,
                        "syntax-check",
                        format!(
                            "recursive alias {:?} is found. anchor was declared at line:{}, column:{}",
                            definition.name, definition.position.line, definition.position.column,
                        ),
                    ));
                    NodeKind::InvalidAlias
                } else {
                    NodeKind::Alias(target)
                };
                (kind, 0, false)
            }
            _ => continue,
        };

        if nodes.len() == MAX_NODES || (container && stack.len() == MAX_DEPTH) {
            return Err(position.diagnostic(
                filepath,
                "prototype-limit",
                "workflow exceeds prototype YAML node or nesting limit",
            ));
        }
        if anchor != 0 {
            if let Some(definition) = anchor_tokens.get(anchor - 1) {
                position = definition.position;
                if definition.name.contains('+') {
                    diagnostics.push(position.diagnostic(
                        filepath,
                        "syntax-check",
                        format!(
                            "anchor name {:?} contains '+' which is not allowed by GitHub Actions",
                            definition.name
                        ),
                    ));
                }
            }
            anchors.insert(anchor, nodes.len());
        }
        let id = nodes.len();
        nodes.push(Node { kind, position });
        if let Some(parent) = stack.last() {
            match &mut nodes[*parent].kind {
                NodeKind::Mapping(children) | NodeKind::Sequence(children) => children.push(id),
                _ => unreachable!("only containers are pushed on the parser stack"),
            }
        } else {
            root = Some(id);
        }
        if container {
            stack.push(id);
        }
    }

    for (&id, &node) in &anchors {
        if !used_anchors.contains(&id)
            && let Some(anchor) = anchor_tokens.get(id - 1)
        {
            diagnostics.push(nodes[node].position.diagnostic(
                filepath,
                "syntax-check",
                format!("anchor {:?} is defined but not used", anchor.name),
            ));
        }
    }
    Ok(Document {
        nodes,
        root,
        diagnostics,
    })
}

fn block_header_position(lines: &[&str], position: Position, style: TScalarStyle) -> Position {
    // Nonempty block scalars are marked at their first content line by
    // yaml-rust2. Only blank lines can occur between that line and the header.
    // Rescan the preceding nonblank line on its own: an empty block token then
    // retains the actual indicator location, including quoted keys/comments.
    let Some((index, line)) = lines
        .iter()
        .enumerate()
        .take(position.line.saturating_sub(1))
        .rev()
        .find(|(_, line)| !line.trim().is_empty())
    else {
        return position;
    };
    for Token(marker, token) in Scanner::new(line.chars()) {
        if let TokenType::Scalar(candidate_style, _) = token
            && candidate_style == style
        {
            return Position {
                line: index + 1,
                column: marker.col() + 1,
            };
        }
    }
    position
}

/// Lint a single in-memory workflow. Unsupported coverage is always returned by
/// the public wrapper, including when this function returns no diagnostics.
pub fn lint_workflow(source: &str, filepath: &str) -> Vec<Diagnostic> {
    let document = match parse_document(source, filepath) {
        Ok(document) => document,
        Err(diagnostic) => return vec![diagnostic],
    };
    let mut diagnostics = document.diagnostics;
    let Some(root) = document.root else {
        diagnostics.push(Position::START.diagnostic(filepath, "syntax-check", "workflow is empty"));
        return diagnostics;
    };
    let root_node = &document.nodes[root];
    match &root_node.kind {
        NodeKind::Mapping(_) => {}
        NodeKind::Scalar { value, .. } if value.is_empty() => {
            diagnostics.push(root_node.position.diagnostic(
                filepath,
                "syntax-check",
                "workflow is empty",
            ));
            return diagnostics;
        }
        kind => {
            let name = match kind {
                NodeKind::Sequence(_) => "sequence",
                NodeKind::Scalar { .. } => "scalar",
                _ => "alias",
            };
            diagnostics.push(root_node.position.diagnostic(
                filepath,
                "syntax-check",
                format!("\"workflow\" section is {name} node but mapping node is expected"),
            ));
            return diagnostics;
        }
    }
    let mut walker = Walker {
        nodes: &document.nodes,
        filepath,
        diagnostics: &mut diagnostics,
        visits: 0,
        limit_reported: false,
    };
    walker.walk(root, &mut Vec::new(), 0);
    diagnostics
}

struct Walker<'a> {
    nodes: &'a [Node],
    filepath: &'a str,
    diagnostics: &'a mut Vec<Diagnostic>,
    visits: usize,
    limit_reported: bool,
}

impl Walker<'_> {
    fn walk(&mut self, id: usize, path: &mut Vec<String>, depth: usize) {
        if self.limit_reported {
            return;
        }
        let node = &self.nodes[id];
        self.visits += 1;
        if self.visits > MAX_VISITS || depth > MAX_DEPTH {
            self.diagnostics.push(node.position.diagnostic(
                self.filepath,
                "prototype-limit",
                "workflow exceeds prototype alias traversal or nesting limit",
            ));
            self.limit_reported = true;
            return;
        }
        match &node.kind {
            NodeKind::Alias(target) => self.walk(*target, path, depth + 1),
            NodeKind::InvalidAlias => {}
            NodeKind::Scalar { value, style } => {
                self.check_scalar(value, *style, node.position, path)
            }
            NodeKind::Sequence(children) => {
                path.push("[]".into());
                for child in children {
                    self.walk(*child, path, depth + 1);
                }
                path.pop();
            }
            NodeKind::Mapping(children) => {
                for pair in children.as_chunks::<2>().0 {
                    let key = self.scalar_key(pair[0]);
                    if key.as_deref() == Some("<<") {
                        self.diagnostics
                            .push(self.nodes[pair[0]].position.diagnostic(
                                self.filepath,
                                "prototype-unsupported",
                                "YAML merge keys are outside prototype coverage",
                            ));
                    }
                    path.push(key.unwrap_or_default());
                    self.walk(pair[1], path, depth + 1);
                    path.pop();
                }
            }
        }
    }

    fn scalar_key(&self, mut id: usize) -> Option<String> {
        for _ in 0..MAX_DEPTH {
            match &self.nodes[id].kind {
                NodeKind::Scalar { value, .. } => return Some(value.to_ascii_lowercase()),
                NodeKind::Alias(target) => id = *target,
                _ => return None,
            }
        }
        None
    }

    fn check_scalar(
        &mut self,
        value: &str,
        style: TScalarStyle,
        position: Position,
        path: &[String],
    ) {
        let mut cursor = 0;
        let quoted = matches!(
            style,
            TScalarStyle::SingleQuoted | TScalarStyle::DoubleQuoted
        );
        let mut found_expression = false;
        while let Some(relative_start) = value[cursor..].find("${{") {
            found_expression = true;
            let start = cursor + relative_start + 3;
            let remaining = &value[start..];
            let end = expression_end(remaining);
            let expression = &remaining[..end.unwrap_or(remaining.len())];
            let errors = check_expression(expression);
            let invalid = !errors.is_empty();
            for error in errors {
                let (line_offset, column_offset) = expression_position(expression, error.offset);
                self.diagnostics.push(
                    Position {
                        line: position.line + line_offset,
                        column: position.column + usize::from(quoted) + start + column_offset,
                    }
                    .diagnostic(self.filepath, "expression", error.message),
                );
            }
            // Like the reference rule, stop after an invalid expression in a
            // scalar so recovery does not invent downstream diagnostics.
            if invalid || end.is_none() {
                return;
            }
            cursor = start + end.expect("checked above");
        }
        if !found_expression && is_if_condition(path) {
            // Quoted implicit if conditions intentionally do not add a quote
            // offset, matching Go's separate checkIfCondition code path.
            let expression = format!("{value}}}}}");
            for error in check_expression(&expression) {
                let (line_offset, column_offset) = expression_position(&expression, error.offset);
                self.diagnostics.push(
                    Position {
                        line: position.line + line_offset,
                        column: position.column + column_offset,
                    }
                    .diagnostic(self.filepath, "expression", error.message),
                );
            }
        }
    }
}

fn is_if_condition(path: &[String]) -> bool {
    matches!(path, [jobs, _, condition] if jobs == "jobs" && condition == "if")
        || matches!(path, [jobs, _, steps, item, condition]
            if jobs == "jobs" && steps == "steps" && item == "[]" && condition == "if")
}

/// Convert a byte offset within an expression to the Go lexer's relative
/// Unicode coordinates. The caller applies Go's scalar base separately.
fn expression_position(source: &str, offset: usize) -> (usize, usize) {
    let mut offset = offset.min(source.len());
    while !source.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = &source[..offset];
    let line = before.bytes().filter(|&byte| byte == b'\n').count();
    let column = before
        .rsplit('\n')
        .next()
        .unwrap_or_default()
        .chars()
        .count();
    (line, column)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expression_errors(source: &str) -> Vec<Diagnostic> {
        lint_workflow(source, "test.yaml")
            .into_iter()
            .filter(|error| error.kind == "expression")
            .collect()
    }

    #[test]
    fn malformed_yaml_is_a_syntax_diagnostic() {
        let errors = lint_workflow("jobs: [unterminated", "broken.yaml");
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].kind, "syntax-check");
        assert_eq!(errors[0].filepath, "broken.yaml");
        assert!(errors[0].message.starts_with("could not parse as YAML:"));
        assert!(errors[0].line >= 1 && errors[0].column >= 1);
    }

    #[test]
    fn comments_and_mapping_keys_are_not_expression_values() {
        let errors = expression_errors(
            "# ${{ missing }}\nenv:\n  '${{ missing }}': safe # ${{ missing }}\n  VALUE: ${{ missing }}\n",
        );
        assert_eq!(errors.len(), 1);
        assert_eq!((errors[0].line, errors[0].column), (4, 14));
    }

    #[test]
    fn quoted_delimiters_do_not_hide_later_expressions() {
        let errors = expression_errors("name: ${{ '}}' }} ${{ missing }}\n");
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].column, 23);
    }

    #[test]
    fn yaml_quotes_are_decoded_before_expression_parsing() {
        assert!(expression_errors("name: '${{ ''}}'' }}'\n").is_empty());
        let errors = expression_errors("name: \"${{ missing }}\"\n");
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].column, 12);
    }

    #[test]
    fn unicode_prefix_preserves_reference_byte_offset() {
        let errors = expression_errors("name: café ${{ missing }}\n");
        assert_eq!(errors.len(), 1);
        assert_eq!((errors[0].line, errors[0].column), (1, 17));
        assert_eq!(expression_position("'é' + missing", 7), (0, 6));
    }

    #[test]
    fn literal_and_folded_scalars_preserve_reference_header_base() {
        for indicator in ["|", ">-"] {
            let errors = expression_errors(&format!(
                "name: {indicator}\n  prefix\n  ${{{{ missing }}}}\n"
            ));
            assert_eq!(errors.len(), 1);
            assert_eq!((errors[0].line, errors[0].column), (1, 18));
        }
    }

    #[test]
    fn implicit_conditions_only_apply_to_job_and_step_if() {
        let source = "on:\n  workflow_dispatch:\n    inputs:\n      if:\n        default: harmless\njobs:\n  test:\n    if: missing\n    steps:\n      - if: true\n        with:\n          if: harmless\n      - if: missing\n";
        let errors = expression_errors(source);
        assert_eq!(errors.len(), 2);
        assert_eq!((errors[0].line, errors[1].line), (8, 13));
    }

    #[test]
    fn aliases_are_walked_at_the_definition_location() {
        let errors = expression_errors(
            "env: &values\n  VALUE: ${{ missing }}\njobs:\n  test:\n    env: *values\n",
        );
        assert_eq!(errors.len(), 2);
        assert_eq!((errors[0].line, errors[0].column), (2, 14));
        assert_eq!(errors[0], errors[1]);
    }

    #[test]
    fn recursive_and_unknown_aliases_report_diagnostics() {
        let recursive = lint_workflow("env: &values {VALUE: *values}\n", "test.yaml");
        assert!(
            recursive
                .iter()
                .any(|error| error.message.contains("recursive alias"))
        );
        let unknown = lint_workflow("env: *missing\n", "test.yaml");
        assert_eq!(unknown[0].kind, "syntax-check");
    }

    #[test]
    fn invalid_anchor_names_are_reported_at_definition_and_use() {
        let errors = lint_workflow(
            "env: &values+ {VALUE: value}\njobs: {test: {env: *values+}}\n",
            "test.yaml",
        );
        assert_eq!(errors.len(), 2);
        assert!(errors[0].message.starts_with("anchor name \"values+\""));
        assert!(errors[1].message.starts_with("alias name \"values+\""));
        assert_eq!((errors[0].line, errors[1].line), (1, 2));
    }

    #[test]
    fn empty_and_non_mapping_documents_are_rejected() {
        assert_eq!(
            lint_workflow("# comment\n", "test.yaml")[0].message,
            "workflow is empty"
        );
        assert!(
            lint_workflow("- step\n", "test.yaml")[0]
                .message
                .contains("mapping node is expected")
        );
    }

    #[test]
    fn extra_documents_and_merges_are_explicitly_unsupported() {
        assert_eq!(
            lint_workflow("name: first\n---\nname: second\n", "test.yaml")[0].kind,
            "prototype-unsupported"
        );
        assert!(
            lint_workflow(
                "env: &values {FOO: bar}\njobs: {test: {env: {<<: *values}}}\n",
                "test.yaml"
            )
            .iter()
            .any(|error| error.kind == "prototype-unsupported")
        );
    }

    #[test]
    fn nested_and_expanding_alias_inputs_stop_at_explicit_limits() {
        let nested = format!(
            "name: {}0{}",
            "[".repeat(MAX_DEPTH + 1),
            "]".repeat(MAX_DEPTH + 1)
        );
        assert_eq!(
            lint_workflow(&nested, "test.yaml")[0].kind,
            "prototype-limit"
        );
        let mut expanding = String::from("a0: &a0 [value, value]\n");
        for i in 1..20 {
            expanding.push_str(&format!("a{i}: &a{i} [*a{}, *a{}]\n", i - 1, i - 1));
        }
        assert!(
            lint_workflow(&expanding, "test.yaml")
                .iter()
                .any(|error| error.kind == "prototype-limit")
        );
    }
}
