/// The grammar follows RFC 8259 sections 2 to 7.
pub(crate) fn is_strict_json(text: &str) -> bool {
    let mut reader = StrictJsonReader {
        bytes: text.as_bytes(),
        position: 0,
    };
    reader.skip_whitespace();
    if !reader.value() {
        return false;
    }
    reader.skip_whitespace();
    reader.position == reader.bytes.len()
}

struct StrictJsonReader<'text> {
    bytes: &'text [u8],
    position: usize,
}

impl StrictJsonReader<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    fn take(&mut self, expected: u8) -> bool {
        if self.peek() == Some(expected) {
            self.position += 1;
            return true;
        }
        false
    }

    fn take_word(&mut self, word: &[u8]) -> bool {
        if self.bytes[self.position..].starts_with(word) {
            self.position += word.len();
            return true;
        }
        false
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.position += 1;
        }
    }

    fn skip_digits(&mut self) -> usize {
        let start = self.position;
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.position += 1;
        }
        self.position - start
    }

    fn value(&mut self) -> bool {
        match self.peek() {
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => self.string(),
            Some(b't') => self.take_word(b"true"),
            Some(b'f') => self.take_word(b"false"),
            Some(b'n') => self.take_word(b"null"),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => false,
        }
    }

    fn object(&mut self) -> bool {
        self.position += 1;
        self.skip_whitespace();
        if self.take(b'}') {
            return true;
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') || !self.string() {
                return false;
            }
            self.skip_whitespace();
            if !self.take(b':') {
                return false;
            }
            self.skip_whitespace();
            if !self.value() {
                return false;
            }
            self.skip_whitespace();
            if self.take(b'}') {
                return true;
            }
            if !self.take(b',') {
                return false;
            }
        }
    }

    fn array(&mut self) -> bool {
        self.position += 1;
        self.skip_whitespace();
        if self.take(b']') {
            return true;
        }
        loop {
            self.skip_whitespace();
            if !self.value() {
                return false;
            }
            self.skip_whitespace();
            if self.take(b']') {
                return true;
            }
            if !self.take(b',') {
                return false;
            }
        }
    }

    fn string(&mut self) -> bool {
        self.position += 1;
        loop {
            match self.peek() {
                Some(b'"') => {
                    self.position += 1;
                    return true;
                }
                Some(b'\\') => {
                    self.position += 1;
                    match self.peek() {
                        Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => {
                            self.position += 1;
                        }
                        Some(b'u') => {
                            self.position += 1;
                            for _ in 0..4 {
                                if !self.peek().is_some_and(|byte| byte.is_ascii_hexdigit()) {
                                    return false;
                                }
                                self.position += 1;
                            }
                        }
                        _ => return false,
                    }
                }
                Some(0x00..=0x1f) | None => return false,
                Some(_) => self.position += 1,
            }
        }
    }

    fn number(&mut self) -> bool {
        self.take(b'-');
        if !self.take(b'0') && self.skip_digits() == 0 {
            return false;
        }
        if self.take(b'.') && self.skip_digits() == 0 {
            return false;
        }
        if self.take(b'e') || self.take(b'E') {
            if !self.take(b'+') {
                self.take(b'-');
            }
            if self.skip_digits() == 0 {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::is_strict_json;

    #[test]
    fn strict_json_follows_the_rfc_grammar() {
        for (text, strict) in [
            ("{\"value\":[1,true,null]}", true),
            (concat!(" \r\n", "[1]\t",), true),
            ("{\"url\":\"https://example.com/*ordinary string*/\"}", true),
            ("{}", true),
            ("[ ]", true),
            ("\"\\u00e9\\n\\\"\"", true),
            ("-0.5e+10", true),
            ("0", true),
            ("1E-2", true),
            ("false", true),
            ("{/* comment */ \"value\":1}", false),
            ("{'value':1}", false),
            ("{value:1}", false),
            ("[1,] trailing text", false),
            ("[1,]", false),
            ("{\"a\":1,}", false),
            ("[017,0x10,NaN]", false),
            ("01", false),
            ("1.", false),
            (".5", false),
            ("1e", false),
            ("-", false),
            ("+1", false),
            ("\"tab\there\"", false),
            ("\"\\x\"", false),
            ("\"\\u12\"", false),
            ("\"open", false),
            ("{\"a\" 1}", false),
            ("{\"a\":}", false),
            ("[1 2]", false),
            ("tru", false),
            ("nul", false),
            ("", false),
            ("[] []", false),
        ] {
            similar_asserts::assert_eq!(actual: is_strict_json(text), expected: strict, "{text:?}");
        }
    }
}
