#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoTokenKind {
    Identifier,
    StringLiteral,
    Punctuation,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoToken {
    pub kind: GoTokenKind,
    pub text: String,
    pub line: usize,
}

impl GoToken {
    pub fn is(&self, kind: GoTokenKind, text: &str) -> bool {
        self.kind == kind && self.text == text
    }

    pub fn is_punctuation(&self, text: &str) -> bool {
        self.is(GoTokenKind::Punctuation, text)
    }

    pub fn is_identifier(&self, text: &str) -> bool {
        self.is(GoTokenKind::Identifier, text)
    }
}

/// Go operators of more than one character, longest first.
///
/// - [The Go Programming Language Specification, Operators and punctuation][operators]
///
/// [operators]: https://go.dev/ref/spec#Operators_and_punctuation
const MULTIPLE_CHARACTER_OPERATORS: [&str; 25] = [
    "<<=", ">>=", "&^=", "...", "&&", "||", "<-", "++", "--", "==", "!=", "<=", ">=", ":=", "+=",
    "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<", ">>", "&^",
];

fn decode_escape(characters: &[char], index: &mut usize, decoded: &mut String) {
    let Some(&escaped) = characters.get(*index) else {
        return;
    };
    *index += 1;
    let numeric = |digits: usize, radix: u32, index: &mut usize| {
        let text: String = characters.iter().skip(*index).take(digits).collect();
        *index += digits;
        u32::from_str_radix(&text, radix)
            .ok()
            .and_then(char::from_u32)
    };
    let character = match escaped {
        'a' => Some('\u{7}'),
        'b' => Some('\u{8}'),
        'f' => Some('\u{c}'),
        'n' => Some('\n'),
        'r' => Some('\r'),
        't' => Some('\t'),
        'v' => Some('\u{b}'),
        'x' => numeric(2, 16, index),
        'u' => numeric(4, 16, index),
        'U' => numeric(8, 16, index),
        '0'..='7' => {
            *index -= 1;
            numeric(3, 8, index)
        }
        other => Some(other),
    };
    decoded.extend(character);
}

/// Splits Go source text into identifiers, decoded string literals and punctuation, and drops
/// comments and white space.
///
/// - [The Go Programming Language Specification, Lexical elements][lexical-elements]
///
/// [lexical-elements]: https://go.dev/ref/spec#Lexical_elements
pub fn go_tokens(source: &str) -> Vec<GoToken> {
    let characters: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut index = 0;
    let mut line = 1;
    while let Some(&character) = characters.get(index) {
        let next = characters.get(index + 1).copied();
        if character == '\n' {
            line += 1;
            index += 1;
        } else if character.is_whitespace() {
            index += 1;
        } else if character == '/' && next == Some('/') {
            while characters
                .get(index)
                .is_some_and(|&current| current != '\n')
            {
                index += 1;
            }
        } else if character == '/' && next == Some('*') {
            index += 2;
            while index < characters.len()
                && !(characters[index] == '*' && characters.get(index + 1) == Some(&'/'))
            {
                if characters[index] == '\n' {
                    line += 1;
                }
                index += 1;
            }
            index += 2;
        } else if character == '"' {
            let start_line = line;
            let mut decoded = String::new();
            index += 1;
            while let Some(&current) = characters.get(index) {
                index += 1;
                match current {
                    '"' => break,
                    '\\' => decode_escape(&characters, &mut index, &mut decoded),
                    other => decoded.push(other),
                }
            }
            tokens.push(GoToken {
                kind: GoTokenKind::StringLiteral,
                text: decoded,
                line: start_line,
            });
        } else if character == '`' {
            let start_line = line;
            let mut text = String::new();
            index += 1;
            while let Some(&current) = characters.get(index) {
                index += 1;
                match current {
                    '`' => break,
                    '\r' => {}
                    other => {
                        if other == '\n' {
                            line += 1;
                        }
                        text.push(other);
                    }
                }
            }
            tokens.push(GoToken {
                kind: GoTokenKind::StringLiteral,
                text,
                line: start_line,
            });
        } else if character == '\'' {
            index += 1;
            while let Some(&current) = characters.get(index) {
                index += 1;
                match current {
                    '\'' => break,
                    '\\' => index += 1,
                    _ => {}
                }
            }
            tokens.push(GoToken {
                kind: GoTokenKind::Other,
                text: String::new(),
                line,
            });
        } else if character.is_alphabetic() || character == '_' {
            let start = index;
            while characters
                .get(index)
                .is_some_and(|&current| current.is_alphanumeric() || current == '_')
            {
                index += 1;
            }
            tokens.push(GoToken {
                kind: GoTokenKind::Identifier,
                text: characters[start..index].iter().collect(),
                line,
            });
        } else if character.is_ascii_digit() {
            let start = index;
            while characters.get(index).is_some_and(|&current| {
                current.is_alphanumeric() || current == '.' || current == '_'
            }) {
                index += 1;
            }
            tokens.push(GoToken {
                kind: GoTokenKind::Other,
                text: characters[start..index].iter().collect(),
                line,
            });
        } else {
            let rest: String = characters.iter().skip(index).take(3).collect();
            let operator = MULTIPLE_CHARACTER_OPERATORS
                .iter()
                .find(|operator| rest.starts_with(*operator))
                .map_or_else(|| character.to_string(), |operator| (*operator).to_owned());
            index += operator.chars().count();
            tokens.push(GoToken {
                kind: GoTokenKind::Punctuation,
                text: operator,
                line,
            });
        }
    }
    tokens
}
