//! JSON with each entry on a line of its own, written as a block of YAML, so that both are merged and proved in the same way.
//!
//! Each line stays a line. It loses its comma and the `{` or `[` at its end, a comment gets a `#` in front, and a line with only
//! `}` or `]` is left out. What stands behind such a bracket goes to the line where the map or the list starts. [`write`] has to
//! make the same text out of it again, byte for byte. Otherwise the text is refused.

use crate::text::BYTE_ORDER_MARK;

/// One level in the block.
const LEVEL: &str = "  ";
/// In front of a comment that is further left than its entries.
const FURTHER_LEFT: char = '~';
/// Behind the start of a map or a list that has a comma behind its last entry.
const LAST_COMMA: &str = " #,";
/// Behind it stands what comes behind the last bracket, with the number of its letters in front.
const BEHIND: &str = " #}";

/// A text of JSON as a block.
#[derive(Debug)]
pub(super) struct Block {
    pub(super) text: String,
    /// The line in the JSON for each line of the block. Both are counted from 0.
    pub(super) lines: Vec<usize>,
    /// No line of the block says it, so it has to be the same on both sides.
    pub(super) indentation: String,
}

/// If an entry does not have a line of its own, or if something is written in an unusual way, the error is the number of this
/// line, counted from 0.
pub(super) fn read(json: &str) -> Result<Block, usize> {
    let indentation = match indentation(json) {
        Ok(indentation) => indentation.to_string(),
        // a line above it can be wrong too
        Err(line) => return Err(Reader::new("").read(json).err().unwrap_or(line)),
    };
    let text = Reader::new(&indentation).read(json)?;
    let (again, lines) = write(&text, &indentation).ok_or(0_usize)?;
    if again == json {
        return Ok(Block {
            text,
            lines,
            indentation,
        });
    }
    let same = json.split('\n').zip(again.split('\n'));
    Err(same.take_while(|(old, new)| old == new).count())
}

/// The blanks in front of the first entry. The error is the number of its line.
fn indentation(json: &str) -> Result<&str, usize> {
    let text = json.strip_prefix(BYTE_ORDER_MARK).unwrap_or(json);
    let mut lines = text
        .lines()
        .enumerate()
        .skip_while(|(_, line)| !line.starts_with(['{', '[']));
    let (start, _) = lines.next().ok_or(0_usize)?;
    let first = lines.find(|(_, line)| {
        let line = line.trim_start();
        !line.is_empty() && !line.starts_with(['/', '*'])
    });
    let (number, line) = first.ok_or(start)?;
    let end = line.len() - line.trim_start_matches([' ', '\t']).len();
    let blanks = line.get(..end).unwrap_or_default();
    let first = blanks.chars().next().ok_or(number)?;
    let is_even = blanks.chars().all(|blank| blank == first);
    is_even.then_some(blanks).ok_or(number)
}

/// A map or a list that is not closed yet.
#[derive(Debug)]
struct Open {
    is_list: bool,
    /// If there is a comma behind the last entry, `None` without an entry.
    has_comma: Option<bool>,
    /// The place in the block behind its start.
    at: usize,
}

struct Reader<'a> {
    indentation: &'a str,
    open: Vec<Open>,
    is_closed: bool,
    is_in_comment: bool,
    text: String,
}

impl<'a> Reader<'a> {
    fn new(indentation: &'a str) -> Reader<'a> {
        Reader {
            indentation,
            open: Vec::new(),
            is_closed: false,
            is_in_comment: false,
            text: String::new(),
        }
    }

    fn read(mut self, json: &str) -> Result<String, usize> {
        let without_mark = json.strip_prefix(BYTE_ORDER_MARK);
        if without_mark.is_some() {
            self.text.push_str(BYTE_ORDER_MARK);
        }
        let lines = without_mark.unwrap_or(json).split_inclusive('\n');
        for (number, line) in lines.clone().enumerate() {
            let content = line.strip_suffix('\n').unwrap_or(line);
            let content = content.strip_suffix('\r').unwrap_or(content);
            if let Some(written) = self.line(content).ok_or(number)? {
                self.text.push_str(&written);
                self.text.push_str(line.get(content.len()..).unwrap_or_default());
            }
        }
        // the last line break stands behind the last bracket
        if !json.ends_with('\n') {
            let end = self.text.trim_end_matches(['\r', '\n']).len();
            self.text.truncate(end);
        }
        if self.is_closed && !self.is_in_comment {
            Ok(self.text)
        } else {
            Err(lines.count().saturating_sub(1))
        }
    }

    /// The line of the block. `Some(None)` if there is none for it.
    fn line(&mut self, line: &str) -> Option<Option<String>> {
        let rest = line.trim_start_matches([' ', '\t']);
        if self.is_closed {
            return None;
        }
        if self.is_in_comment || rest.starts_with("//") || rest.starts_with("/*") {
            let from = if self.is_in_comment { 0 } else { 2 };
            if self.is_in_comment || rest.starts_with("/*") {
                let end = rest.get(from..)?.find("*/").map(|end| from + end + 2);
                self.is_in_comment = end.is_none();
                if end.is_some_and(|end| !rest.get(end..).unwrap_or_default().trim().is_empty()) {
                    return None;
                }
            }
            return Some(Some(self.comment(line)));
        }
        if rest.is_empty() {
            return Some(Some(line.to_string()));
        }
        if self.open.is_empty() {
            self.open(rest, "---".len())?;
            return Some(Some(format!("---{}", hidden(rest.get(1..)?)?)));
        }
        if rest.starts_with(['}', ']']) {
            self.close(rest)?;
            return Some(None);
        }
        self.entry(rest).map(Some)
    }

    /// The blanks in front of an entry in the block.
    fn blanks(&self) -> String {
        LEVEL.repeat(self.open.len().saturating_sub(1))
    }

    fn comment(&self, line: &str) -> String {
        let blanks = self.blanks();
        match line.strip_prefix(&self.indentation.repeat(self.open.len())) {
            Some(rest) => format!("{blanks}#{rest}"),
            None => format!("{blanks}#{FURTHER_LEFT}{line}"),
        }
    }

    fn open(&mut self, rest: &str, length: usize) -> Option<()> {
        let is_list = match rest.chars().next()? {
            '{' => false,
            '[' => true,
            _ => return None,
        };
        self.open.push(Open {
            is_list,
            has_comma: None,
            at: self.text.len() + length,
        });
        Some(())
    }

    fn close(&mut self, rest: &str) -> Option<()> {
        let open = self.open.pop()?;
        let mut hidden = if open.has_comma? { LAST_COMMA } else { "" }.to_string();
        let behind = rest.strip_prefix(if open.is_list { ']' } else { '}' })?;
        let without_comma = behind.strip_prefix(',').filter(|_| !self.open.is_empty());
        match self.open.last_mut() {
            Some(around) => around.has_comma = Some(without_comma.is_some()),
            None => self.is_closed = true,
        }
        let behind = without_comma.unwrap_or(behind);
        let comment = behind.trim_start_matches([' ', '\t']);
        if !comment.is_empty() && !is_whole(comment) {
            return None;
        }
        if !behind.is_empty() {
            hidden.push_str(&format!("{BEHIND}{}{behind}", behind.chars().count()));
        }
        self.text.insert_str(open.at, &hidden);
        Some(())
    }

    fn entry(&mut self, rest: &str) -> Option<String> {
        let blanks = self.blanks();
        let around = self.open.last_mut()?;
        if around.has_comma == Some(false) {
            return None;
        }
        let (start, value) = if around.is_list {
            ("-", rest)
        } else {
            rest.split_at_checked(key_end(rest)?)?
        };
        // the same blank as behind a dash
        let value = if around.is_list {
            value
        } else {
            value.strip_prefix(' ')?
        };
        let behind = value.get(1..).filter(|_| value.starts_with(['{', '[']));
        if let Some(behind) = behind.and_then(hidden) {
            self.open(value, blanks.len() + start.len())?;
            return Some(format!("{blanks}{start}{behind}"));
        }
        let (value, behind) = value.split_at_checked(value_end(value)?)?;
        let without_comma = behind.strip_prefix(',');
        around.has_comma = Some(without_comma.is_some());
        let behind = hidden(without_comma.unwrap_or(behind))?;
        Some(format!("{blanks}{start} {value}{behind}"))
    }
}

/// What stands behind an entry, with a `#` in front of its comment. `None` if it is no comment.
fn hidden(behind: &str) -> Option<String> {
    let comment = behind.trim_start_matches([' ', '\t']);
    let blanks = behind.get(..behind.len() - comment.len())?;
    match comment {
        "" => Some(blanks.to_string()),
        _ if is_whole(comment) && !blanks.is_empty() => Some(format!("{blanks}#{comment}")),
        _ => None,
    }
}

/// True for a comment that ends in this line, with nothing behind it.
fn is_whole(comment: &str) -> bool {
    comment.starts_with("//")
        || comment.strip_prefix("/*").and_then(|text| text.find("*/")) == comment.trim_end().len().checked_sub(4)
}

/// The place behind the colon.
fn key_end(text: &str) -> Option<usize> {
    let end = string_end(text)?;
    let behind = text.get(end..)?;
    let colon = behind.trim_start_matches([' ', '\t']).strip_prefix(':')?;
    Some(text.len() - colon.len())
}

/// The place behind a text in quotes at the start.
fn string_end(text: &str) -> Option<usize> {
    let mut is_escaped = false;
    let mut letters = text.char_indices();
    letters.next().filter(|(_, first)| *first == '"')?;
    for (at, letter) in letters {
        match letter {
            _ if is_escaped => is_escaped = false,
            '\\' => is_escaped = true,
            '"' => return Some(at + 1),
            _ => {}
        }
    }
    None
}

/// The place behind a value that ends in this line. What is inside of brackets has no comment.
fn value_end(text: &str) -> Option<usize> {
    let mut depth = 0_usize;
    let mut at = 0;
    loop {
        let rest = text.get(at..)?;
        let first = rest.chars().next()?;
        let length = match first {
            '"' => string_end(rest)?,
            '{' | '[' => {
                depth += 1;
                1
            }
            '}' | ']' => {
                depth = depth.checked_sub(1)?;
                1
            }
            ' ' | '\t' | ',' | ':' if depth > 0 => 1,
            _ => {
                let is_word = |letter: char| letter.is_ascii_alphanumeric() || ['+', '-', '.'].contains(&letter);
                rest.find(|letter| !is_word(letter)).unwrap_or(rest.len())
            }
        };
        if length == 0 {
            return None;
        }
        at += length;
        if depth == 0 {
            return Some(at);
        }
    }
}

/// Makes JSON out of a block, with the line in it for each line of the block. `None` if it cannot come from [`read`].
pub(super) fn write(block: &str, indentation: &str) -> Option<(String, Vec<usize>)> {
    let mark = block.strip_prefix(BYTE_ORDER_MARK);
    let text = mark.unwrap_or(block);
    let mut writer = Writer {
        indentation,
        open: Vec::new(),
        lines: Vec::new(),
        blank: Vec::new(),
        places: Vec::new(),
    };
    let lines: Vec<&str> = text.lines().collect();
    for (number, line) in lines.iter().enumerate() {
        writer.line(line, lines.get(number + 1..)?)?;
    }
    if writer.open.is_empty() {
        return None;
    }
    writer.close(0)?;
    writer.lines.extend(writer.blank.iter().map(ToString::to_string));
    let line_break = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut json = writer.lines.join(line_break);
    if text.ends_with('\n') {
        json.push_str(line_break);
    }
    if mark.is_some() {
        json.insert_str(0, BYTE_ORDER_MARK);
    }
    Some((json, writer.places))
}

/// A map or a list that is written.
struct Unfinished<'a> {
    is_list: bool,
    has_last_comma: bool,
    /// What stands behind its last bracket.
    behind: &'a str,
    /// The line of its last entry, and the place for a comma in it.
    last: Option<(usize, usize)>,
}

struct Writer<'a> {
    indentation: &'a str,
    open: Vec<Unfinished<'a>>,
    lines: Vec<String>,
    /// Empty lines that come behind the next brackets.
    blank: Vec<&'a str>,
    places: Vec<usize>,
}

impl<'a> Writer<'a> {
    fn line(&mut self, line: &'a str, below: &[&str]) -> Option<()> {
        let rest = line.trim_start_matches([' ', '\t']);
        if rest.is_empty() {
            self.blank.push(line);
            return Some(());
        }
        let level = (line.len() - rest.len()) / LEVEL.len();
        // the brackets around the whole text are no level of the block
        let depth = if self.open.is_empty() { 0 } else { level + 1 };
        self.close(depth)?;
        for blank in std::mem::take(&mut self.blank) {
            self.places.push(self.lines.len());
            self.lines.push(blank.to_string());
        }
        self.places.push(self.lines.len());
        if let Some(comment) = rest.strip_prefix('#') {
            self.lines.push(match comment.strip_prefix(FURTHER_LEFT) {
                Some(line) => line.to_string(),
                None => self.blanks() + comment,
            });
            return Some(());
        }
        if self.open.is_empty() {
            return self.start(String::new(), rest.strip_prefix("---")?, below);
        }
        let blanks = self.blanks();
        self.add_comma()?;
        let around = self.open.last()?;
        let (start, value) = if around.is_list {
            (blanks, rest.strip_prefix('-')?)
        } else {
            let (key, value) = rest.split_at_checked(key_end(rest)?)?;
            (blanks + key + " ", value)
        };
        if value.trim_start_matches([' ', '\t']).starts_with('#') || value.trim().is_empty() {
            return self.start(start, value, below);
        }
        let value = value.strip_prefix(' ')?;
        let (value, behind) = value.split_at_checked(value_end(value)?)?;
        let written = start + value;
        self.open.last_mut()?.last = Some((self.lines.len(), written.len()));
        self.lines.push(written + &shown(behind)?);
        Some(())
    }

    fn blanks(&self) -> String {
        self.indentation.repeat(self.open.len())
    }

    /// Opens a map or a list. Its first entry says which one it is.
    fn start(&mut self, written: String, behind: &'a str, below: &[&str]) -> Option<()> {
        let is_entry = |line: &&&str| {
            let line = line.trim_start_matches([' ', '\t']);
            !line.is_empty() && !line.starts_with('#')
        };
        let first = below.iter().find(is_entry)?.trim_start_matches([' ', '\t']);
        let is_list = first.starts_with('-');
        let bracket = if is_list { "[" } else { "{" };
        let without_comma = behind.strip_prefix(LAST_COMMA);
        let (last, behind) = behind_last_bracket(without_comma.unwrap_or(behind))?;
        self.lines.push(written + bracket + &shown(behind)?);
        self.open.push(Unfinished {
            is_list,
            has_last_comma: without_comma.is_some(),
            behind: last,
            last: None,
        });
        Some(())
    }

    /// Puts a comma behind the last entry of the innermost map or list.
    fn add_comma(&mut self) -> Option<()> {
        if let Some((line, at)) = self.open.last()?.last {
            self.lines.get_mut(line)?.insert(at, ',');
        }
        Some(())
    }

    /// Closes maps and lists until so many are open.
    fn close(&mut self, depth: usize) -> Option<()> {
        while self.open.len() > depth {
            if self.open.last()?.has_last_comma {
                self.add_comma()?;
            }
            let closed = self.open.pop()?;
            closed.last?;
            let written = self.blanks() + if closed.is_list { "]" } else { "}" };
            if let Some(around) = self.open.last_mut() {
                around.last = Some((self.lines.len(), written.len()));
            }
            self.lines.push(written + closed.behind);
        }
        (self.open.len() == depth).then_some(())
    }
}

/// Divides what [`BEHIND`] marks from the rest of the line.
fn behind_last_bracket(line: &str) -> Option<(&str, &str)> {
    let Some(marked) = line.strip_prefix(BEHIND) else {
        return Some(("", line));
    };
    let text = marked.trim_start_matches(|letter: char| letter.is_ascii_digit());
    let count: usize = marked.strip_suffix(text)?.parse().ok()?;
    let end = text.char_indices().nth(count).map_or(text.len(), |(at, _)| at);
    text.split_at_checked(end)
}

/// The comment behind an entry without its `#`.
fn shown(behind: &str) -> Option<String> {
    let comment = behind.trim_start_matches([' ', '\t']);
    let blanks = behind.get(..behind.len() - comment.len())?;
    match comment {
        "" => Some(blanks.to_string()),
        _ => Some(format!("{blanks}{}", comment.strip_prefix('#')?)),
    }
}

/// Puts the lines of the JSON into a message about its block. Names with a blank are in quotes, so they have no line.
pub(super) fn with_lines(message: &str, blocks: [&Block; 4]) -> String {
    replaced(message, blocks.map(|block| block.lines.as_slice()))
}

fn replaced(message: &str, [base, ours, theirs, result]: [&[usize]; 4]) -> String {
    let names = [
        ("the base", base),
        ("ours", ours),
        ("theirs", theirs),
        ("the result", result),
    ];
    let about = |text: &str| {
        names
            .iter()
            .find(|(name, _)| text.starts_with(name))
            .map(|(_, lines)| *lines)
    };
    let general = message.strip_prefix("in ").and_then(about).or_else(|| about(message));
    let mut shown = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(at) = next_lines(rest) {
        let (before, numbers) = rest.split_at_checked(at).unwrap_or((rest, ""));
        shown.push_str(before);
        let is_part = |letter: char| letter.is_ascii_digit() || letter == ',' || letter == ' ';
        let mut end = numbers.find(|letter| !is_part(letter)).unwrap_or(numbers.len());
        if let Some(last) = numbers.get(end..).and_then(|rest| rest.strip_prefix("and ")) {
            let digits = last.find(|letter: char| !letter.is_ascii_digit()).unwrap_or(last.len());
            end += if digits > 0 { "and ".len() + digits } else { 0 };
        }
        let (numbers, behind) = numbers.split_at_checked(end).unwrap_or((numbers, ""));
        let lines = behind.trim_start().strip_prefix("of ").and_then(about);
        let lines = lines.or(general).unwrap_or(result);
        shown.push_str(&with_numbers(numbers, lines));
        rest = behind;
    }
    shown + rest
}

/// The place of the next number behind the word `line` or `lines`, outside of quotes.
fn next_lines(text: &str) -> Option<usize> {
    let mut is_quoted = false;
    for (at, letter) in text.char_indices() {
        if letter == '"' {
            is_quoted = !is_quoted;
        }
        let is_start = at == 0 || text.get(..at).is_some_and(|before| before.ends_with([' ', '(']));
        if is_quoted || !is_start {
            continue;
        }
        let rest = text.get(at..)?;
        let numbers = rest.strip_prefix("lines ").or_else(|| rest.strip_prefix("line "));
        if let Some(numbers) = numbers.filter(|numbers| numbers.starts_with(|letter: char| letter.is_ascii_digit())) {
            return Some(text.len() - numbers.len());
        }
    }
    None
}

fn with_numbers(numbers: &str, lines: &[usize]) -> String {
    let word = |word: &str| {
        let digits = word.trim_end_matches(',');
        let number = digits.parse::<usize>().ok().and_then(|line| line.checked_sub(1));
        let line = number.and_then(|line| lines.get(line));
        line.map_or(word.to_string(), |line| {
            format!("{}{}", line + 1, word.strip_prefix(digits).unwrap_or_default())
        })
    };
    numbers.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const JSON: &str = r#"// head
{ // all
  "name": "x", // no, "really"
  "scripts": { /* { */
    "a:b": "c \" // no",

    // about e
    "e": { "x": [1, 2], "y": "}" }
    // the end
  },
  "list": [
    -1,
    [],
    {
      "name": "y",
      "v": null
    },
    [
      "z"
    ]
  ],
      /* far
 left */
  "end": true
}
"#;

    const BLOCK: &str = r#"#// head
--- #// all
"name": "x" #// no, "really"
"scripts": #/* { */
  "a:b": "c \" // no"

  #// about e
  "e": { "x": [1, 2], "y": "}" }
  #// the end
"list":
  - -1
  - []
  -
    "name": "y"
    "v": null
  -
    - "z"
#    /* far
#~ left */
"end": true
"#;

    #[test]
    fn json_becomes_a_block_and_the_same_json_again() {
        let block = read(JSON).unwrap();
        assert_eq!(block.text, BLOCK);
        assert_eq!(
            block.lines,
            [0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 14, 15, 17, 18, 21, 22, 23]
        );
        assert!(crate::parse(BLOCK).problems().is_empty());
        for (old, new) in [("\n", "\r\n"), ("  ", "\t"), ("  ", "    ")] {
            let json = JSON.replace("\n left", "\nleft").replace(old, new);
            let found = read(&json).unwrap();
            assert_eq!(write(&found.text, &found.indentation).unwrap().0, json);
        }
        let with_mark = format!("\u{FEFF}{}", JSON.trim_end());
        assert_eq!(read(&with_mark).unwrap().text, format!("\u{FEFF}{}", BLOCK.trim_end()));
        let with_commas =
            "[ // l\n  {\n    \"a\": 1, // c\n    \"b\": [\n      1,\n    ],\n    \"c\": [\n      1\n    ],\n  },\n]\n";
        let block = "--- #, #// l\n- #,\n  \"a\": 1 #// c\n  \"b\": #,\n    - 1\n  \"c\":\n    - 1\n";
        assert_eq!(read(with_commas).unwrap().text, block);
        let with_ends = "{ // a }\n  \"b\": {\n    \"c\": [\n      1,\n    ],// \u{e4} #}\n  }  /* , */\n} \n";
        let block = "--- #}1  #// a }\n\"b\": #, #}9  /* , */\n  \"c\": #, #}7// \u{e4} #}\n    - 1\n";
        assert_eq!(read(with_ends).unwrap().text, block);
    }

    #[test]
    fn a_refusal_names_the_line() {
        for (json, line) in [
            ("{\"a\": 1}\n", 0),
            ("{\n  // c\n\"a\": 1\n}\n", 2),
            ("{\n  /* c */ \"a\": 1\n}\n", 1),
            ("{\n  \"a\": 1,\n  \"b\":2\n}\n", 2),
            ("{\n  \"a\": 1,\n   \"b\": 2\n}\n", 2),
            ("{\n  \"a\": 1\n}\n// end\n", 3),
            ("{\n  \"a\": 1\n}\n\n", 3),
            ("{\n  \"a\": 1\n\n}\n", 2),
        ] {
            assert_eq!(read(json).unwrap_err(), line, "{json:?}");
        }
    }

    #[test]
    fn what_is_written_in_another_way_is_refused() {
        for json in [
            "",
            "{}\n",
            "1\n",
            "{\"a\": 1}\n",
            "{\n\"a\": 1\n}\n",
            "{\n  \"a\": 1\n}\n\n",
            "{\n  \"a\": 1\n}\n// end\n",
            "{\n  \"a\": 1\n",
            "{\n  \"a\": 1, \"b\": 1\n}\n",
            "{\n  \"a\": 1\n  \"b\": 1\n}\n",
            "{\n  \"a\": 1\n  , \"b\": 1\n}\n",
            "{\n  \"a\": 1 ,\n  \"b\": 1\n}\n",
            "{\n  \"a\":1\n}\n",
            "{\n  \"a\":  1\n}\n",
            "{\n  \"a\":\n    1\n}\n",
            "{\n  \"a\": {\n  }\n}\n",
            "{\n  \"a\": {\n    // none\n  }\n}\n",
            "{\n  \"a\": {\n    \"b\": 1 }\n}\n",
            "{\n  \"a\": {\n    \"b\": 1\n  } /* c */,\n  \"b\": 1\n}\n",
            "{\n  \"a\": {\n    \"b\": 1\n\n  }\n}\n",
            "{\n   \"a\": {\n    \"b\": 1\n  }\n}\n",
            "{\n  \"a\": /* c */ 1\n}\n",
            "{\n  /* c */ \"a\": 1\n}\n",
            "{\n  \"a\": 1// c\n}\n",
            "{\n  \"a\": [1, // c\n    2]\n}\n",
            "{\n  \"a\": 'x'\n}\n",
            "{\n  a: 1\n}\n",
            "{\n  \"a\": 1]\n",
            "{\r\n  \"a\": 1\n}\r\n",
            "[\n  {\n    \"a\": 1\n  }, {\n    \"a\": 1\n  }\n]\n",
        ] {
            assert!(read(json).is_err(), "{json:?}");
        }
    }

    #[test]
    fn a_message_has_the_lines_of_the_json() {
        let lines = |by: usize| -> Vec<usize> { (0..9).map(|line| line + by).collect() };
        let (b, o, t, r) = (lines(10), lines(20), lines(30), lines(40));
        for (message, shown) in [
            (
                "both sides changed a (line 3 of the base)",
                "both sides changed a (line 13 of the base)",
            ),
            (
                "changed lines 3 and 4 of the base",
                "changed lines 13 and 14 of the base",
            ),
            (
                "in ours, the key a is there twice (lines 1 and 2)",
                "in ours, the key a is there twice (lines 21 and 22)",
            ),
            ("theirs has a mistake in line 5", "theirs has a mistake in line 35"),
            (
                "the key a is there twice (lines 1, 2 and 3)",
                "the key a is there twice (lines 41, 42 and 43)",
            ),
            (
                "both sides changed \"line 3\" and x.line 3",
                "both sides changed \"line 3\" and x.line 3",
            ),
            ("line 99 of ours and 3 more", "line 99 of ours and 3 more"),
            ("a line of the base", "a line of the base"),
        ] {
            assert_eq!(replaced(message, [&b, &o, &t, &r]), shown);
        }
    }
}
