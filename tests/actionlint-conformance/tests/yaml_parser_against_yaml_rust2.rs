use indoc::indoc;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::fs;
use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::path::Path;
use std::path::PathBuf;

use actionlint_conformance::upstream_checkouts;
use actionlint_diagnostics::source_text::ColumnUnit;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_yaml_syntax::GithubYamlVerdict;
use actionlint_yaml_syntax::Node;
use actionlint_yaml_syntax::NodeKind;
use actionlint_yaml_syntax::ScalarNode;
use actionlint_yaml_syntax::ScalarSourceSegmentOrigin;
use actionlint_yaml_syntax::YamlDocument;
use actionlint_yaml_syntax::YamlSyntaxProblem;
use actionlint_yaml_syntax::parse_yaml;
use yaml_rust2::parser::Event;
use yaml_rust2::parser::EventReceiver;
use yaml_rust2::parser::Parser;

const MAXIMUM_DISPLAYED_CHARACTERS: usize = 120;

/// Probe files on which GitHub and yaml-rust2 disagree. The parser follows GitHub, and the
/// pipeline probe tests hold GitHub's verdict on each file.
///
/// A byte order mark at the start of a stream is not content, and yaml-rust2 reads it into the
/// first key. YAML allows `+` in an anchor or alias name, and yaml-rust2 accepts it. YamlDotNet
/// 5.3.0 reads a name from ASCII letters, digits, `-` and `_`.
///
/// - YAML: [YAML 1.2.2, section 5.2][byte-order-mark]
/// - YamlDotNet: [`Scanner.cs`, lines 1158 to 1173][anchor-name]
///
/// GitHub rejects a workflow file with the anchor `&shared.env` or `&shared+env` at load.
///
/// YAML allows `#` in a verbatim tag, and yaml-rust2 accepts `!<tag:a#b>`. YamlDotNet 5.3.0 ends a
/// tag URI before `#`, and GitHub rejects the file at load. YAML makes a second `%TAG` directive
/// for one handle an error, and yaml-rust2 accepts it. GitHub rejects the file at load.
///
/// - the tag URI characters: [`Scanner.cs`, line 2141][tag-uri]
/// - the second `%TAG` directive: [YAML 1.2.2, section 6.8.2][tag-directive]
///
/// GitHub reads the first document of a workflow file up to its root node and ignores the rest,
/// and yaml-rust2 rejects content after the root node.
///
/// ```yaml
/// "a" "b"
/// ```
///
/// GitHub read the root scalar `a` and rejected the file for that value.
///
/// [byte-order-mark]: https://yaml.org/spec/1.2.2/#52-character-encodings
/// [anchor-name]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L1158-L1173
/// [tag-uri]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L2141
/// [tag-directive]: https://yaml.org/spec/1.2.2/#682-tag-directives
const DELIBERATE_DIFFERENCES_FROM_YAML_RUST2: [(&str, Category); 21] = [
    (
        "2026-12-08-yaml-service-parser/probe-anchor-name-with-dot.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
    (
        "2026-12-08-yaml-service-parser/probe-colon-at-flow-plain-scalar-start.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
    (
        "2026-12-08-yaml-service-parser/probe-colon-at-flow-plain-scalar-start.yml",
        Category::TreeDiffersFromReference,
    ),
    (
        "2026-12-08-yaml-service-parser/probe-escaped-slash-in-double-quotes.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
    (
        "2026-12-08-yaml-service-parser/probe-escaped-slash-in-double-quotes.yml",
        Category::TreeDiffersFromReference,
    ),
    (
        "2026-12-08-yaml-service-parser/probe-flow-implicit-key-spanning-lines.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
    (
        "2026-12-08-yaml-service-parser/probe-hash-directly-after-flow-sequence.yml",
        Category::NoErrorReportedForFileReferenceRejects,
    ),
    (
        "2026-12-08-yaml-service-parser/probe-leading-document-end-marker.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
    (
        "2026-12-08-yaml-service-parser/probe-question-mark-in-flow-plain-scalar.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
    (
        "2026-12-08-yaml-service-parser/probe-question-mark-in-flow-plain-scalar.yml",
        Category::TreeDiffersFromReference,
    ),
    (
        "2026-12-08-yaml-service-parser/probe-tab-after-sequence-dash.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
    (
        "2026-12-08-yaml-service-parser/probe-tab-before-comment-line.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
    (
        "2026-12-08-yaml-service-parser/probe-unknown-directive.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
    (
        "2026-12-08-yaml-service-parser/probe-value-indicator-without-key.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
    (
        "2026-12-08-yaml-service-parser/probe-yaml-version-1-2-directive.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
    (
        "2026-12-09-yaml-anchor-plus-and-byte-order-mark/probe-anchor-name-with-plus.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
    (
        "2026-12-09-yaml-anchor-plus-and-byte-order-mark/probe-byte-order-mark-before-the-first-key.yml",
        Category::TreeDiffersFromReference,
    ),
    (
        "2026-12-10-yaml-root-scalar-documents/probe-content-after-document-root-in-first-document.yml",
        Category::NoErrorReportedForFileReferenceRejects,
    ),
    (
        "2026-12-10-yaml-scanner-and-tag-errors-in-workflows/probe-unterminated-verbatim-tag.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
    (
        "2026-12-10-yaml-structure-errors-in-workflows/probe-content-after-document-root.yml",
        Category::NoErrorReportedForFileReferenceRejects,
    ),
    (
        "2026-12-10-yaml-structure-errors-in-workflows/probe-duplicate-tag-directive.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
];
const SKIPPED_DIRECTORY_NAMES: [&str; 5] = [".git", ".worktrees", "node_modules", "target", "dist"];

#[derive(Debug, Clone, PartialEq, Eq)]
enum NeutralNode {
    Scalar(String),
    Sequence(Vec<NeutralNode>),
    Mapping(Vec<(NeutralNode, NeutralNode)>),
    Alias(String),
    Omitted,
}

fn alias_label(definition_rank: Option<usize>) -> String {
    match definition_rank {
        Some(rank) => format!("anchor definition #{rank}"),
        None => "unresolved anchor".to_owned(),
    }
}

enum ReferenceFrame {
    Sequence(Vec<NeutralNode>),
    Mapping(Vec<NeutralNode>),
}

#[derive(Default)]
struct ReferenceTreeBuilder {
    documents: Vec<NeutralNode>,
    frames: Vec<ReferenceFrame>,
    anchor_ranks: HashMap<usize, usize>,
    root: Option<NeutralNode>,
}

impl ReferenceTreeBuilder {
    fn register_anchor(&mut self, anchor_identifier: usize) {
        if anchor_identifier != 0 {
            let next_rank = self.anchor_ranks.len();
            self.anchor_ranks
                .entry(anchor_identifier)
                .or_insert(next_rank);
        }
    }

    fn complete(&mut self, node: NeutralNode) {
        match self.frames.last_mut() {
            Some(ReferenceFrame::Sequence(items) | ReferenceFrame::Mapping(items)) => {
                items.push(node);
            }
            None => self.root = Some(node),
        }
    }
}

impl EventReceiver for ReferenceTreeBuilder {
    fn on_event(&mut self, event: Event) {
        match event {
            Event::Nothing | Event::StreamStart | Event::StreamEnd => {}
            Event::DocumentStart => {
                self.frames.clear();
                self.anchor_ranks.clear();
                self.root = None;
            }
            Event::DocumentEnd => {
                if let Some(root) = self.root.take() {
                    self.documents.push(root);
                }
            }
            Event::Alias(anchor_identifier) => {
                let rank = self.anchor_ranks.get(&anchor_identifier).copied();
                self.complete(NeutralNode::Alias(alias_label(rank)));
            }
            Event::Scalar(value, _, anchor_identifier, _) => {
                self.register_anchor(anchor_identifier);
                self.complete(NeutralNode::Scalar(value));
            }
            Event::SequenceStart(anchor_identifier, _) => {
                self.register_anchor(anchor_identifier);
                self.frames.push(ReferenceFrame::Sequence(Vec::new()));
            }
            Event::MappingStart(anchor_identifier, _) => {
                self.register_anchor(anchor_identifier);
                self.frames.push(ReferenceFrame::Mapping(Vec::new()));
            }
            Event::SequenceEnd => {
                if let Some(ReferenceFrame::Sequence(items)) = self.frames.pop() {
                    self.complete(NeutralNode::Sequence(items));
                }
            }
            Event::MappingEnd => {
                if let Some(ReferenceFrame::Mapping(flat_items)) = self.frames.pop() {
                    let mut entries = Vec::with_capacity(flat_items.len() / 2);
                    let mut items = flat_items.into_iter();
                    while let (Some(key), Some(value)) = (items.next(), items.next()) {
                        entries.push((key, value));
                    }
                    self.complete(NeutralNode::Mapping(entries));
                }
            }
        }
    }
}

enum ReferenceOutcome {
    Accepted(Vec<NeutralNode>),
    Rejected(String),
    Panicked,
}

fn parse_with_reference(text: &str) -> ReferenceOutcome {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let mut builder = ReferenceTreeBuilder::default();
        let mut parser = Parser::new_from_str(text);
        parser
            .load(&mut builder, true)
            .map(|()| builder.documents)
            .map_err(|error| error.to_string())
    }));
    match result {
        Ok(Ok(documents)) => ReferenceOutcome::Accepted(documents),
        Ok(Err(message)) => ReferenceOutcome::Rejected(message),
        Err(_) => ReferenceOutcome::Panicked,
    }
}

fn neutral_from_node(document: &YamlDocument, node: &Node) -> NeutralNode {
    match &node.kind {
        NodeKind::Scalar(scalar) => NeutralNode::Scalar(scalar.value.clone()),
        NodeKind::Sequence(sequence) => NeutralNode::Sequence(
            sequence
                .items
                .iter()
                .map(|item| neutral_from_node(document, item))
                .collect(),
        ),
        NodeKind::Mapping(mapping) => NeutralNode::Mapping(
            mapping
                .entries
                .iter()
                .map(|entry| {
                    (
                        neutral_from_node(document, &entry.key),
                        neutral_from_node(document, &entry.value),
                    )
                })
                .collect(),
        ),
        NodeKind::Alias(alias) => {
            let rank = document.alias_target(alias).and_then(|target| {
                document
                    .anchor_definitions
                    .iter()
                    .position(|candidate| candidate == target)
            });
            NeutralNode::Alias(alias_label(rank))
        }
        NodeKind::Omitted(_) => NeutralNode::Omitted,
    }
}

fn truncate_for_display(text: &str) -> String {
    let mut characters = text.chars();
    let mut shortened: String = characters
        .by_ref()
        .take(MAXIMUM_DISPLAYED_CHARACTERS)
        .collect();
    if characters.next().is_some() {
        shortened.push_str("...");
    }
    shortened
}

fn describe(node: &NeutralNode) -> String {
    let description = match node {
        NeutralNode::Scalar(value) => format!("scalar {value:?}"),
        NeutralNode::Sequence(items) => format!("sequence of {} items", items.len()),
        NeutralNode::Mapping(entries) => format!("mapping of {} entries", entries.len()),
        NeutralNode::Alias(label) => format!("alias to {label}"),
        NeutralNode::Omitted => "omitted node".to_owned(),
    };
    truncate_for_display(&description)
}

struct Difference {
    path: String,
    ours: String,
    reference: String,
}

fn first_difference(path: &str, ours: &NeutralNode, reference: &NeutralNode) -> Option<Difference> {
    match (ours, reference) {
        (NeutralNode::Scalar(ours_value), NeutralNode::Scalar(reference_value))
            if ours_value == reference_value =>
        {
            None
        }
        (NeutralNode::Alias(ours_label), NeutralNode::Alias(reference_label))
            if ours_label == reference_label =>
        {
            None
        }
        (NeutralNode::Omitted, NeutralNode::Omitted) => None,
        (NeutralNode::Sequence(ours_items), NeutralNode::Sequence(reference_items)) => {
            for (index, (ours_item, reference_item)) in
                ours_items.iter().zip(reference_items).enumerate()
            {
                let item_path = format!("{path}[{index}]");
                if let Some(difference) = first_difference(&item_path, ours_item, reference_item) {
                    return Some(difference);
                }
            }
            (ours_items.len() != reference_items.len()).then(|| Difference {
                path: format!("{path} (item count)"),
                ours: format!("{} items", ours_items.len()),
                reference: format!("{} items", reference_items.len()),
            })
        }
        (NeutralNode::Mapping(ours_entries), NeutralNode::Mapping(reference_entries)) => {
            for (index, ((ours_key, ours_value), (reference_key, reference_value))) in
                ours_entries.iter().zip(reference_entries).enumerate()
            {
                let key_path = format!("{path}[entry {index} key]");
                if let Some(difference) = first_difference(&key_path, ours_key, reference_key) {
                    return Some(difference);
                }
                let value_path = match ours_key {
                    NeutralNode::Scalar(key) => {
                        format!("{path}.{}", truncate_for_display(key))
                    }
                    NeutralNode::Sequence(_)
                    | NeutralNode::Mapping(_)
                    | NeutralNode::Alias(_)
                    | NeutralNode::Omitted => format!("{path}[entry {index} value]"),
                };
                if let Some(difference) = first_difference(&value_path, ours_value, reference_value)
                {
                    return Some(difference);
                }
            }
            (ours_entries.len() != reference_entries.len()).then(|| Difference {
                path: format!("{path} (entry count)"),
                ours: format!("{} entries", ours_entries.len()),
                reference: format!("{} entries", reference_entries.len()),
            })
        }
        _ => Some(Difference {
            path: path.to_owned(),
            ours: describe(ours),
            reference: describe(reference),
        }),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Category {
    TreeDiffersFromReference,
    DocumentCountDiffers,
    ErrorReportedForFileReferenceAccepts,
    NoErrorReportedForFileReferenceRejects,
    ParserPanicked,
    ReferencePanicked,
    SourceMapDoesNotCoverDecodedValue,
    SourceMapCopiedTextDiffersFromSource,
    SpanOutsideSourceText,
    AliasNameDiffersFromAnchorName,
}

impl Category {
    fn label(self) -> &'static str {
        match self {
            Self::TreeDiffersFromReference => "tree differs from reference",
            Self::DocumentCountDiffers => "document count differs",
            Self::ErrorReportedForFileReferenceAccepts => {
                "rejecting syntax problem where reference accepts"
            }
            Self::NoErrorReportedForFileReferenceRejects => {
                "no rejecting syntax problem where reference rejects"
            }
            Self::ParserPanicked => "our parser panicked",
            Self::ReferencePanicked => "reference parser panicked",
            Self::SourceMapDoesNotCoverDecodedValue => "source map does not cover decoded value",
            Self::SourceMapCopiedTextDiffersFromSource => {
                "source map copied segment differs from source text"
            }
            Self::SpanOutsideSourceText => "span does not slice the source text",
            Self::AliasNameDiffersFromAnchorName => "alias name differs from target anchor name",
        }
    }
}

type Problem = (Category, String);

fn check_span(source: &SourceText, span: Span, what: &str, problems: &mut Vec<Problem>) {
    if source.slice(span).is_none() {
        problems.push((
            Category::SpanOutsideSourceText,
            format!(
                "{what} {}..{} in a source of {} bytes",
                span.start().to_usize(),
                span.end().to_usize(),
                source.text().len()
            ),
        ));
    }
}

fn check_scalar_source_map(source: &SourceText, scalar: &ScalarNode, problems: &mut Vec<Problem>) {
    check_span(source, scalar.content_span, "scalar content span", problems);
    let mut covered_until = 0;
    for segment in scalar.source_map.segments() {
        let decoded_range = segment.decoded_range();
        if decoded_range.start != covered_until {
            problems.push((
                Category::SourceMapDoesNotCoverDecodedValue,
                format!(
                    "value {:?}: segment starts at decoded offset {} where {} was expected",
                    truncate_for_display(&scalar.value),
                    decoded_range.start,
                    covered_until
                ),
            ));
        }
        covered_until = decoded_range.end;
        let decoded_text = scalar.value.get(decoded_range.clone());
        if decoded_text.is_none() {
            problems.push((
                Category::SourceMapDoesNotCoverDecodedValue,
                format!(
                    "value {:?}: segment {}..{} is not a slice of the value",
                    truncate_for_display(&scalar.value),
                    decoded_range.start,
                    decoded_range.end
                ),
            ));
        }
        check_span(source, segment.source(), "source map segment", problems);
        if segment.origin() == ScalarSourceSegmentOrigin::CopiedFromSource
            && let (Some(decoded_text), Some(source_text)) =
                (decoded_text, source.slice(segment.source()))
            && decoded_text != source_text
        {
            problems.push((
                Category::SourceMapCopiedTextDiffersFromSource,
                format!(
                    "decoded {:?} versus source {:?}",
                    truncate_for_display(decoded_text),
                    truncate_for_display(source_text)
                ),
            ));
        }
    }
    if covered_until != scalar.value.len() {
        problems.push((
            Category::SourceMapDoesNotCoverDecodedValue,
            format!(
                "value {:?}: segments cover {} of {} bytes",
                truncate_for_display(&scalar.value),
                covered_until,
                scalar.value.len()
            ),
        ));
    }
    if !scalar.value.is_empty()
        && scalar
            .source_map
            .source_span_of_decoded_range(0..scalar.value.len())
            .is_none()
    {
        problems.push((
            Category::SourceMapDoesNotCoverDecodedValue,
            format!(
                "value {:?}: no source span for the whole decoded range",
                truncate_for_display(&scalar.value)
            ),
        ));
    }
}

fn check_node(
    source: &SourceText,
    document: &YamlDocument,
    node: &Node,
    problems: &mut Vec<Problem>,
) {
    check_span(source, node.span, "node span", problems);
    if let Some(anchor) = &node.properties.anchor {
        check_span(source, anchor.span, "anchor span", problems);
    }
    if let Some(tag) = &node.properties.tag {
        check_span(source, tag.span, "tag span", problems);
    }
    match &node.kind {
        NodeKind::Scalar(scalar) => check_scalar_source_map(source, scalar, problems),
        NodeKind::Sequence(sequence) => {
            for item in &sequence.items {
                check_node(source, document, item, problems);
            }
        }
        NodeKind::Mapping(mapping) => {
            for entry in &mapping.entries {
                if let Some(span) = entry.explicit_key_indicator {
                    check_span(source, span, "explicit key indicator span", problems);
                }
                if let Some(span) = entry.value_indicator {
                    check_span(source, span, "value indicator span", problems);
                }
                check_node(source, document, &entry.key, problems);
                check_node(source, document, &entry.value, problems);
            }
        }
        NodeKind::Alias(alias) => {
            if let Some(target) = document.alias_target(alias)
                && target.name != alias.name
            {
                problems.push((
                    Category::AliasNameDiffersFromAnchorName,
                    format!("alias *{} resolves to anchor &{}", alias.name, target.name),
                ));
            }
        }
        NodeKind::Omitted(_) => {}
    }
}

fn check_document(source: &SourceText, document: &YamlDocument, problems: &mut Vec<Problem>) {
    check_span(source, document.span, "document span", problems);
    for directive in &document.directives {
        check_span(source, directive.span, "directive span", problems);
    }
    for marker in [document.start_marker, document.end_marker]
        .into_iter()
        .flatten()
    {
        check_span(source, marker, "document marker span", problems);
    }
    for definition in &document.anchor_definitions {
        check_span(
            source,
            definition.anchor_span,
            "anchor definition span",
            problems,
        );
        check_span(source, definition.node_span, "anchored node span", problems);
    }
    check_node(source, document, &document.root, problems);
}

#[derive(Default)]
struct FileOutcome {
    problems: Vec<Problem>,
    reference_accepted: bool,
}

fn first_error_description(source: &SourceText, problems: &[YamlSyntaxProblem]) -> Option<String> {
    let rejecting_problems: Vec<_> = problems
        .iter()
        .filter(|problem| problem.github_verdict() == GithubYamlVerdict::RejectsTheFile)
        .collect();
    let error_count = rejecting_problems.len();
    let first = rejecting_problems.first()?;
    let position = source
        .line_column(first.span.start(), ColumnUnit::UnicodeScalarValues)
        .map_or_else(
            || "unknown position".to_owned(),
            |position| format!("{}:{}", position.one_based_line, position.one_based_column),
        );
    Some(truncate_for_display(&format!(
        "{error_count} error(s), first at {position}: {:?}",
        first.kind
    )))
}

fn examine_file(source: &SourceText) -> FileOutcome {
    let mut outcome = FileOutcome::default();
    let reference = parse_with_reference(source.text());
    let stream = match catch_unwind(AssertUnwindSafe(|| parse_yaml(source))) {
        Ok(stream) => stream,
        Err(_) => {
            outcome.reference_accepted = matches!(reference, ReferenceOutcome::Accepted(_));
            outcome
                .problems
                .push((Category::ParserPanicked, "parse_yaml panicked".to_owned()));
            return outcome;
        }
    };
    for problem in &stream.syntax_problems {
        check_span(
            source,
            problem.span,
            "syntax problem span",
            &mut outcome.problems,
        );
    }
    let error_description = first_error_description(source, &stream.syntax_problems);
    for comment in &stream.comments {
        check_span(source, comment.span, "comment span", &mut outcome.problems);
    }
    for document in &stream.documents {
        check_document(source, document, &mut outcome.problems);
    }
    match reference {
        ReferenceOutcome::Panicked => outcome.problems.push((
            Category::ReferencePanicked,
            "yaml-rust2 panicked".to_owned(),
        )),
        ReferenceOutcome::Rejected(message) => {
            if error_description.is_none() {
                outcome.problems.push((
                    Category::NoErrorReportedForFileReferenceRejects,
                    format!("reference error: {}", truncate_for_display(&message)),
                ));
            }
        }
        ReferenceOutcome::Accepted(reference_documents) => {
            outcome.reference_accepted = true;
            if let Some(description) = error_description {
                outcome
                    .problems
                    .push((Category::ErrorReportedForFileReferenceAccepts, description));
            }
            compare_documents(
                stream.documents.as_slice(),
                &reference_documents,
                &mut outcome.problems,
            );
        }
    }
    outcome
}

fn compare_documents(
    ours: &[YamlDocument],
    reference: &[NeutralNode],
    problems: &mut Vec<Problem>,
) {
    for (index, (our_document, reference_root)) in ours.iter().zip(reference).enumerate() {
        let our_root = neutral_from_node(our_document, &our_document.root);
        let path = format!("document {index}");
        if let Some(difference) = first_difference(&path, &our_root, reference_root) {
            problems.push((
                Category::TreeDiffersFromReference,
                format!(
                    "at {}: ours = {}; reference = {}",
                    truncate_for_display(&difference.path),
                    difference.ours,
                    difference.reference
                ),
            ));
            return;
        }
    }
    if ours.len() != reference.len() {
        problems.push((
            Category::DocumentCountDiffers,
            format!(
                "ours = {} documents; reference = {} documents",
                ours.len(),
                reference.len()
            ),
        ));
    }
}

fn is_yaml_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension == "yml" || extension == "yaml")
}

fn collect_yaml_files(directory: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut paths: Vec<(PathBuf, bool)> = entries
        .filter_map(Result::ok)
        .filter(|entry| {
            !SKIPPED_DIRECTORY_NAMES.contains(&entry.file_name().to_string_lossy().as_ref())
        })
        .filter_map(|entry| {
            let file_type = entry.file_type().ok()?;
            Some((entry.path(), file_type.is_dir()))
        })
        .collect();
    paths.sort();
    for (path, is_directory) in paths {
        if is_directory {
            collect_yaml_files(&path, files);
        } else if is_yaml_file(&path) && path.is_file() {
            files.push(path);
        }
    }
}

fn collect_testdata_directories(directory: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut subdirectories: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|file_type| file_type.is_dir()))
        .filter(|entry| {
            !SKIPPED_DIRECTORY_NAMES.contains(&entry.file_name().to_string_lossy().as_ref())
        })
        .map(|entry| entry.path())
        .collect();
    subdirectories.sort();
    for subdirectory in subdirectories {
        if subdirectory
            .file_name()
            .is_some_and(|name| name == "testdata")
        {
            found.push(subdirectory);
        } else {
            collect_testdata_directories(&subdirectory, found);
        }
    }
}

fn read_source(path: &Path) -> Result<SourceText, String> {
    let bytes = fs::read(path).map_err(|error| error.to_string())?;
    let text = String::from_utf8(bytes).map_err(|error| error.to_string())?;
    SourceText::new(SourceId::new(0), path.display().to_string(), text)
        .map_err(|error| error.to_string())
}

fn disagreements_with_yaml_rust2(
    files: &[PathBuf],
    deliberate_differences: &[(&'static str, Category)],
) -> Vec<String> {
    let mut disagreements: Vec<String> = Vec::new();
    let mut observed_deliberate_differences: BTreeSet<&str> = BTreeSet::new();
    for path in files {
        let source = match read_source(path) {
            Ok(source) => source,
            Err(reason) => {
                disagreements.push(format!("{}: not examined: {reason}", path.display()));
                continue;
            }
        };
        let mut seen_categories: BTreeSet<Category> = BTreeSet::new();
        for (category, detail) in examine_file(&source).problems {
            if let Some((file, _)) = deliberate_differences
                .iter()
                .find(|(file, deliberate)| *deliberate == category && path.ends_with(file))
            {
                observed_deliberate_differences.insert(file);
                continue;
            }
            if seen_categories.insert(category) {
                disagreements.push(format!(
                    "{} [{}] {detail}",
                    path.display(),
                    category.label()
                ));
            }
        }
    }
    disagreements.extend(
        deliberate_differences
            .iter()
            .map(|(file, _)| *file)
            .filter(|file| !observed_deliberate_differences.contains(file))
            .map(|file| format!("{file}: the deliberate difference no longer occurs")),
    );
    disagreements
}

#[test]
fn yaml_parser_agrees_with_yaml_rust2_on_the_github_probe_files() {
    let mut files = Vec::new();
    collect_yaml_files(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("probes/github"),
        &mut files,
    );
    similar_asserts::assert_eq!(
        actual: disagreements_with_yaml_rust2(&files, &DELIBERATE_DIFFERENCES_FROM_YAML_RUST2),
        expected: Vec::<String>::new(),
    );
}

#[test]
fn yaml_parser_agrees_with_yaml_rust2_on_the_workflows_and_testdata_of_the_go_implementation() {
    let go_checkout = upstream_checkouts::actionlint();
    upstream_checkouts::read_pinned_upstream_directory(&go_checkout)
        .unwrap_or_else(|error| panic!("{error}"));
    let mut roots = vec![go_checkout.join(".github")];
    collect_testdata_directories(&go_checkout, &mut roots);
    let mut files = Vec::new();
    for root in &roots {
        collect_yaml_files(root, &mut files);
    }
    assert_ne!(
        files.len(),
        0,
        "{} holds no YAML files",
        go_checkout.display()
    );
    similar_asserts::assert_eq!(
        actual: disagreements_with_yaml_rust2(&files, &[]),
        expected: Vec::<String>::new(),
    );
}

#[test]
fn inline_documents_with_duplicates_aliases_and_block_scalars_agree() {
    let documents = [
        indoc! {r#"
            a: 1
            a: 2
        "#},
        indoc! {r#"
            base: &b {x: 1}
            use: *b
            list: [*b, *b]
        "#},
        indoc! {r#"
            &a x: &b y
            z: *a
            *b : w
        "#},
        indoc! {r#"
            ---
            a: 1
            ...
            ---
            b: 2
        "#},
        indoc! {r#"
            run: |
              echo 1

              echo 2

            next: >-
              folded
              text

              para
        "#},
        indoc! {r#"
            keep: |+
              text

            strip: |-
              text
        "#},
        indoc! {r#"
            q: "a\tb\u00e9\x41\
              c"
            s: 'it''s'
        "#},
        indoc! {r#"
            ? [a, b]
            : c
            ? |
              block key
            : d
        "#},
        indoc! {r#"
            empty:
            null: ~
            - x
        "#},
        indoc! {r#"
            - - a
              - b
            - c: d
              e: f
        "#},
        "{a: 1, b: [1, 2], ? c, d: }\n",
        indoc! {r#"
            plain: multi
              line
              scalar
        "#},
        indoc! {r#"
            a: 'multi

              line'
        "#},
        "!!str 123: !custom value\n",
        indoc! {r#"
            %YAML 1.1
            ---
            a: b
        "#},
        concat!("a: b\r\n", "c: d\r\n",),
        indoc! {r#"
            a: b # comment
            # only
            c: d
        "#},
        indoc! {r#"
            a:
            - 1
            - 2
        "#},
        "a: [1, 2\n",
        "a: *missing\n",
        "a: \"unterminated\n",
        indoc! {r#"
            a: b
             c: d
        "#},
        indoc! {r#"
            key: value
              bad: indent
        "#},
        "",
        "# only a comment\n",
        indoc! {r#"
            ---
            ---
        "#},
        indoc! {r#"
            - !!seq [a]
            - !!map {b: c}
        "#},
        indoc! {r#"
            a: &anchor
              b: c
            d:
              <<: *anchor
        "#},
    ];
    let mut failures = Vec::new();
    for (index, text) in documents.iter().enumerate() {
        let source = SourceText::new(SourceId::new(0), format!("inline-{index}"), *text)
            .expect("small source");
        for (category, detail) in examine_file(&source).problems {
            failures.push(format!("{text:?} [{}] {detail}", category.label()));
        }
    }
    similar_asserts::assert_eq!(actual: failures, expected: Vec::<String>::new());
}
