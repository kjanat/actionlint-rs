use crate::configuration::ConfigurationFormat;
use actionlint_diagnostics::source_text::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CommentSyntax {
    Hash,
    SlashesAndBlocks,
}

impl CommentSyntax {
    fn of(format: ConfigurationFormat) -> Self {
        match format {
            ConfigurationFormat::Yaml | ConfigurationFormat::Toml => Self::Hash,
            ConfigurationFormat::Json | ConfigurationFormat::JsonWithComments => {
                Self::SlashesAndBlocks
            }
        }
    }

    fn comment_length(self, text: &str) -> Option<usize> {
        let to_line_end = |text: &str| text.find(['\n', '\r']).unwrap_or(text.len());
        match self {
            Self::Hash => text.starts_with('#').then(|| to_line_end(text)),
            Self::SlashesAndBlocks => {
                if text.starts_with("//") {
                    Some(to_line_end(text))
                } else {
                    text.strip_prefix("/*")
                        .map(|rest| rest.find("*/").map_or(text.len(), |end| end + 4))
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ListElement {
    leading_comment: String,
    leading_comment_on_own_line: bool,
    value: String,
    before_comma: String,
    has_comma: bool,
    same_line_comment: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowList {
    syntax: CommentSyntax,
    open: usize,
    close: usize,
    multiline: bool,
    indentation: String,
    closing_indentation: Option<String>,
    single_line_prefix: String,
    single_line_suffix: String,
    trailing_comma: bool,
    elements: Vec<ListElement>,
}

fn skip_whitespace_and_comments(text: &str, position: usize, syntax: CommentSyntax) -> usize {
    let mut position = position;
    loop {
        let rest = text.get(position..).unwrap_or_default();
        let trimmed = rest.trim_start();
        position += rest.len() - trimmed.len();
        match syntax.comment_length(trimmed) {
            Some(length) if length > 0 => position += length,
            Some(_) | None => return position,
        }
    }
}

fn line_indentation(text: &str, position: usize) -> String {
    let line_start = text
        .get(..position)
        .and_then(|before| before.rfind('\n'))
        .map_or(0, |index| index + 1);
    text.get(line_start..position)
        .unwrap_or_default()
        .chars()
        .take_while(|character| *character == ' ' || *character == '\t')
        .collect()
}

impl FlowList {
    pub fn read(
        text: &str,
        format: ConfigurationFormat,
        list: Span,
        elements: &[Span],
    ) -> Option<Self> {
        let syntax = CommentSyntax::of(format);
        let open = list.start().to_usize();
        let close = list.end().to_usize().checked_sub(1)?;
        if text.get(open..=open) != Some("[") || text.get(close..=close) != Some("]") {
            return None;
        }
        let inside = text.get(open + 1..close)?;
        let multiline = inside.contains('\n');
        let mut parsed = Vec::new();
        let mut segment_end = open + 1;
        for element in elements {
            let start = element.start().to_usize();
            let end = element.end().to_usize();
            let leading = text.get(segment_end..start)?;
            let leading_comment = leading.trim().to_owned();
            let after_comment = leading.trim_end_matches([' ', '\t']);
            let leading_comment_on_own_line = !leading_comment.is_empty()
                && after_comment
                    .rsplit_once(leading_comment.as_str())
                    .is_some_and(|(_, after)| after.contains('\n'));
            let after_value = skip_whitespace_and_comments(text, end, syntax);
            let has_comma = text.get(after_value..=after_value) == Some(",");
            let (before_comma, mut next) = if has_comma {
                (text.get(end..after_value)?.to_owned(), after_value + 1)
            } else {
                (String::new(), end)
            };
            let mut same_line_comment = String::new();
            let rest = text.get(next..close).unwrap_or_default();
            let spaces = rest.len() - rest.trim_start_matches([' ', '\t']).len();
            let candidate = rest.get(spaces..).unwrap_or_default();
            if let Some(length) = syntax.comment_length(candidate) {
                let comment = candidate.get(..length).unwrap_or_default();
                let after = candidate.get(length..).unwrap_or_default();
                let ends_line = after
                    .trim_start_matches([' ', '\t'])
                    .starts_with(['\n', '\r']);
                if !comment.contains('\n') && (ends_line || after.trim().is_empty()) {
                    same_line_comment = comment.to_owned();
                    next += spaces + length;
                }
            }
            parsed.push(ListElement {
                leading_comment,
                leading_comment_on_own_line,
                value: text.get(start..end)?.to_owned(),
                before_comma,
                has_comma,
                same_line_comment,
            });
            segment_end = next;
        }
        let first_value = elements.first().map(|element| element.start().to_usize());
        let indentation = first_value.map_or_else(
            || format!("{}  ", line_indentation(text, open)),
            |start| line_indentation(text, start),
        );
        let closing_text = text.get(segment_end..close).unwrap_or_default();
        let closing_indentation = closing_text
            .rsplit_once('\n')
            .map(|(_, indentation)| indentation.to_owned());
        Some(Self {
            syntax,
            open,
            close,
            multiline,
            indentation,
            closing_indentation,
            single_line_prefix: match first_value {
                Some(start) => text.get(open + 1..start),
                None => Some(inside),
            }
            .filter(|prefix| prefix.trim().is_empty())
            .unwrap_or_default()
            .to_owned(),
            single_line_suffix: if closing_text.trim().is_empty() {
                closing_text.to_owned()
            } else {
                String::new()
            },
            trailing_comma: parsed.last().is_some_and(|last| last.has_comma),
            elements: parsed,
        })
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.elements.len() {
            self.elements.remove(index);
        }
    }

    pub fn append(&mut self, value: String) {
        self.elements.push(ListElement {
            leading_comment: String::new(),
            leading_comment_on_own_line: false,
            value,
            before_comma: String::new(),
            has_comma: false,
            same_line_comment: String::new(),
        });
    }

    fn element_text(&self, element: &ListElement, writes_comma: bool) -> String {
        let mut text = String::new();
        if !element.leading_comment.is_empty() {
            text.push_str(&element.leading_comment);
            if element.leading_comment_on_own_line {
                text.push('\n');
                text.push_str(&self.indentation);
            } else {
                text.push(' ');
            }
        }
        text.push_str(&element.value);
        if writes_comma {
            text.push_str(&element.before_comma);
            text.push(',');
        } else {
            text.push_str(element.before_comma.trim_end());
        }
        if !element.same_line_comment.is_empty() {
            text.push(' ');
            text.push_str(&element.same_line_comment);
        }
        text
    }

    pub fn render(&self, text: &str) -> String {
        let trailing_comma = self.trailing_comma;
        let count = self.elements.len();
        let mut list = String::from("[");
        if self.multiline {
            for (index, element) in self.elements.iter().enumerate() {
                let writes_comma = index + 1 < count || trailing_comma;
                list.push('\n');
                list.push_str(&self.indentation);
                list.push_str(&self.element_text(element, writes_comma));
            }
            let ends_with_line_comment = self.elements.last().is_some_and(|last| {
                !last.same_line_comment.is_empty()
                    && (self.syntax == CommentSyntax::Hash
                        || last.same_line_comment.starts_with("//"))
            });
            match &self.closing_indentation {
                Some(indentation) => {
                    list.push('\n');
                    list.push_str(indentation);
                }
                None if ends_with_line_comment => list.push('\n'),
                None => {}
            }
        } else {
            list.push_str(&self.single_line_prefix);
            let rendered: Vec<String> = self
                .elements
                .iter()
                .enumerate()
                .map(|(index, element)| {
                    let mut element = element.clone();
                    element.before_comma = element.before_comma.trim_end().to_owned();
                    self.element_text(&element, index + 1 == count && trailing_comma)
                })
                .collect();
            list.push_str(&rendered.join(", "));
            list.push_str(&self.single_line_suffix);
        }
        list.push(']');
        format!(
            "{}{list}{}",
            text.get(..self.open).unwrap_or_default(),
            text.get(self.close + 1..).unwrap_or_default()
        )
    }
}
