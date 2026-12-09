use indoc::indoc;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use actionlint_conformance_testing::upstream_checkouts;
use actionlint_source_text::{ColumnUnit, SourceId, SourceText, Span};
use actionlint_yaml_syntax::{
    GithubYamlVerdict, Node, NodeKind, ScalarNode, ScalarSourceSegmentOrigin, YamlDocument,
    YamlSyntaxProblem, parse_yaml,
};
use yaml_rust2::parser::{Event, EventReceiver, Parser};

const MAXIMUM_DISPLAYED_CHARACTERS: usize = 120;

/// Corpus files on which this parser and yaml-rust2 differ on purpose.
///
/// A byte order mark at the start of a stream is not content, and yaml-rust2 reads it into the
/// first key. YAML allows `+` in an anchor or alias name, and yaml-rust2 accepts it. YamlDotNet
/// 5.3.0 reads a name from ASCII letters, digits, `-` and `_`.
///
/// - YAML: [YAML 1.2.2, section 5.2][byte-order-mark]
/// - YamlDotNet: [`Scanner.cs`, lines 1158 to 1173][anchor-name]
/// - `&shared.env`: GitHub rejected the workflow file at load
///   ([probe file][anchor-name-with-dot], [run][anchor-name-with-dot-run])
/// - `&shared+env`: GitHub rejected the workflow file at load
///   ([probe file][anchor-name-with-plus], [run][anchor-name-with-plus-run])
///
/// [byte-order-mark]: https://yaml.org/spec/1.2.2/#52-character-encodings
/// [anchor-name]: https://github.com/aaubry/YamlDotNet/blob/2c6d52253cdd8d67256bbac6b26322ffcdeb49f0/YamlDotNet/Core/Scanner.cs#L1158-L1173
/// [anchor-name-with-dot]: https://github.com/kjanat/actionlint-rs/blob/2c1224374f02a962afccc78042d8d9202dcb4f56/.github/workflows/probe-anchor-name-with-dot.yml
/// [anchor-name-with-dot-run]: https://github.com/kjanat/actionlint-rs/actions/runs/48019660485
/// [anchor-name-with-plus]: https://github.com/kjanat/action-ref-lab/blob/8a55014481d9d558cb2a8e447f85598b7ec291eb/.github/workflows/probe-anchor-name-with-plus.yml
/// [anchor-name-with-plus-run]: https://github.com/kjanat/action-ref-lab/actions/runs/48310606447
const DELIBERATE_DIFFERENCES_FROM_YAML_RUST2: [(&str, Category); 4] = [
    (
        "tests/fixtures/go-codes/syntax-check/bom.yml",
        Category::TreeDiffersFromReference,
    ),
    (
        "tests/fixtures/go-codes/syntax-check/alias-alias-name-with-plus.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
    (
        "tests/fixtures/go-codes/syntax-check/alias-anchor-name-with-plus.yml",
        Category::ErrorReportedForFileReferenceAccepts,
    ),
    (
        "tests/fixtures/go-codes/workflow-call/reusable-workflow-with-plus-in-anchor-name/.github/workflows/callee.yml",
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

struct Finding {
    file: PathBuf,
    category: Category,
    detail: String,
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

struct Corpus {
    files: Vec<PathBuf>,
    go_checkout_present: bool,
}

fn collect_corpus() -> Corpus {
    let crate_directory = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = crate_directory.join("../..");
    let go_checkout = upstream_checkouts::actionlint();
    let go_checkout_present = go_checkout.is_dir();
    let mut roots = vec![
        workspace_root.join(".github"),
        workspace_root.join("tests/fixtures"),
    ];
    if go_checkout_present {
        collect_testdata_directories(&go_checkout, &mut roots);
        roots.push(go_checkout.join(".github"));
    }
    let mut files = Vec::new();
    for root in roots {
        collect_yaml_files(&root, &mut files);
    }
    Corpus {
        files,
        go_checkout_present,
    }
}

#[test]
fn yaml_parser_agrees_with_yaml_rust2_on_the_workflow_corpus() {
    let corpus = collect_corpus();
    if !corpus.go_checkout_present {
        println!("Go checkout upstream/actionlint is absent, so the test reads local files only");
    }
    assert!(
        !corpus.files.is_empty(),
        "no YAML files found in the corpus"
    );

    let mut findings: Vec<Finding> = Vec::new();
    let mut files_agreed = 0_usize;
    let mut files_reference_accepted = 0_usize;
    let mut files_reference_rejected = 0_usize;
    let mut files_not_examined: Vec<(PathBuf, String)> = Vec::new();
    let mut observed_deliberate_differences: BTreeSet<&str> = BTreeSet::new();

    for path in &corpus.files {
        let text = match fs::read(path) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => text,
                Err(error) => {
                    files_not_examined.push((path.clone(), error.to_string()));
                    continue;
                }
            },
            Err(error) => {
                files_not_examined.push((path.clone(), error.to_string()));
                continue;
            }
        };
        let source = match SourceText::new(SourceId::new(0), path.display().to_string(), text) {
            Ok(source) => source,
            Err(error) => {
                files_not_examined.push((path.clone(), error.to_string()));
                continue;
            }
        };
        let outcome = examine_file(&source);
        if outcome.reference_accepted {
            files_reference_accepted += 1;
        } else {
            files_reference_rejected += 1;
        }
        if outcome.problems.is_empty() {
            files_agreed += 1;
        }
        let mut seen_categories: BTreeMap<Category, usize> = BTreeMap::new();
        for (category, detail) in outcome.problems {
            if let Some(deliberate) = DELIBERATE_DIFFERENCES_FROM_YAML_RUST2
                .iter()
                .find(|(file, deliberate)| *deliberate == category && path.ends_with(file))
            {
                observed_deliberate_differences.insert(deliberate.0);
                continue;
            }
            let occurrences = seen_categories.entry(category).or_insert(0);
            *occurrences += 1;
            if *occurrences == 1 {
                findings.push(Finding {
                    file: path.clone(),
                    category,
                    detail,
                });
            }
        }
        for (category, occurrences) in seen_categories {
            if occurrences > 1
                && let Some(finding) = findings
                    .iter_mut()
                    .rev()
                    .find(|finding| finding.file == *path && finding.category == category)
            {
                finding
                    .detail
                    .push_str(&format!(" (+{} more in this file)", occurrences - 1));
            }
        }
    }

    for finding in &findings {
        println!(
            concat!("FINDING [{}] {}\n", "    {}",),
            finding.category.label(),
            finding.file.display(),
            finding.detail
        );
    }
    for (path, reason) in &files_not_examined {
        println!("NOT EXAMINED {}: {reason}", path.display());
    }

    let mut findings_by_category: BTreeMap<Category, usize> = BTreeMap::new();
    for finding in &findings {
        *findings_by_category.entry(finding.category).or_insert(0) += 1;
    }
    println!("files in corpus: {}", corpus.files.len());
    println!("files not examined: {}", files_not_examined.len());
    println!("files where yaml-rust2 accepts: {files_reference_accepted}");
    println!("files where yaml-rust2 rejects: {files_reference_rejected}");
    println!("files agreeing without findings: {files_agreed}");
    println!("findings: {}", findings.len());
    for (category, count) in &findings_by_category {
        println!("  {count:>5}  {}", category.label());
    }

    let unobserved_deliberate_differences: Vec<&str> = DELIBERATE_DIFFERENCES_FROM_YAML_RUST2
        .iter()
        .map(|(file, _)| *file)
        .filter(|file| !observed_deliberate_differences.contains(file))
        .collect();
    assert_eq!(
        unobserved_deliberate_differences,
        Vec::<&str>::new(),
        "these deliberate differences no longer occur"
    );
    assert!(
        findings.is_empty() && files_not_examined.is_empty(),
        "{} findings in {} files",
        findings.len(),
        corpus.files.len() - files_agreed
    );
}

#[test]
fn comparison_reports_the_first_differing_path() {
    let scalar = |text: &str| NeutralNode::Scalar(text.to_owned());
    let ours = NeutralNode::Mapping(vec![(
        scalar("jobs"),
        NeutralNode::Sequence(vec![scalar("a"), scalar("b")]),
    )]);
    let reference = NeutralNode::Mapping(vec![(
        scalar("jobs"),
        NeutralNode::Sequence(vec![scalar("a"), scalar("c")]),
    )]);
    let difference = first_difference("document 0", &ours, &reference).expect("trees differ");
    assert_eq!(difference.path, "document 0.jobs[1]");
    assert_eq!(difference.ours, "scalar \"b\"");
    assert_eq!(difference.reference, "scalar \"c\"");
    assert!(first_difference("document 0", &ours, &ours).is_none());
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
    for failure in &failures {
        println!("INLINE FINDING {failure}");
    }
    assert!(failures.is_empty(), "{} inline findings", failures.len());
}

#[test]
fn spec_conformant_behaviour_where_yaml_rust2_deviates() {
    let with_byte_order_mark =
        SourceText::new(SourceId::new(0), "bom", "\u{feff}a: b\n").expect("small source");
    let stream = parse_yaml(&with_byte_order_mark);
    assert!(stream.byte_order_mark.is_some());
    let root = &stream.documents[0].root;
    let mapping = root.as_mapping().expect("mapping");
    let key = mapping.entries[0].key.as_scalar().expect("scalar key");
    assert_eq!(key.value, "a");

    let tab_indented = SourceText::new(SourceId::new(0), "tab", "\t- a\n").expect("small source");
    let stream = parse_yaml(&tab_indented);
    assert!(
        stream
            .syntax_problems
            .iter()
            .any(|problem| problem.github_verdict() == GithubYamlVerdict::RejectsTheFile)
    );
}
