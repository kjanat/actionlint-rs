use actionlint_diagnostics::source_text::Span;

const OPENING_DELIMITER: &str = "${{";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TemplateExpressionLocation {
    pub delimited_span: Span,
    pub inner_span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UnterminatedTemplateExpression {
    pub opening_delimiter_span: Span,
    pub inner_span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TemplateExpressionScan {
    pub terminated_expressions: Vec<TemplateExpressionLocation>,
    pub unterminated_expression: Option<UnterminatedTemplateExpression>,
}

pub fn scan_template_expressions(text: &str) -> TemplateExpressionScan {
    let mut terminated_expressions = Vec::new();
    let mut search_start = 0;
    while let Some(relative_opening) = text
        .get(search_start..)
        .and_then(|rest| rest.find(OPENING_DELIMITER))
    {
        let opening = search_start + relative_opening;
        let inner_start = opening + OPENING_DELIMITER.len();
        let Some(inner_length) = closing_braces_start(&text.as_bytes()[inner_start..]) else {
            return TemplateExpressionScan {
                terminated_expressions,
                unterminated_expression: Some(UnterminatedTemplateExpression {
                    opening_delimiter_span: Span::between_offsets_saturating(opening, inner_start),
                    inner_span: Span::between_offsets_saturating(inner_start, text.len()),
                }),
            };
        };
        let inner_end = inner_start + inner_length;
        search_start = inner_end + 2;
        terminated_expressions.push(TemplateExpressionLocation {
            delimited_span: Span::between_offsets_saturating(opening, search_start),
            inner_span: Span::between_offsets_saturating(inner_start, inner_end),
        });
    }
    TemplateExpressionScan {
        terminated_expressions,
        unterminated_expression: None,
    }
}

pub(crate) fn closing_braces_start(inner: &[u8]) -> Option<usize> {
    let mut inside_string_literal = false;
    for (index, byte) in inner.iter().enumerate() {
        match byte {
            b'\'' => inside_string_literal = !inside_string_literal,
            b'}' if !inside_string_literal && index > 0 && inner[index - 1] == b'}' => {
                return Some(index - 1);
            }
            _ => {}
        }
    }
    None
}
