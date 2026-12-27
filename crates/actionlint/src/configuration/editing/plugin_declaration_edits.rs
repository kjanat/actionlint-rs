use indoc::formatdoc;
use std::error::Error;
use std::fmt;

use crate::configuration::ConfigurationFormat;
use crate::configuration::ConfigurationMappingEntry;
use crate::configuration::ConfigurationNode;
use crate::configuration::ConfigurationNodeValue;
use crate::configuration::parse_configuration_tree;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use actionlint_diagnostics::source_text::Span;

use crate::configuration::editing::flow_list_layout::FlowList;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginEntry {
    pub name: String,
    pub component: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigurationEditError {
    UnparsableConfiguration,
    PluginsIsNull,
    RootIsNotAMapping,
    PluginsIsNotAList,
    PluginAlreadyDeclared { name: String },
    NoPluginNamed { name: String },
    UnsupportedLayout { detail: &'static str },
}

impl fmt::Display for ConfigurationEditError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnparsableConfiguration => {
                formatter.write_str("the configuration file has syntax errors")
            }
            Self::PluginsIsNull => {
                formatter.write_str("setting \"plugins\" in the configuration file holds null")
            }
            Self::RootIsNotAMapping => {
                formatter.write_str("the configuration file does not hold a mapping")
            }
            Self::PluginsIsNotAList => {
                formatter.write_str("setting \"plugins\" in the configuration file is not a list")
            }
            Self::PluginAlreadyDeclared { name } => {
                write!(
                    formatter,
                    "the configuration already declares plugin \"{name}\""
                )
            }
            Self::NoPluginNamed { name } => {
                write!(
                    formatter,
                    "the configuration declares no plugin named \"{name}\""
                )
            }
            Self::UnsupportedLayout { detail } => write!(
                formatter,
                "the configuration file lays out \"plugins\" in a way this edit cannot preserve: {detail}"
            ),
        }
    }
}

impl ConfigurationEditError {
    pub fn help(&self) -> Option<&'static str> {
        match self {
            Self::UnparsableConfiguration => Some("fix them before editing it"),
            Self::PluginsIsNull => Some("write an empty list first"),
            Self::RootIsNotAMapping
            | Self::PluginsIsNotAList
            | Self::PluginAlreadyDeclared { .. }
            | Self::NoPluginNamed { .. }
            | Self::UnsupportedLayout { .. } => None,
        }
    }
}

impl Error for ConfigurationEditError {}

pub(crate) fn quoted(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            control if control.is_control() => {
                quoted.push_str(&format!("\\u{:04X}", u32::from(control)));
            }
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

fn inline_entry(format: ConfigurationFormat, entry: &PluginEntry) -> String {
    let (name, component) = (quoted(&entry.name), quoted(&entry.component));
    match format {
        ConfigurationFormat::Toml => format!("{{ name = {name}, component = {component} }}"),
        ConfigurationFormat::Yaml => format!("{{ name: {name}, component: {component} }}"),
        ConfigurationFormat::Json | ConfigurationFormat::JsonWithComments => {
            format!("{{ \"name\": {name}, \"component\": {component} }}")
        }
    }
}

fn toml_table(entry: &PluginEntry) -> String {
    formatdoc!(
        r#"
            [[plugins]]
            name      = {}
            component = {}
        "#,
        quoted(&entry.name),
        quoted(&entry.component)
    )
}

fn yaml_block_item(indentation: &str, entry: &PluginEntry) -> String {
    formatdoc!(
        r#"
            {indentation}- name: {}
            {indentation}  component: {}
        "#,
        quoted(&entry.name),
        quoted(&entry.component)
    )
}

fn plugin_name(node: &ConfigurationNode) -> Option<&str> {
    let ConfigurationNodeValue::Mapping(entries) = &node.value else {
        return None;
    };
    entries
        .iter()
        .find(|entry| entry.key == "name")
        .and_then(|entry| match &entry.value.value {
            ConfigurationNodeValue::Text(name) => Some(name.as_str()),
            ConfigurationNodeValue::Null
            | ConfigurationNodeValue::Boolean(_)
            | ConfigurationNodeValue::Number(_)
            | ConfigurationNodeValue::Sequence(_)
            | ConfigurationNodeValue::Mapping(_)
            | ConfigurationNodeValue::DateTime(_) => None,
        })
}

struct ParsedPlugins {
    root: ConfigurationNode,
}

impl ParsedPlugins {
    fn read(
        text: &str,
        format: ConfigurationFormat,
    ) -> Result<Option<Self>, ConfigurationEditError> {
        let source = SourceText::new(SourceId::new(0), "configuration", text)
            .map_err(|_| ConfigurationEditError::UnparsableConfiguration)?;
        let tree = parse_configuration_tree(&source, format);
        if !tree.problems.is_empty() {
            return Err(ConfigurationEditError::UnparsableConfiguration);
        }
        match tree.root {
            None => Ok(None),
            Some(root) if matches!(root.value, ConfigurationNodeValue::Mapping(_)) => {
                Ok(Some(Self { root }))
            }
            Some(_) => Err(ConfigurationEditError::RootIsNotAMapping),
        }
    }

    fn entries(&self) -> &[ConfigurationMappingEntry] {
        match &self.root.value {
            ConfigurationNodeValue::Mapping(entries) => entries,
            ConfigurationNodeValue::Null
            | ConfigurationNodeValue::Boolean(_)
            | ConfigurationNodeValue::Number(_)
            | ConfigurationNodeValue::Text(_)
            | ConfigurationNodeValue::Sequence(_)
            | ConfigurationNodeValue::DateTime(_) => &[],
        }
    }

    fn plugins(&self) -> Option<&ConfigurationMappingEntry> {
        self.entries().iter().find(|entry| entry.key == "plugins")
    }
}

fn line_start(text: &str, position: usize) -> usize {
    text.get(..position)
        .and_then(|before| before.rfind('\n'))
        .map_or(0, |index| index + 1)
}

fn line_end_with_terminator(text: &str, position: usize) -> usize {
    text.get(position..)
        .and_then(|after| after.find('\n'))
        .map_or(text.len(), |index| position + index + 1)
}

fn with_final_line_break(text: &str) -> String {
    if text.is_empty() || text.ends_with('\n') {
        text.to_owned()
    } else {
        format!("{text}\n")
    }
}

fn is_toml_inline_value(text: &str, plugins: &ConfigurationMappingEntry) -> bool {
    text.get(plugins.key_span.end().to_usize()..)
        .is_some_and(|after| after.trim_start().starts_with('='))
}

fn toml_plugin_table_starts(text: &str) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let header: String = line
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect();
        if header.starts_with("[[plugins]]") {
            starts.push(offset);
        }
        offset += line.len();
    }
    starts
}

fn toml_table_header_name(line: &str) -> Option<String> {
    let header = line.trim_start().strip_prefix('[')?;
    let header = header.strip_prefix('[').unwrap_or(header);
    let name = header.get(..header.find(']')?)?;
    Some(
        name.chars()
            .filter(|character| {
                !character.is_whitespace() && *character != '"' && *character != '\''
            })
            .collect(),
    )
}

/// In TOML, a header such as `[plugins.options]` after `[[plugins]]` opens a table of the last
/// array entry.
fn end_of_toml_plugin_entry(text: &str, start: usize) -> usize {
    let mut offset = start;
    for line in text.get(start..).unwrap_or_default().split_inclusive('\n') {
        let ends_the_entry =
            toml_table_header_name(line).is_some_and(|name| !name.starts_with("plugins."));
        if offset > start && ends_the_entry {
            return offset;
        }
        offset += line.len();
    }
    text.len()
}

fn sequence_items(
    node: &ConfigurationNode,
) -> Result<&[ConfigurationNode], ConfigurationEditError> {
    match &node.value {
        ConfigurationNodeValue::Sequence(items) => Ok(items),
        ConfigurationNodeValue::Null
        | ConfigurationNodeValue::Boolean(_)
        | ConfigurationNodeValue::Number(_)
        | ConfigurationNodeValue::Text(_)
        | ConfigurationNodeValue::Mapping(_)
        | ConfigurationNodeValue::DateTime(_) => Err(ConfigurationEditError::PluginsIsNotAList),
    }
}

fn is_flow_list(text: &str, node: &ConfigurationNode) -> bool {
    text.get(node.span.start().to_usize()..)
        .is_some_and(|value| value.starts_with('['))
}

fn add_to_missing_plugins(
    text: &str,
    format: ConfigurationFormat,
    parsed: Option<&ParsedPlugins>,
    entry: &PluginEntry,
) -> Result<String, ConfigurationEditError> {
    match format {
        ConfigurationFormat::Toml => {
            let body = with_final_line_break(text);
            let separator = if body.is_empty() { "" } else { "\n" };
            Ok(format!("{body}{separator}{}", toml_table(entry)))
        }
        ConfigurationFormat::Yaml => Ok(formatdoc!(
            r#"
                {}plugins:
                {}"#,
            with_final_line_break(text),
            yaml_block_item("  ", entry)
        )),
        ConfigurationFormat::Json | ConfigurationFormat::JsonWithComments => {
            let Some(parsed) = parsed else {
                return Ok(formatdoc!(
                    r#"
                        {{
                          "plugins": [
                            {}
                          ]
                        }}
                    "#,
                    inline_entry(format, entry)
                ));
            };
            let indentation = parsed.entries().first().map_or_else(
                || "  ".to_owned(),
                |first| {
                    let start = first.key_span.start().to_usize();
                    text.get(line_start(text, start)..start)
                        .unwrap_or_default()
                        .to_owned()
                },
            );
            let property = formatdoc!(
                r#"
                    "plugins": [
                    {indentation}  {}
                    {indentation}]"#,
                inline_entry(format, entry)
            );
            match parsed.entries().last() {
                Some(last) => {
                    let end = last.value.span.end().to_usize();
                    Ok(formatdoc!(
                        r#"
                            {},
                            {indentation}{property}{}"#,
                        text.get(..end).unwrap_or_default(),
                        text.get(end..).unwrap_or_default()
                    ))
                }
                None => {
                    let close = parsed.root.span.end().to_usize().saturating_sub(1);
                    Ok(formatdoc!(
                        r#"
                            {}
                            {indentation}{property}
                            {}"#,
                        text.get(..parsed.root.span.start().to_usize() + 1)
                            .unwrap_or_default(),
                        text.get(close..).unwrap_or_default()
                    ))
                }
            }
        }
    }
}

pub fn add_plugin(
    text: &str,
    format: ConfigurationFormat,
    entry: &PluginEntry,
) -> Result<String, ConfigurationEditError> {
    let parsed = ParsedPlugins::read(text, format)?;
    let Some(plugins) = parsed.as_ref().and_then(ParsedPlugins::plugins) else {
        return add_to_missing_plugins(text, format, parsed.as_ref(), entry);
    };
    if plugins.value.value == ConfigurationNodeValue::Null {
        return Err(ConfigurationEditError::PluginsIsNull);
    }
    let items = sequence_items(&plugins.value)?;
    if items
        .iter()
        .any(|item| plugin_name(item) == Some(entry.name.as_str()))
    {
        return Err(ConfigurationEditError::PluginAlreadyDeclared {
            name: entry.name.clone(),
        });
    }
    let inline_toml = format != ConfigurationFormat::Toml || is_toml_inline_value(text, plugins);
    if inline_toml && is_flow_list(text, &plugins.value) {
        let spans: Vec<Span> = items.iter().map(|item| item.span).collect();
        let mut list = FlowList::read(text, format, plugins.value.span, &spans).ok_or(
            ConfigurationEditError::UnsupportedLayout {
                detail: "the list has no brackets",
            },
        )?;
        list.append(inline_entry(format, entry));
        return Ok(list.render(text));
    }
    match format {
        ConfigurationFormat::Toml => {
            let starts = toml_plugin_table_starts(text);
            let Some(last) = starts.last() else {
                return Err(ConfigurationEditError::UnsupportedLayout {
                    detail: "no [[plugins]] table header",
                });
            };
            let end = end_of_toml_plugin_entry(text, *last);
            let before = with_final_line_break(text.get(..end).unwrap_or_default());
            let blank = if before.ends_with(concat!("\n", "\n",)) {
                ""
            } else {
                "\n"
            };
            let after = text.get(end..).unwrap_or_default();
            let after_separator = if after.is_empty() { "" } else { "\n" };
            Ok(format!(
                "{before}{blank}{}{after_separator}{after}",
                toml_table(entry)
            ))
        }
        ConfigurationFormat::Yaml => {
            let Some(last) = items.last() else {
                return Err(ConfigurationEditError::UnsupportedLayout {
                    detail: "an empty block list",
                });
            };
            let first_start = items
                .first()
                .map_or(0, |first| first.span.start().to_usize());
            let indentation: String = text
                .get(line_start(text, first_start)..first_start)
                .unwrap_or_default()
                .chars()
                .take_while(|character| *character == ' ')
                .collect();
            let end = line_end_with_terminator(text, last.span.end().to_usize().saturating_sub(1));
            let before = with_final_line_break(text.get(..end).unwrap_or_default());
            Ok(format!(
                "{before}{}{}",
                yaml_block_item(&indentation, entry),
                text.get(end..).unwrap_or_default()
            ))
        }
        ConfigurationFormat::Json | ConfigurationFormat::JsonWithComments => {
            Err(ConfigurationEditError::PluginsIsNotAList)
        }
    }
}

pub fn remove_plugin(
    text: &str,
    format: ConfigurationFormat,
    name: &str,
) -> Result<String, ConfigurationEditError> {
    let missing = || ConfigurationEditError::NoPluginNamed {
        name: name.to_owned(),
    };
    let parsed = ParsedPlugins::read(text, format)?.ok_or_else(missing)?;
    let plugins = parsed.plugins().ok_or_else(missing)?;
    let items = sequence_items(&plugins.value)?;
    let index = items
        .iter()
        .position(|item| plugin_name(item) == Some(name))
        .ok_or_else(missing)?;
    let inline_toml = format != ConfigurationFormat::Toml || is_toml_inline_value(text, plugins);
    if inline_toml && is_flow_list(text, &plugins.value) {
        let spans: Vec<Span> = items.iter().map(|item| item.span).collect();
        let mut list = FlowList::read(text, format, plugins.value.span, &spans).ok_or(
            ConfigurationEditError::UnsupportedLayout {
                detail: "the list has no brackets",
            },
        )?;
        list.remove(index);
        return Ok(list.render(text));
    }
    match format {
        ConfigurationFormat::Toml => {
            let starts = toml_plugin_table_starts(text);
            let start = *starts
                .get(index)
                .ok_or(ConfigurationEditError::UnsupportedLayout {
                    detail: "the [[plugins]] headers do not match the plugins",
                })?;
            let end = end_of_toml_plugin_entry(text, start);
            let before = text.get(..start).unwrap_or_default();
            let after = text.get(end..).unwrap_or_default();
            let before = if after.is_empty() {
                before.trim_end_matches('\n')
            } else {
                before
            };
            let joined = format!("{before}{after}");
            Ok(if joined.is_empty() || joined.ends_with('\n') {
                joined
            } else {
                format!("{joined}\n")
            })
        }
        ConfigurationFormat::Yaml => {
            let item = items.get(index).ok_or_else(missing)?;
            let start = line_start(text, item.span.start().to_usize());
            let end = match items.get(index + 1) {
                Some(next) => line_start(text, next.span.start().to_usize()),
                None => {
                    line_end_with_terminator(text, item.span.end().to_usize().saturating_sub(1))
                }
            };
            if items.len() == 1 {
                let key_line = line_start(text, plugins.key_span.start().to_usize());
                return Ok(format!(
                    "{}{}",
                    text.get(..key_line).unwrap_or_default(),
                    text.get(end..).unwrap_or_default()
                ));
            }
            Ok(format!(
                "{}{}",
                text.get(..start).unwrap_or_default(),
                text.get(end..).unwrap_or_default()
            ))
        }
        ConfigurationFormat::Json | ConfigurationFormat::JsonWithComments => {
            Err(ConfigurationEditError::PluginsIsNotAList)
        }
    }
}
