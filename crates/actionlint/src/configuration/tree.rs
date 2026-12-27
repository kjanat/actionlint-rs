use actionlint_diagnostics::source_text::ByteOffset;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;
use actionlint_yaml_syntax::CoreSchemaScalarKind;
use actionlint_yaml_syntax::GithubYamlVerdict;
use actionlint_yaml_syntax::Node;
use actionlint_yaml_syntax::NodeKind;
use actionlint_yaml_syntax::ScalarStyle;
use actionlint_yaml_syntax::YamlDocument;
use actionlint_yaml_syntax::classify_plain_scalar;
use actionlint_yaml_syntax::measure_alias_expansion;
use actionlint_yaml_syntax::parse_yaml;
use jsonc_parser::CollectOptions;
use jsonc_parser::ParseOptions;
use jsonc_parser::ast::ObjectPropName;
use jsonc_parser::ast::Value as JsonValue;
use jsonc_parser::parse_to_ast;
use toml_edit::Document as TomlDocument;
use toml_edit::Item as TomlItem;
use toml_edit::Value as TomlValue;

use crate::configuration::file_location::ConfigurationFormat;
use crate::configuration::problems::ConfigurationProblem;
use crate::configuration::problems::ConfigurationProblemKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigurationNode {
    pub span: Span,
    pub value: ConfigurationNodeValue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigurationNodeValue {
    Null,
    Boolean(bool),
    Number(String),
    Text(String),
    Sequence(Vec<ConfigurationNode>),
    Mapping(Vec<ConfigurationMappingEntry>),
    DateTime(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigurationMappingEntry {
    pub key: String,
    pub key_span: Span,
    pub value: ConfigurationNode,
}

impl ConfigurationNodeValue {
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Boolean(_) => "a boolean",
            Self::Number(_) => "a number",
            Self::Text(_) => "a string",
            Self::Sequence(_) => "a list",
            Self::Mapping(_) => "a mapping",
            Self::DateTime(_) => "a date-time",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedConfigurationTree {
    pub root: Option<ConfigurationNode>,
    pub problems: Vec<ConfigurationProblem>,
}

fn span_of_range(start: usize, end: usize) -> Span {
    ByteOffset::from_usize(start)
        .zip(ByteOffset::from_usize(end))
        .and_then(|(start, end)| Span::new(start, end))
        .unwrap_or(Span::empty_at(ByteOffset::ZERO))
}

pub fn parse_configuration_tree(
    source: &SourceText,
    format: ConfigurationFormat,
) -> ParsedConfigurationTree {
    match format {
        ConfigurationFormat::Yaml => parse_yaml_tree(source),
        ConfigurationFormat::Json | ConfigurationFormat::JsonWithComments => {
            parse_json_tree(source.text())
        }
        ConfigurationFormat::Toml => parse_toml_tree(source.text()),
    }
}

fn parse_yaml_tree(source: &SourceText) -> ParsedConfigurationTree {
    let stream = parse_yaml(source);
    let mut problems: Vec<ConfigurationProblem> = stream
        .syntax_problems
        .iter()
        .filter(|problem| {
            matches!(
                problem.github_verdict(),
                GithubYamlVerdict::RejectsTheFile
                    | GithubYamlVerdict::RunnerRejectsAndWorkflowServiceAccepts
            )
        })
        .map(|problem| ConfigurationProblem {
            span: problem.span,
            kind: ConfigurationProblemKind::InvalidYamlSyntax(problem.kind.clone()),
        })
        .collect();
    if let Some(extra) = stream.documents.get(1) {
        problems.push(ConfigurationProblem {
            span: extra.span,
            kind: ConfigurationProblemKind::MoreThanOneYamlDocument,
        });
    }
    let root = stream.documents.first().and_then(|document| {
        if let Some(alias) = measure_alias_expansion(document).first_alias_past_the_budget {
            problems.push(ConfigurationProblem {
                span: alias,
                kind: ConfigurationProblemKind::YamlAliasExpansionBudgetExceeded,
            });
            return None;
        }
        let mut reader = YamlTreeReader {
            document,
            problems: &mut problems,
        };
        Some(reader.read(&document.root))
    });
    let root = root.filter(|root| root.value != ConfigurationNodeValue::Null);
    ParsedConfigurationTree { root, problems }
}

struct YamlTreeReader<'document, 'problems> {
    document: &'document YamlDocument,
    problems: &'problems mut Vec<ConfigurationProblem>,
}

impl YamlTreeReader<'_, '_> {
    fn read(&mut self, node: &Node) -> ConfigurationNode {
        let value = match &node.kind {
            NodeKind::Scalar(scalar) => match scalar.style {
                ScalarStyle::Plain => match classify_plain_scalar(&scalar.value) {
                    CoreSchemaScalarKind::Null => ConfigurationNodeValue::Null,
                    CoreSchemaScalarKind::Boolean => {
                        ConfigurationNodeValue::Boolean(scalar.value.eq_ignore_ascii_case("true"))
                    }
                    CoreSchemaScalarKind::Integer | CoreSchemaScalarKind::FloatingPoint => {
                        ConfigurationNodeValue::Number(scalar.value.clone())
                    }
                    CoreSchemaScalarKind::String => {
                        ConfigurationNodeValue::Text(scalar.value.clone())
                    }
                },
                ScalarStyle::SingleQuoted
                | ScalarStyle::DoubleQuoted
                | ScalarStyle::Literal(_)
                | ScalarStyle::Folded(_) => ConfigurationNodeValue::Text(scalar.value.clone()),
            },
            NodeKind::Sequence(sequence) => ConfigurationNodeValue::Sequence(
                sequence.items.iter().map(|item| self.read(item)).collect(),
            ),
            NodeKind::Mapping(mapping) => {
                let mut entries = Vec::with_capacity(mapping.entries.len());
                for entry in &mapping.entries {
                    let key = self.read(&entry.key);
                    let key_text = match key.value {
                        ConfigurationNodeValue::Text(text)
                        | ConfigurationNodeValue::Number(text) => text,
                        ConfigurationNodeValue::Boolean(value) => value.to_string(),
                        ConfigurationNodeValue::Null => String::new(),
                        other @ (ConfigurationNodeValue::Sequence(_)
                        | ConfigurationNodeValue::Mapping(_)
                        | ConfigurationNodeValue::DateTime(_)) => {
                            self.problems.push(ConfigurationProblem {
                                span: key.span,
                                kind: ConfigurationProblemKind::KeyIsNotText {
                                    found: other.kind_name(),
                                },
                            });
                            continue;
                        }
                    };
                    if entries
                        .iter()
                        .any(|earlier: &ConfigurationMappingEntry| earlier.key == key_text)
                    {
                        self.problems.push(ConfigurationProblem {
                            span: key.span,
                            kind: ConfigurationProblemKind::DuplicateKey { key: key_text },
                        });
                        continue;
                    }
                    entries.push(ConfigurationMappingEntry {
                        key: key_text,
                        key_span: key.span,
                        value: self.read(&entry.value),
                    });
                }
                ConfigurationNodeValue::Mapping(entries)
            }
            NodeKind::Alias(alias) => {
                let target = self
                    .document
                    .alias_target(alias)
                    .and_then(|definition| find_node(&self.document.root, definition.node_span));
                match target {
                    Some(target) => self.read(target).value,
                    None => {
                        self.problems.push(ConfigurationProblem {
                            span: node.span,
                            kind: ConfigurationProblemKind::UnresolvableYamlAlias {
                                name: alias.name.clone(),
                            },
                        });
                        ConfigurationNodeValue::Null
                    }
                }
            }
            NodeKind::Omitted(_) => {
                self.problems.push(ConfigurationProblem {
                    span: node.span,
                    kind: ConfigurationProblemKind::TruncatedYamlTree,
                });
                ConfigurationNodeValue::Null
            }
        };
        ConfigurationNode {
            span: node.span,
            value,
        }
    }
}

fn find_node(node: &Node, span: Span) -> Option<&Node> {
    if node.span == span && node.properties.anchor.is_some() {
        return Some(node);
    }
    if !node.span.contains_span(span) {
        return None;
    }
    match &node.kind {
        NodeKind::Sequence(sequence) => {
            sequence.items.iter().find_map(|item| find_node(item, span))
        }
        NodeKind::Mapping(mapping) => mapping.entries.iter().find_map(|entry| {
            find_node(&entry.key, span).or_else(|| find_node(&entry.value, span))
        }),
        NodeKind::Scalar(_) | NodeKind::Alias(_) | NodeKind::Omitted(_) => None,
    }
}

fn parse_json_tree(text: &str) -> ParsedConfigurationTree {
    let options = ParseOptions {
        allow_comments: true,
        allow_loose_object_property_names: false,
        allow_trailing_commas: true,
        allow_missing_commas: false,
        allow_single_quoted_strings: false,
        allow_hexadecimal_numbers: false,
        allow_unary_plus_numbers: false,
        allow_bare_decimal_point_numbers: false,
        allow_non_finite_numbers: false,
        allow_extended_string_escapes: false,
    };
    match parse_to_ast(text, &CollectOptions::default(), &options) {
        Ok(result) => {
            let mut problems = Vec::new();
            let root = result
                .value
                .map(|value| read_json(&value, &mut problems))
                .filter(|root| root.value != ConfigurationNodeValue::Null);
            ParsedConfigurationTree { root, problems }
        }
        Err(error) => ParsedConfigurationTree {
            root: None,
            problems: vec![ConfigurationProblem {
                span: span_of_range(error.range().start, error.range().end),
                kind: ConfigurationProblemKind::InvalidJsonSyntax {
                    detail: error.kind().to_string(),
                },
            }],
        },
    }
}

fn read_json(value: &JsonValue<'_>, problems: &mut Vec<ConfigurationProblem>) -> ConfigurationNode {
    match value {
        JsonValue::StringLit(literal) => ConfigurationNode {
            span: span_of_range(literal.range.start, literal.range.end),
            value: ConfigurationNodeValue::Text(literal.value.to_string()),
        },
        JsonValue::NumberLit(literal) => ConfigurationNode {
            span: span_of_range(literal.range.start, literal.range.end),
            value: ConfigurationNodeValue::Number(literal.value.to_owned()),
        },
        JsonValue::BooleanLit(literal) => ConfigurationNode {
            span: span_of_range(literal.range.start, literal.range.end),
            value: ConfigurationNodeValue::Boolean(literal.value),
        },
        JsonValue::NullKeyword(keyword) => ConfigurationNode {
            span: span_of_range(keyword.range.start, keyword.range.end),
            value: ConfigurationNodeValue::Null,
        },
        JsonValue::Array(array) => ConfigurationNode {
            span: span_of_range(array.range.start, array.range.end),
            value: ConfigurationNodeValue::Sequence(
                array
                    .elements
                    .iter()
                    .map(|element| read_json(element, problems))
                    .collect(),
            ),
        },
        JsonValue::Object(object) => {
            let mut entries: Vec<ConfigurationMappingEntry> = Vec::new();
            for property in &object.properties {
                let (key, key_span) = match &property.name {
                    ObjectPropName::String(name) => (
                        name.value.to_string(),
                        span_of_range(name.range.start, name.range.end),
                    ),
                    ObjectPropName::Word(name) => (
                        name.value.to_owned(),
                        span_of_range(name.range.start, name.range.end),
                    ),
                };
                if entries.iter().any(|entry| entry.key == key) {
                    problems.push(ConfigurationProblem {
                        span: key_span,
                        kind: ConfigurationProblemKind::DuplicateKey { key: key.clone() },
                    });
                    continue;
                }
                entries.push(ConfigurationMappingEntry {
                    key,
                    key_span,
                    value: read_json(&property.value, problems),
                });
            }
            ConfigurationNode {
                span: span_of_range(object.range.start, object.range.end),
                value: ConfigurationNodeValue::Mapping(entries),
            }
        }
    }
}

fn parse_toml_tree(text: &str) -> ParsedConfigurationTree {
    match TomlDocument::parse(text) {
        Ok(document) => {
            let root = read_toml_table(document.as_table(), span_of_range(0, text.len()));
            ParsedConfigurationTree {
                root: Some(root),
                problems: Vec::new(),
            }
        }
        Err(error) => {
            let range = error.span().unwrap_or(0..0);
            ParsedConfigurationTree {
                root: None,
                problems: vec![ConfigurationProblem {
                    span: span_of_range(range.start, range.end),
                    kind: ConfigurationProblemKind::InvalidTomlSyntax {
                        detail: error.message().trim().to_owned(),
                    },
                }],
            }
        }
    }
}

fn toml_entry_spans(key: Option<&toml_edit::Key>, fallback: Span) -> Span {
    key.and_then(toml_edit::Key::span)
        .map_or(fallback, |range| span_of_range(range.start, range.end))
}

fn read_toml_table(table: &toml_edit::Table, fallback: Span) -> ConfigurationNode {
    let span = table
        .span()
        .map_or(fallback, |range| span_of_range(range.start, range.end));
    let entries = table
        .iter()
        .filter_map(|(name, _)| {
            let (key, item) = table.get_key_value(name)?;
            let key_span = toml_entry_spans(Some(key), span);
            Some(ConfigurationMappingEntry {
                key: name.to_owned(),
                key_span,
                value: read_toml_item(item, key_span),
            })
        })
        .collect();
    ConfigurationNode {
        span,
        value: ConfigurationNodeValue::Mapping(entries),
    }
}

fn read_toml_item(item: &TomlItem, fallback: Span) -> ConfigurationNode {
    match item {
        TomlItem::None => ConfigurationNode {
            span: fallback,
            value: ConfigurationNodeValue::Null,
        },
        TomlItem::Value(value) => read_toml_value(value, fallback),
        TomlItem::Table(table) => read_toml_table(table, fallback),
        TomlItem::ArrayOfTables(tables) => ConfigurationNode {
            span: tables
                .span()
                .map_or(fallback, |range| span_of_range(range.start, range.end)),
            value: ConfigurationNodeValue::Sequence(
                tables
                    .iter()
                    .map(|table| read_toml_table(table, fallback))
                    .collect(),
            ),
        },
    }
}

fn read_toml_value(value: &TomlValue, fallback: Span) -> ConfigurationNode {
    let span = value
        .span()
        .map_or(fallback, |range| span_of_range(range.start, range.end));
    let value = match value {
        TomlValue::String(text) => ConfigurationNodeValue::Text(text.value().clone()),
        TomlValue::Integer(number) => ConfigurationNodeValue::Number(number.value().to_string()),
        TomlValue::Float(number) => ConfigurationNodeValue::Number(number.value().to_string()),
        TomlValue::Boolean(boolean) => ConfigurationNodeValue::Boolean(*boolean.value()),
        TomlValue::Datetime(date_time) => {
            ConfigurationNodeValue::DateTime(date_time.value().to_string())
        }
        TomlValue::Array(array) => ConfigurationNodeValue::Sequence(
            array
                .iter()
                .map(|element| read_toml_value(element, span))
                .collect(),
        ),
        TomlValue::InlineTable(table) => ConfigurationNodeValue::Mapping(
            table
                .iter()
                .filter_map(|(name, _)| {
                    let (key, item) = table.get_key_value(name)?;
                    let key_span = toml_entry_spans(Some(key), span);
                    Some(ConfigurationMappingEntry {
                        key: name.to_owned(),
                        key_span,
                        value: read_toml_item(item, key_span),
                    })
                })
                .collect(),
        ),
    };
    ConfigurationNode { span, value }
}
