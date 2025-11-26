//! A small reader for JSON with comments. It shares no code with ymlio, so it can judge the results.

use std::iter::Peekable;
use std::str::Chars;

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Value {
    /// A number, `true`, `false` or `null`, as it is written.
    Word(String),
    Text(String),
    List(Vec<Value>),
    Map(Vec<(String, Value)>),
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Document {
    pub value: Value,
    /// Without the blanks around their lines.
    pub comments: Vec<String>,
    /// JSON without comments and without a comma behind the last entry.
    pub is_plain: bool,
}

struct Reader<'t> {
    rest: Peekable<Chars<'t>>,
    comments: Vec<String>,
    is_plain: bool,
}

/// `None` if the text is not JSON with comments.
pub(crate) fn read(text: &str) -> Option<Document> {
    let mut reader = Reader {
        rest: text.trim_start_matches('\u{feff}').chars().peekable(),
        comments: Vec::new(),
        is_plain: true,
    };
    let value = reader.value()?;
    reader.gap()?;
    reader.rest.next().is_none().then_some(Document {
        value,
        is_plain: reader.is_plain && reader.comments.is_empty(),
        comments: reader.comments,
    })
}

impl Reader<'_> {
    fn gap(&mut self) -> Option<()> {
        loop {
            match self.rest.peek() {
                Some(' ' | '\t' | '\n' | '\r') => drop(self.rest.next()),
                Some('/') => {
                    let mut comment = String::from(self.rest.next()?);
                    comment.push(self.rest.next()?);
                    if comment == "//" {
                        while let Some(letter) = self.rest.next_if(|letter| !matches!(letter, '\n' | '\r')) {
                            comment.push(letter);
                        }
                    } else if comment == "/*" {
                        while comment.len() < 4 || !comment.ends_with("*/") {
                            comment.push(self.rest.next()?);
                        }
                    } else {
                        return None;
                    }
                    let lines: Vec<_> = comment.lines().map(str::trim).collect();
                    self.comments.push(lines.join("\n"));
                }
                _ => return Some(()),
            }
        }
    }

    fn value(&mut self) -> Option<Value> {
        self.gap()?;
        match self.rest.peek()? {
            '{' => {
                let entries = self.entries('}', |reader| {
                    let key = reader.text()?;
                    reader.gap()?;
                    reader.rest.next_if_eq(&':')?;
                    Some((key, reader.value()?))
                })?;
                Some(Value::Map(entries))
            }
            '[' => self.entries(']', Reader::value).map(Value::List),
            '"' => self.text().map(Value::Text),
            _ => {
                let mut word = String::new();
                let is_part = |letter: &char| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '+' | '.');
                while let Some(letter) = self.rest.next_if(is_part) {
                    word.push(letter);
                }
                let is_number = word.parse::<f64>().is_ok()
                    && word.starts_with(['-', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9']);
                (is_number || matches!(word.as_str(), "true" | "false" | "null")).then_some(Value::Word(word))
            }
        }
    }

    fn entries<Entry>(&mut self, close: char, read: impl Fn(&mut Self) -> Option<Entry>) -> Option<Vec<Entry>> {
        self.rest.next()?;
        let mut entries = Vec::new();
        loop {
            self.gap()?;
            if self.rest.next_if_eq(&close).is_some() {
                self.is_plain &= entries.is_empty();
                return Some(entries);
            }
            entries.push(read(self)?);
            self.gap()?;
            if self.rest.next_if_eq(&close).is_some() {
                return Some(entries);
            }
            self.rest.next_if_eq(&',')?;
        }
    }

    fn text(&mut self) -> Option<String> {
        self.rest.next_if_eq(&'"')?;
        let mut text = String::new();
        loop {
            match self.rest.next()? {
                '"' => return Some(text),
                '\n' | '\r' => return None,
                '\\' => match self.rest.next()? {
                    letter @ ('"' | '\\' | '/') => text.push(letter),
                    'n' => text.push('\n'),
                    't' => text.push('\t'),
                    'r' => text.push('\r'),
                    'b' => text.push('\u{8}'),
                    'f' => text.push('\u{c}'),
                    'u' => {
                        let digits: String = self.rest.by_ref().take(4).collect();
                        text.push(char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?);
                    }
                    _ => return None,
                },
                letter => text.push(letter),
            }
        }
    }
}
