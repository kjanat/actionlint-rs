use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_yaml_syntax::CollectionStyle;
use actionlint_yaml_syntax::GithubYamlVerdict;
use actionlint_yaml_syntax::Node;
use actionlint_yaml_syntax::NodeKind;
use actionlint_yaml_syntax::NodeProperties;
use actionlint_yaml_syntax::ScalarNode;
use actionlint_yaml_syntax::ScalarSourceSegmentOrigin;
use actionlint_yaml_syntax::ScalarStyle;
use actionlint_yaml_syntax::TagNotation;
use actionlint_yaml_syntax::YamlStream;
use actionlint_yaml_syntax::YamlSyntaxProblem;
use actionlint_yaml_syntax::YamlSyntaxProblemKind;
use actionlint_yaml_syntax::parse_yaml;

pub fn source(text: &str) -> SourceText {
    SourceText::new(SourceId::new(3), "test.yml", text).unwrap()
}

pub fn parse(text: &str) -> (SourceText, YamlStream, Vec<YamlSyntaxProblem>) {
    let source = source(text);
    let stream = parse_yaml(&source);
    similar_asserts::assert_eq!(
        actual: stream.reasons_for_incompleteness,
        expected: Vec::new(),
        "{text:?}"
    );
    for node in all_nodes(&stream) {
        if let Some(scalar) = node.as_scalar() {
            assert_source_map_invariants(&source, scalar);
        }
    }
    let problems = reported_problems(&stream);
    (source, stream, problems)
}

pub fn all_nodes(stream: &YamlStream) -> Vec<&Node> {
    let mut pending: Vec<&Node> = stream
        .documents
        .iter()
        .map(|document| &document.root)
        .collect();
    let mut nodes = Vec::new();
    while let Some(node) = pending.pop() {
        nodes.push(node);
        match &node.kind {
            NodeKind::Sequence(sequence) => pending.extend(&sequence.items),
            NodeKind::Mapping(mapping) => {
                for entry in &mapping.entries {
                    pending.push(&entry.key);
                    pending.push(&entry.value);
                }
            }
            NodeKind::Scalar(_) | NodeKind::Alias(_) | NodeKind::Omitted(_) => {}
        }
    }
    nodes
}

pub fn assert_source_map_invariants(source: &SourceText, scalar: &ScalarNode) {
    let segments = scalar.source_map.segments();
    let mut decoded_end = 0;
    let mut source_end = scalar.content_span.start();
    for segment in segments {
        let range = segment.decoded_range();
        similar_asserts::assert_eq!(
            actual: range.start, expected: decoded_end,
            "segments must tile the value: {scalar:?}"
        );
        assert!(
            range.start < range.end,
            "segments are non-empty: {scalar:?}"
        );
        assert!(
            segment.source().start() >= source_end,
            "segments run forward: {scalar:?}"
        );
        let decoded = &scalar.value[range.clone()];
        if segment.origin() == ScalarSourceSegmentOrigin::CopiedFromSource {
            similar_asserts::assert_eq!(
                actual: slice(source, segment.source()),
                expected: decoded,
                "copied text matches: {scalar:?}"
            );
        }
        decoded_end = range.end;
        source_end = segment.source().end();
    }
    similar_asserts::assert_eq!(
        actual: decoded_end,
        expected: scalar.value.len(),
        "segments cover the value: {scalar:?}"
    );
    similar_asserts::assert_eq!(
        actual: scalar
            .source_map
            .source_offset_of_decoded_offset(scalar.value.len() + 1),
        expected: None
    );
}

pub fn reported_problems(stream: &YamlStream) -> Vec<YamlSyntaxProblem> {
    stream
        .syntax_problems
        .iter()
        .filter(|problem| {
            matches!(
                problem.github_verdict(),
                GithubYamlVerdict::RejectsTheFile
                    | GithubYamlVerdict::AcceptsLikeTheYamlSpecification
            )
        })
        .cloned()
        .collect()
}

pub fn kind_name(kind: &YamlSyntaxProblemKind) -> String {
    let debug = format!("{kind:?}");
    let variant = debug
        .split(|character: char| !character.is_alphanumeric())
        .next()
        .unwrap_or_default();
    let mut name = String::new();
    for (index, character) in variant.chars().enumerate() {
        if character.is_uppercase() && index > 0 {
            name.push('-');
        }
        name.extend(character.to_lowercase());
    }
    name
}

pub fn codes(problems: &[YamlSyntaxProblem]) -> Vec<String> {
    problems
        .iter()
        .map(|problem| kind_name(&problem.kind))
        .collect()
}

pub fn error_codes(problems: &[YamlSyntaxProblem]) -> Vec<String> {
    problems
        .iter()
        .filter(|problem| problem.github_verdict() == GithubYamlVerdict::RejectsTheFile)
        .map(|problem| kind_name(&problem.kind))
        .collect()
}

pub fn events_with_diagnostics(text: &str) -> (String, Vec<String>) {
    let (_, stream, diagnostics) = parse(text);
    (render_stream(&stream), codes(&diagnostics))
}

pub fn events(text: &str) -> String {
    let (rendered, diagnostics) = events_with_diagnostics(text);
    let errors: Vec<_> = diagnostics
        .iter()
        .filter(|code| code.as_str() != "unused-anchor" && code.as_str() != "duplicate-anchor")
        .collect();
    similar_asserts::assert_eq!(
        actual: errors,
        expected: Vec::<&String>::new(),
        "{text:?}\n{rendered}"
    );
    rendered
}

pub fn slice(source: &SourceText, span: Span) -> &str {
    source.slice(span).unwrap()
}

pub fn render_stream(stream: &YamlStream) -> String {
    let mut lines = vec!["+STR".to_owned()];
    for document in &stream.documents {
        lines.push(
            if document.start_marker.is_some() {
                "+DOC ---"
            } else {
                "+DOC"
            }
            .to_owned(),
        );
        render_node(&document.root, &mut lines);
        lines.push(
            if document.end_marker.is_some() {
                "-DOC ..."
            } else {
                "-DOC"
            }
            .to_owned(),
        );
    }
    lines.push("-STR".to_owned());
    lines.join("\n")
}

fn render_properties(properties: &NodeProperties) -> String {
    let mut rendered = String::new();
    if let Some(anchor) = &properties.anchor {
        rendered.push_str(&format!(" &{}", anchor.name));
    }
    if let Some(tag) = &properties.tag {
        let text = match (&tag.resolved, &tag.notation) {
            (Some(resolved), _) => resolved.clone(),
            (None, TagNotation::NonSpecific) => "!".to_owned(),
            (None, TagNotation::Shorthand { handle, suffix }) => format!("{handle}{suffix}"),
            (None, TagNotation::Verbatim { uri }) => uri.clone(),
        };
        rendered.push_str(&format!(" <{text}>"));
    }
    rendered
}

pub fn escape(value: &str) -> String {
    let mut escaped = String::new();
    for character in value.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\t' => escaped.push_str("\\t"),
            '\r' => escaped.push_str("\\r"),
            '\u{8}' => escaped.push_str("\\b"),
            '\0' => escaped.push_str("\\0"),
            other => escaped.push(other),
        }
    }
    escaped
}

fn scalar_indicator(scalar: &ScalarNode) -> char {
    match scalar.style {
        ScalarStyle::Plain => ':',
        ScalarStyle::SingleQuoted => '\'',
        ScalarStyle::DoubleQuoted => '"',
        ScalarStyle::Literal(_) => '|',
        ScalarStyle::Folded(_) => '>',
    }
}

fn render_node(node: &Node, lines: &mut Vec<String>) {
    let properties = render_properties(&node.properties);
    match &node.kind {
        NodeKind::Scalar(scalar) => {
            lines.push(format!(
                "=VAL{properties} {}{}",
                scalar_indicator(scalar),
                escape(&scalar.value)
            ));
        }
        NodeKind::Alias(alias) => lines.push(format!("=ALI{properties} *{}", alias.name)),
        NodeKind::Sequence(sequence) => {
            let flow = if sequence.style == CollectionStyle::Flow {
                " []"
            } else {
                ""
            };
            lines.push(format!("+SEQ{flow}{properties}"));
            for item in &sequence.items {
                render_node(item, lines);
            }
            lines.push("-SEQ".to_owned());
        }
        NodeKind::Mapping(mapping) => {
            let flow = if mapping.style == CollectionStyle::Flow {
                " {}"
            } else {
                ""
            };
            lines.push(format!("+MAP{flow}{properties}"));
            for entry in &mapping.entries {
                render_node(&entry.key, lines);
                render_node(&entry.value, lines);
            }
            lines.push("-MAP".to_owned());
        }
        NodeKind::Omitted(reason) => lines.push(format!("=OMITTED {reason:?}")),
    }
}

pub fn first_root(stream: &YamlStream) -> &Node {
    &stream.documents[0].root
}

pub fn mapping_value<'a>(node: &'a Node, key: &str) -> &'a Node {
    node.as_mapping()
        .unwrap()
        .entries
        .iter()
        .find(|entry| {
            entry
                .key
                .as_scalar()
                .is_some_and(|scalar| scalar.value == key)
        })
        .map(|entry| &entry.value)
        .unwrap()
}
