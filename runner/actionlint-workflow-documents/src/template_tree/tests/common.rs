use crate::template_tree::KeyComparison;
use crate::template_tree::TemplateDocument;
use crate::template_tree::TemplateExpression;
use crate::template_tree::TemplateNode;
use crate::template_tree::TemplateScalar;
use crate::template_tree::read_template_tree;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_yaml_syntax::ParseLimits;
use actionlint_yaml_syntax::YamlDocument;
use actionlint_yaml_syntax::YamlStream;
use actionlint_yaml_syntax::parse_yaml_with_limits;

pub const NESTING_DEPTH_LIMIT: usize = 50;

pub struct Fixture {
    pub source: SourceText,
    pub stream: YamlStream,
}

impl Fixture {
    pub fn new(text: &str) -> Self {
        Self::with_limits(text, ParseLimits::default())
    }

    pub fn with_limits(text: &str, limits: ParseLimits) -> Self {
        let source = SourceText::new(SourceId::new(7), "workflow.yml", text).unwrap();
        let stream = parse_yaml_with_limits(&source, limits);
        Self { source, stream }
    }

    pub fn document(&self) -> &YamlDocument {
        &self.stream.documents[0]
    }

    pub fn tree(&self) -> TemplateDocument<'_> {
        read_template_tree(self.document(), NESTING_DEPTH_LIMIT)
    }

    pub fn slice(&self, span: Span) -> &str {
        self.source.slice(span).unwrap()
    }
}

pub fn value<'tree, 'yaml>(
    node: &'tree TemplateNode<'yaml>,
    key: &str,
) -> &'tree TemplateNode<'yaml> {
    &node
        .as_mapping()
        .unwrap()
        .first_entry_with_key(key, KeyComparison::Exact)
        .unwrap()
        .value
}

pub fn scalar<'tree, 'yaml>(node: &'tree TemplateNode<'yaml>) -> &'tree TemplateScalar<'yaml> {
    node.as_scalar().unwrap()
}

pub fn only_expression<'tree, 'yaml>(
    node: &'tree TemplateNode<'yaml>,
) -> &'tree TemplateExpression<'yaml> {
    let expressions: Vec<_> = node.expressions().collect();
    similar_asserts::assert_eq!(actual: expressions.len(), expected: 1, "{node:?}");
    expressions[0]
}

pub fn span_of(text: &str, part: &str) -> Span {
    let start = text.find(part).unwrap();
    Span::new(
        actionlint_diagnostics::source_text::ByteOffset::from_usize(start).unwrap(),
        actionlint_diagnostics::source_text::ByteOffset::from_usize(start + part.len()).unwrap(),
    )
    .unwrap()
}

pub fn source_of_expression_part<'fixture>(
    fixture: &'fixture Fixture,
    expression: &TemplateExpression<'_>,
    part: &str,
) -> &'fixture str {
    let span = expression
        .source_span_of(span_of(expression.inner_text, part))
        .unwrap();
    fixture.slice(span)
}
