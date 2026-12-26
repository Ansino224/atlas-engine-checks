//! A small JSON reader for untrusted text: depth and value count are limited while reading, so a
//! hostile file cannot grow memory or the stack, and every error names the byte it is at.

/// A JSON value. Objects keep the order of the file.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

/// What the reader refuses to grow past.
#[derive(Clone, Copy, Debug)]
pub(super) struct JsonLimits {
    /// Deepest nesting of arrays and objects.
    pub(super) depth: usize,
    /// Most values of any kind (an array or object counts as one).
    pub(super) values: usize,
}

/// Why the text is not accepted.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum JsonError {
    /// The text is not JSON; `at` is the byte offset.
    Syntax { at: usize, reason: &'static str },
    /// A limit was hit.
    Limit {
        what: &'static str,
        value: usize,
        limit: usize,
    },
}

/// Largest whole number a double holds exactly (2^53 - 1).
const EXACT: f64 = 9_007_199_254_740_991.0; // fixed: the exact integer range of an f64

impl Json {
    /// The member of an object, the first one if the key is repeated.
    pub(super) fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(members) => members.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub(super) fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(text) => Some(text),
            _ => None,
        }
    }

    pub(super) fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(items) => Some(items),
            _ => None,
        }
    }

    pub(super) fn as_obj(&self) -> Option<&[(String, Json)]> {
        match self {
            Json::Obj(members) => Some(members),
            _ => None,
        }
    }

    pub(super) fn as_bool(&self) -> Option<bool> {
        match self {
            Json::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub(super) fn as_f64(&self) -> Option<f64> {
        match self {
            Json::Num(number) => Some(*number),
            _ => None,
        }
    }

    /// A whole, non-negative number below 2^53.
    pub(super) fn as_usize(&self) -> Option<usize> {
        let number = self.as_f64()?;
        if number.fract() == 0.0 && (0.0..=EXACT).contains(&number) {
            usize::try_from(number as u64).ok()
        } else {
            None
        }
    }
}

/// Reads one JSON value that fills the whole text.
///
/// # Errors
/// `JsonError::Syntax` for text that is not JSON (including numbers that are not finite),
/// `JsonError::Limit` for text that nests or holds too much.
pub(super) fn parse(bytes: &[u8], limits: &JsonLimits) -> Result<Json, JsonError> {
    if let Err(error) = std::str::from_utf8(bytes) {
        return Err(JsonError::Syntax {
            at: error.valid_up_to(),
            reason: "the text is not valid UTF-8",
        });
    }
    let mut reader = Reader {
        bytes,
        at: 0,
        values: 0,
        limits: *limits,
    };
    let value = reader.value(0)?;
    reader.space();
    if reader.at != bytes.len() {
        return Err(reader.fail("there is more text after the value"));
    }
    Ok(value)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    values: usize,
    limits: JsonLimits,
}

impl Reader<'_> {
    fn fail(&self, reason: &'static str) -> JsonError {
        JsonError::Syntax {
            at: self.at,
            reason,
        }
    }

    fn space(&mut self) {
        while matches!(self.bytes.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn expect(&mut self, byte: u8, reason: &'static str) -> Result<(), JsonError> {
        self.space();
        if self.peek() == Some(byte) {
            self.at += 1;
            Ok(())
        } else {
            Err(self.fail(reason))
        }
    }

    fn count(&mut self) -> Result<(), JsonError> {
        self.values += 1;
        if self.values > self.limits.values {
            return Err(JsonError::Limit {
                what: "json_values",
                value: self.values,
                limit: self.limits.values,
            });
        }
        Ok(())
    }

    fn value(&mut self, depth: usize) -> Result<Json, JsonError> {
        self.space();
        self.count()?;
        match self.peek() {
            None => Err(self.fail("the text ends where a value is expected")),
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => self.string().map(Json::Str),
            Some(b't') => self.word("true", Json::Bool(true)),
            Some(b'f') => self.word("false", Json::Bool(false)),
            Some(b'n') => self.word("null", Json::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.fail("a value is expected here")),
        }
    }

    fn nest(&self, depth: usize) -> Result<usize, JsonError> {
        if depth >= self.limits.depth {
            return Err(JsonError::Limit {
                what: "json_depth",
                value: depth + 1,
                limit: self.limits.depth,
            });
        }
        Ok(depth + 1)
    }

    fn word(&mut self, word: &str, value: Json) -> Result<Json, JsonError> {
        if self.bytes[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            Ok(value)
        } else {
            Err(self.fail("a value is expected here"))
        }
    }

    fn array(&mut self, depth: usize) -> Result<Json, JsonError> {
        let inner = self.nest(depth)?;
        self.at += 1;
        let mut items = Vec::new();
        self.space();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            items.push(self.value(inner)?);
            self.space();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b']') => {
                    self.at += 1;
                    return Ok(Json::Arr(items));
                }
                _ => return Err(self.fail("a comma or the end of the array is expected")),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Json, JsonError> {
        let inner = self.nest(depth)?;
        self.at += 1;
        let mut members = Vec::new();
        self.space();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Ok(Json::Obj(members));
        }
        loop {
            self.space();
            if self.peek() != Some(b'"') {
                return Err(self.fail("a member name in quotes is expected"));
            }
            let key = self.string()?;
            self.expect(b':', "a colon is expected after the member name")?;
            members.push((key, self.value(inner)?));
            self.space();
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(b'}') => {
                    self.at += 1;
                    return Ok(Json::Obj(members));
                }
                _ => return Err(self.fail("a comma or the end of the object is expected")),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, JsonError> {
        let digits = self
            .bytes
            .get(self.at..self.at + 4)
            .ok_or_else(|| self.fail("a \\u escape needs four hex digits"))?;
        let mut code = 0;
        for digit in digits {
            let value = char::from(*digit)
                .to_digit(16)
                .ok_or_else(|| self.fail("a \\u escape needs four hex digits"))?;
            code = code * 16 + value;
        }
        self.at += 4;
        Ok(code)
    }

    fn string(&mut self) -> Result<String, JsonError> {
        self.at += 1;
        let mut out = String::new();
        loop {
            let start = self.at;
            while !matches!(self.peek(), None | Some(b'"' | b'\\' | 0..=0x1f)) {
                self.at += 1;
            }
            // The whole text was checked to be UTF-8 and the stops are ASCII, so this is a
            // character boundary.
            out.push_str(&String::from_utf8_lossy(&self.bytes[start..self.at]));
            match self.peek() {
                Some(b'"') => {
                    self.at += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.at += 1;
                    out.push(self.escape()?);
                }
                Some(_) => return Err(self.fail("a control character is not allowed in a string")),
                None => return Err(self.fail("the string is not closed")),
            }
        }
    }

    fn escape(&mut self) -> Result<char, JsonError> {
        let Some(byte) = self.peek() else {
            return Err(self.fail("the string is not closed"));
        };
        self.at += 1;
        Ok(match byte {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let first = self.hex4()?;
                let code = if (0xd800..0xdc00).contains(&first) {
                    if !self.bytes[self.at..].starts_with(b"\\u") {
                        return Err(self.fail("a high surrogate needs a low one after it"));
                    }
                    self.at += 2;
                    let second = self.hex4()?;
                    if !(0xdc00..0xe000).contains(&second) {
                        return Err(self.fail("a high surrogate needs a low one after it"));
                    }
                    0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00)
                } else {
                    first
                };
                char::from_u32(code).ok_or_else(|| self.fail("this escape is not a character"))?
            }
            _ => {
                self.at -= 1;
                return Err(self.fail("this escape is not allowed"));
            }
        })
    }

    fn digits(&mut self) -> usize {
        let start = self.at;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        self.at - start
    }

    fn number(&mut self) -> Result<Json, JsonError> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.at += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(self.fail("a number cannot start with a zero digit"));
                }
            }
            Some(b'1'..=b'9') => {
                self.digits();
            }
            _ => return Err(self.fail("a digit is expected")),
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            if self.digits() == 0 {
                return Err(self.fail("a digit is expected after the point"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if self.digits() == 0 {
                return Err(self.fail("a digit is expected in the exponent"));
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at]).unwrap_or("0");
        match text.parse::<f64>() {
            Ok(number) if number.is_finite() => Ok(Json::Num(number)),
            _ => {
                self.at = start;
                Err(self.fail("this number is not a finite double"))
            }
        }
    }
}
