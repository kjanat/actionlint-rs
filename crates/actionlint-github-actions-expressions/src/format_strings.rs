#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatStringScan {
    Valid { referenced_arguments: Vec<usize> },
    PlaceholderWithoutArgument { placeholder: usize },
    InvalidSyntax,
    UnsupportedFormatSpecifier { specifier: String },
}

struct Placeholder {
    argument_index: usize,
    specifier: String,
    closing_brace: usize,
}

/// The scan follows `Format.EvaluateCore` in the runner.
///
/// - [`Format.cs`, line 13][format-evaluation]
///
/// [format-evaluation]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/Expressions/Sdk/Functions/Format.cs#L13
pub fn scan_format_string(format: &str, supplied_argument_count: usize) -> FormatStringScan {
    let characters: Vec<char> = format.chars().collect();
    let character_at = |index: usize| characters.get(index).copied();
    let find_from = |wanted: char, start: usize| {
        characters
            .iter()
            .skip(start)
            .position(|character| *character == wanted)
            .map(|offset| start + offset)
    };
    let mut referenced_arguments = Vec::new();
    let mut unsupported_specifier = None;
    let mut index = 0;
    while index < characters.len() {
        let left_brace = find_from('{', index);
        let right_brace = find_from('}', index);
        match (left_brace, right_brace) {
            (Some(left), right) if right.is_none_or(|right| right > left) => {
                if character_at(left + 1) == Some('{') {
                    index = left + 2;
                    continue;
                }
                let placeholder = right
                    .filter(|right| *right > left + 1)
                    .and_then(|_| read_placeholder(&characters, left + 1));
                let Some(placeholder) = placeholder else {
                    return FormatStringScan::InvalidSyntax;
                };
                if placeholder.argument_index >= supplied_argument_count {
                    return FormatStringScan::PlaceholderWithoutArgument {
                        placeholder: placeholder.argument_index,
                    };
                }
                if !placeholder.specifier.is_empty() && unsupported_specifier.is_none() {
                    unsupported_specifier = Some(placeholder.specifier);
                }
                referenced_arguments.push(placeholder.argument_index);
                index = placeholder.closing_brace + 1;
            }
            (_, Some(right)) => {
                if character_at(right + 1) == Some('}') {
                    index = right + 2;
                } else {
                    return FormatStringScan::InvalidSyntax;
                }
            }
            (_, None) => break,
        }
    }
    match unsupported_specifier {
        Some(specifier) => FormatStringScan::UnsupportedFormatSpecifier { specifier },
        None => FormatStringScan::Valid {
            referenced_arguments,
        },
    }
}

/// The memory that the runner gives an expression.
///
/// - [`EvaluationContext.cs`, lines 27 to 31][expression-memory]
///
/// [expression-memory]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Sdk/DTExpressions2/Expressions2/Sdk/EvaluationContext.cs#L27-L31
const EXPRESSION_MEMORY_IN_BYTES: usize = 1_048_576;

/// The runner counts the memory of each text between two placeholders and of each argument apart.
///
/// - the size of a text: [`MemoryCounter.cs`, line 55][text-size]
/// - the texts of a `format` result: [`Format.cs`, lines 215 to 271][format-segments]
///
/// [text-size]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Sdk/DTExpressions2/Expressions2/Sdk/MemoryCounter.cs#L55
/// [format-segments]: https://github.com/actions/runner/blob/55f52e57985ab40b2bce0e5747564787525abaae/src/Sdk/DTExpressions2/Expressions2/Sdk/Functions/Format.cs#L215-L271
#[derive(Default)]
struct RenderedText {
    text: String,
    memory_in_bytes: usize,
}

impl RenderedText {
    fn append(&mut self, segment: &str) -> Option<()> {
        const MEMORY_OF_AN_EMPTY_TEXT_IN_BYTES: usize = 26;
        const MEMORY_OF_A_CODE_UNIT_IN_BYTES: usize = 2;
        if segment.is_empty() {
            return Some(());
        }
        self.memory_in_bytes += MEMORY_OF_AN_EMPTY_TEXT_IN_BYTES
            + MEMORY_OF_A_CODE_UNIT_IN_BYTES * segment.encode_utf16().count();
        if self.memory_in_bytes > EXPRESSION_MEMORY_IN_BYTES {
            return None;
        }
        self.text.push_str(segment);
        Some(())
    }
}

/// The rendering follows `Format.EvaluateCore` in the runner, for placeholders without a format
/// specifier. A larger text than the runner has memory for gives `None`.
///
/// - [`DTExpressions2` `Format.cs`, line 12][format-evaluation]
///
/// [format-evaluation]: https://github.com/actions/runner/blob/34c96b712197f3952e87e3c45135824c8d3b96ab/src/Sdk/DTExpressions2/Expressions2/Sdk/Functions/Format.cs#L12
pub(crate) fn render_format_string(format: &str, arguments: &[String]) -> Option<String> {
    let characters: Vec<char> = format.chars().collect();
    let mut rendered = RenderedText::default();
    let mut segment = String::new();
    let mut index = 0;
    while let Some(character) = characters.get(index).copied() {
        match (character, characters.get(index + 1).copied()) {
            ('{', Some('{')) | ('}', Some('}')) => {
                segment.push(character);
                rendered.append(&std::mem::take(&mut segment))?;
                index += 2;
            }
            ('{', _) => {
                let placeholder = read_placeholder(&characters, index + 1)?;
                if !placeholder.specifier.is_empty() {
                    return None;
                }
                rendered.append(&std::mem::take(&mut segment))?;
                rendered.append(arguments.get(placeholder.argument_index)?)?;
                index = placeholder.closing_brace + 1;
            }
            ('}', _) => return None,
            (other, _) => {
                segment.push(other);
                index += 1;
            }
        }
    }
    rendered.append(&segment)?;
    Some(rendered.text)
}

fn read_placeholder(characters: &[char], start: usize) -> Option<Placeholder> {
    let digit_count = characters
        .iter()
        .skip(start)
        .take_while(|character| character.is_ascii_digit())
        .count();
    if digit_count == 0 {
        return None;
    }
    let digits: String = characters.iter().skip(start).take(digit_count).collect();
    let argument_index = usize::from(digits.parse::<u8>().ok()?);
    let mut index = start + digit_count;
    match characters.get(index) {
        Some('}') => {
            return Some(Placeholder {
                argument_index,
                specifier: String::new(),
                closing_brace: index,
            });
        }
        Some(':') => index += 1,
        _ => return None,
    }
    let mut specifier = String::new();
    loop {
        let character = *characters.get(index)?;
        if character != '}' {
            specifier.push(character);
            index += 1;
        } else if characters.get(index + 1) == Some(&'}') {
            specifier.push('}');
            index += 2;
        } else {
            return Some(Placeholder {
                argument_index,
                specifier,
                closing_brace: index,
            });
        }
    }
}
