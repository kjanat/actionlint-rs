#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoverInline {
    Text(String),
    Strong(String),
    Code(String),
    Link { text: String, target: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HoverBlock {
    Heading(String),
    Paragraph(Vec<HoverInline>),
    Table {
        header: Vec<&'static str>,
        rows: Vec<Vec<Vec<HoverInline>>>,
    },
    Separator,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoverTextFormat {
    Markdown,
    PlainText,
}

pub fn text(text: impl Into<String>) -> HoverInline {
    HoverInline::Text(text.into())
}

pub fn paragraph(inlines: Vec<HoverInline>) -> HoverBlock {
    HoverBlock::Paragraph(inlines)
}

/// CommonMark lets a backslash escape every ASCII punctuation character, and an escaped character
/// is literal text, so no text from a checked file becomes markup or raw HTML.
///
/// - [CommonMark 0.31.2, backslash escapes][backslash-escapes]
/// - [GitHub Flavored Markdown, tables: an escaped pipe inside a cell][tables-extension]
///
/// [backslash-escapes]: https://spec.commonmark.org/0.31.2/#backslash-escapes
/// [tables-extension]: https://github.github.com/gfm/#tables-extension-
fn escaped_markdown(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if character.is_ascii_punctuation() {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

fn on_one_line(text: &str) -> String {
    text.split(['\r', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn code_span(code: &str) -> String {
    let longest_backtick_run = code
        .split(|character| character != '`')
        .map(str::len)
        .max()
        .unwrap_or(0);
    let fence = "`".repeat(longest_backtick_run + 1);
    let padding = if code.starts_with('`') || code.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{padding}{code}{padding}{fence}")
}

fn markdown_of_inline(inline: &HoverInline) -> String {
    match inline {
        HoverInline::Text(text) => escaped_markdown(text),
        HoverInline::Strong(text) => format!("**{}**", escaped_markdown(text)),
        HoverInline::Code(code) => code_span(code),
        HoverInline::Link { text, target } => format!("[{}]({target})", escaped_markdown(text)),
    }
}

fn plain_text_of_inline(inline: &HoverInline) -> String {
    match inline {
        HoverInline::Text(text) | HoverInline::Strong(text) | HoverInline::Code(text) => {
            text.clone()
        }
        HoverInline::Link { text, target } => format!("{text} ({target})"),
    }
}

fn cell_text(cell: &[HoverInline], format: HoverTextFormat) -> String {
    let rendered: String = cell
        .iter()
        .map(|inline| match format {
            HoverTextFormat::Markdown => match inline {
                HoverInline::Code(code) => code_span(&code.replace('|', "\\|")),
                HoverInline::Text(_) | HoverInline::Strong(_) | HoverInline::Link { .. } => {
                    markdown_of_inline(inline)
                }
            },
            HoverTextFormat::PlainText => plain_text_of_inline(inline),
        })
        .collect();
    on_one_line(&rendered)
}

fn rendered_block(block: &HoverBlock, format: HoverTextFormat) -> String {
    match (block, format) {
        (HoverBlock::Heading(heading), HoverTextFormat::Markdown) => {
            format!("### {}", escaped_markdown(&on_one_line(heading)))
        }
        (HoverBlock::Heading(heading), HoverTextFormat::PlainText) => on_one_line(heading),
        (HoverBlock::Paragraph(inlines), HoverTextFormat::Markdown) => {
            inlines.iter().map(markdown_of_inline).collect()
        }
        (HoverBlock::Paragraph(inlines), HoverTextFormat::PlainText) => {
            inlines.iter().map(plain_text_of_inline).collect()
        }
        (
            HoverBlock::Table { header, rows },
            HoverTextFormat::Markdown | HoverTextFormat::PlainText,
        ) => {
            let row_line = |cells: Vec<String>| match format {
                HoverTextFormat::Markdown => format!("| {} |", cells.join(" | ")),
                HoverTextFormat::PlainText => cells.join(" | "),
            };
            let mut lines = vec![row_line(
                header.iter().map(|title| (*title).to_owned()).collect(),
            )];
            if format == HoverTextFormat::Markdown {
                lines.push(row_line(header.iter().map(|_| "---".to_owned()).collect()));
            }
            lines.extend(
                rows.iter()
                    .map(|row| row_line(row.iter().map(|cell| cell_text(cell, format)).collect())),
            );
            lines.join("\n")
        }
        (HoverBlock::Separator, HoverTextFormat::Markdown | HoverTextFormat::PlainText) => {
            "---".to_owned()
        }
    }
}

pub fn rendered_hover(blocks: &[HoverBlock], format: HoverTextFormat) -> String {
    let mut lines: Vec<String> = Vec::new();
    for block in blocks {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(rendered_block(block, format));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use indoc::indoc;

    use super::*;

    fn blocks() -> Vec<HoverBlock> {
        vec![
            HoverBlock::Heading("Set *up*\n<b>".to_owned()),
            paragraph(vec![
                HoverInline::Strong("rule/code".to_owned()),
                text(" uses "),
                HoverInline::Code("a`b".to_owned()),
                text(" see "),
                HoverInline::Link {
                    text: "the [run]".to_owned(),
                    target: "https://github.com/o/r/actions/runs/1".to_owned(),
                },
            ]),
            HoverBlock::Table {
                header: vec!["Input", "Description"],
                rows: vec![vec![vec![text("a|b")], vec![text("line one\nline two")]]],
            },
            HoverBlock::Separator,
        ]
    }

    #[test]
    fn markdown_escapes_text_from_files_and_keeps_table_cells_on_one_line() {
        similar_asserts::assert_eq!(
            actual: rendered_hover(&blocks(), HoverTextFormat::Markdown),
            expected: indoc! {r#"
                ### Set \*up\* \<b\>

                **rule\/code** uses ``a`b`` see [the \[run\]](https://github.com/o/r/actions/runs/1)

                | Input | Description |
                | --- | --- |
                | a\|b | line one line two |

                ---"#}
        );
    }

    #[test]
    fn plain_text_keeps_the_words_and_writes_a_link_target_after_its_text() {
        similar_asserts::assert_eq!(
            actual: rendered_hover(&blocks(), HoverTextFormat::PlainText),
            expected: indoc! {r#"
                Set *up* <b>

                rule/code uses a`b see the [run] (https://github.com/o/r/actions/runs/1)

                Input | Description
                a|b | line one line two

                ---"#}
        );
    }
}
