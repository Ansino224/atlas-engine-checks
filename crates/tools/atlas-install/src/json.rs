//! A small reader of the JSON GitHub answers with: hostile text of a bounded size, read into
//! values with a depth limit, never a panic. Numbers other than whole ones of 0 or more are
//! [`Json::Other`], because nothing here needs them.

/// A value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Json {
    /// `null`, or a number that is not whole, is negative or is over 64 bits.
    Other,
    Bool(bool),
    Whole(u64),
    Text(String),
    List(Vec<Json>),
    /// The members in the order of the text; the first of a repeated name is the one read.
    Object(Vec<(String, Json)>),
}

impl Json {
    /// The member `name` of an object.
    pub(crate) fn get(&self, name: &str) -> Option<&Json> {
        match self {
            Self::Object(members) => members.iter().find(|(n, _)| n == name).map(|(_, v)| v),
            _ => None,
        }
    }
}

/// The deepest nesting read: GitHub's answers use four levels.
const MAX_DEPTH: usize = 32; // fixed: bounds the stack for a hostile text

/// Reads `text`; `None` when it is not JSON or is nested too deeply.
pub(crate) fn parse(text: &str) -> Option<Json> {
    let mut reader = Reader { rest: text };
    let value = reader.value(0)?;
    reader.space();
    reader.rest.is_empty().then_some(value)
}

struct Reader<'a> {
    rest: &'a str,
}

impl Reader<'_> {
    fn space(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\n', '\r']);
    }

    /// Takes `word` when it comes next.
    fn take(&mut self, word: &str) -> Option<()> {
        self.rest = self.rest.strip_prefix(word)?;
        Some(())
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        self.space();
        match self.rest.as_bytes().first()? {
            b'{' => self
                .items('{', '}', depth, |reader| {
                    reader.space();
                    let name = reader.text()?;
                    reader.space();
                    reader.take(":")?;
                    Some((name, reader.value(depth + 1)?))
                })
                .map(Json::Object),
            b'[' => self
                .items('[', ']', depth, |reader| reader.value(depth + 1))
                .map(Json::List),
            b'"' => self.text().map(Json::Text),
            b't' => self.take("true").map(|()| Json::Bool(true)),
            b'f' => self.take("false").map(|()| Json::Bool(false)),
            b'n' => self.take("null").map(|()| Json::Other),
            _ => self.number(),
        }
    }

    /// The items between `open` and `close`, with commas between them.
    fn items<T>(
        &mut self,
        open: char,
        close: char,
        depth: usize,
        mut item: impl FnMut(&mut Self) -> Option<T>,
    ) -> Option<Vec<T>> {
        self.rest = self.rest.strip_prefix(open).filter(|_| depth < MAX_DEPTH)?;
        let mut items = Vec::new();
        self.space();
        if let Some(rest) = self.rest.strip_prefix(close) {
            self.rest = rest;
            return Some(items);
        }
        loop {
            items.push(item(self)?);
            self.space();
            if let Some(rest) = self.rest.strip_prefix(close) {
                self.rest = rest;
                return Some(items);
            }
            self.take(",")?;
        }
    }

    fn digits(&mut self) -> Option<&str> {
        let end = self.rest.find(|c: char| !c.is_ascii_digit());
        let (digits, rest) = self.rest.split_at(end.unwrap_or(self.rest.len()));
        self.rest = rest;
        (!digits.is_empty()).then_some(digits)
    }

    fn number(&mut self) -> Option<Json> {
        let mut whole = self.take("-").is_none();
        let digits = self.digits()?;
        if digits.len() > 1 && digits.starts_with('0') {
            return None;
        }
        let value = digits.parse().ok();
        if self.take(".").is_some() {
            whole = false;
            self.digits()?;
        }
        if self.take("e").or_else(|| self.take("E")).is_some() {
            whole = false;
            let _ = self.take("+").or_else(|| self.take("-"));
            self.digits()?;
        }
        Some(value.filter(|_| whole).map_or(Json::Other, Json::Whole))
    }

    fn text(&mut self) -> Option<String> {
        self.take("\"")?;
        let mut text = String::new();
        loop {
            let end = self.rest.find(|c: char| c == '"' || c == '\\' || c < ' ')?;
            text.push_str(&self.rest[..end]);
            let stop = self.rest.as_bytes()[end];
            self.rest = &self.rest[end + 1..];
            match stop {
                b'"' => return Some(text),
                b'\\' => text.push(self.escaped()?),
                _ => return None,
            }
        }
    }

    fn escaped(&mut self) -> Option<char> {
        let kind = self.rest.chars().next()?;
        self.rest = &self.rest[kind.len_utf8()..];
        Some(match kind {
            '"' | '\\' | '/' => kind,
            'b' => '\u{8}',
            'f' => '\u{c}',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'u' => {
                let first = self.unit()?;
                if !(0xD800..0xDC00).contains(&first) {
                    return char::from_u32(first);
                }
                self.take("\\u")?;
                let second = self.unit()?;
                if !(0xDC00..0xE000).contains(&second) {
                    return None;
                }
                char::from_u32(0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00))?
            }
            _ => return None,
        })
    }

    /// Four hexadecimal digits.
    fn unit(&mut self) -> Option<u32> {
        let digits = self
            .rest
            .get(..4)
            .filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()))?;
        let unit = u32::from_str_radix(digits, 16).ok()?;
        self.rest = &self.rest[4..];
        Some(unit)
    }
}
