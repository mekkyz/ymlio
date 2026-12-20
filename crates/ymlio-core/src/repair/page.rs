//! The lines of a broken text as a person sees them, without asking what they mean for YAML.

use crate::lines::{line_end, next_line};
use crate::text::line_start;
use crate::tree::{TokenKind, Tree};

/// One line of a text.
#[derive(Clone, Copy, Debug)]
pub(super) struct Line<'text> {
    /// Its first byte.
    pub start: usize,
    /// The line without its line break.
    pub text: &'text str,
    /// The number of spaces before its first other character.
    pub column: usize,
    /// It belongs to a block of text below `|` or `>`.
    pub is_block_text: bool,
}

/// `key: value` on one line.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pair<'text> {
    pub key: &'text str,
    /// The place of the colon.
    pub colon: usize,
    /// The place of the value, or the end of the line.
    pub value_at: usize,
    /// The value without blanks at its end, but with a comment behind it.
    pub value: &'text str,
}

impl<'text> Line<'text> {
    /// The line without the spaces around it.
    pub(super) fn content(&self) -> &'text str {
        self.text.trim_matches([' ', '\t'])
    }

    /// The place of the first character that is no space.
    pub(super) fn at(&self) -> usize {
        self.start + self.column
    }

    /// The place behind the last character that is no blank.
    pub(super) fn end(&self) -> usize {
        self.start + self.text.trim_end_matches([' ', '\t']).len()
    }

    pub(super) fn is_blank(&self) -> bool {
        self.content().is_empty()
    }

    pub(super) fn is_comment(&self) -> bool {
        self.content().starts_with('#')
    }

    pub(super) fn is_item(&self) -> bool {
        let content = self.content();
        content == "-" || content.starts_with("- ")
    }

    pub(super) fn has_tab(&self) -> bool {
        let margin = self.text.len() - self.text.trim_start_matches([' ', '\t']).len();
        self.text.get(..margin).is_some_and(|margin| margin.contains('\t'))
    }

    /// The column behind all dashes at the start, and the text from there on.
    pub(super) fn body(&self) -> (usize, &'text str) {
        let mut column = self.column;
        let mut rest = self.content();
        while let Some(behind) = rest.strip_prefix("- ") {
            let body = behind.trim_start_matches(' ');
            column += rest.len() - body.len();
            rest = body;
        }
        (column, rest)
    }

    /// The key and the value, also behind a dash.
    pub(super) fn pair(&self) -> Option<Pair<'text>> {
        let (column, body) = self.body();
        let length = key_length(body)?;
        let key = body.get(..length)?;
        let behind = body.get(length + 1..)?;
        let value = behind.trim_start_matches([' ', '\t']);
        let colon = self.start + column + length;
        Some(Pair {
            key,
            colon,
            value_at: colon + 1 + behind.len() - value.len(),
            value,
        })
    }

    /// The value behind a key or a dash, with its place. A tag or an anchor before it is left out.
    pub(super) fn value(&self) -> Option<(usize, &'text str)> {
        let (mut at, mut value) = self.whole_value()?;
        while value.starts_with(['!', '&'])
            && let Some((before, behind)) = value.split_once(' ')
            && before.len() > 1
            && !behind.trim_start().is_empty()
        {
            at += value.len() - behind.trim_start().len();
            value = behind.trim_start();
        }
        Some((at, value))
    }

    /// The value with its tag and its anchor.
    pub(super) fn whole_value(&self) -> Option<(usize, &'text str)> {
        let (column, body) = self.body();
        match self.pair() {
            Some(pair) if !pair.key.contains(['"', '{', '(', '=']) || is_quoted(pair.key) => {
                (!pair.value.is_empty()).then_some((pair.value_at, pair.value))
            }
            None if !self.is_item() => None,
            // such as `- A={"b": 1}`, where the colon belongs to the text
            _ => (!body.is_empty()).then_some((self.start + column, body)),
        }
    }

    /// A key that looks like one: in quotes, or a single word.
    pub(super) fn is_like_key(&self) -> bool {
        self.pair().is_some_and(|pair| is_word(pair.key) || is_quoted(pair.key))
    }
}

/// The length of the key at the start of a text, if a colon and a space or the end of the line follow.
fn key_length(text: &str) -> Option<usize> {
    let first = text.chars().next()?;
    if matches!(first, '"' | '\'') {
        let end = closing_quote(text)? + 1;
        let behind = text.get(end..)?.strip_prefix(':')?;
        return (behind.is_empty() || behind.starts_with([' ', '\t'])).then_some(end);
    }
    if matches!(first, '#' | '{' | '[' | '|' | '>' | '%' | '@' | '`' | ',') {
        return None;
    }
    let colon = text
        .match_indices(':')
        .find(|(at, _)| matches!(text.as_bytes().get(at + 1), None | Some(b' ' | b'\t')))?
        .0;
    (colon > 0 && !text.get(..colon)?.contains(" #")).then_some(colon)
}

/// The place of the quote that closes the one at the start.
pub(super) fn closing_quote(text: &str) -> Option<usize> {
    let quote = text.chars().next().filter(|first| matches!(first, '"' | '\''))?;
    let mut characters = text.char_indices().skip(1).peekable();
    while let Some((at, character)) = characters.next() {
        if character == '\\' && quote == '"' {
            characters.next();
        } else if character == quote {
            if quote == '\'' && characters.peek().is_some_and(|(_, next)| *next == '\'') {
                characters.next();
            } else {
                return Some(at);
            }
        }
    }
    None
}

/// `image`, `my-key.x` and `/users/{name}`, but no text with spaces, quotes or brackets around it.
pub(super) fn is_word(text: &str) -> bool {
    let is_allowed = |character: char| character.is_alphanumeric() || "_-./$<{}>@\\+:~".contains(character);
    !text.is_empty() && text.chars().all(is_allowed)
}

pub(super) fn is_quoted(text: &str) -> bool {
    text.len() > 1 && closing_quote(text) == Some(text.len() - 1)
}

/// The place where a comment starts, or the end. Quotes are not asked, because they may be wrong.
pub(super) fn before_comment(value: &str) -> &str {
    value.split(" #").next().unwrap_or(value).trim_end_matches([' ', '\t'])
}

/// All lines of a text.
pub(super) struct Page<'text> {
    pub text: &'text str,
    pub lines: Vec<Line<'text>>,
    /// The numbers of the lines that are neither empty nor a comment, the first line is 0.
    pub solid: Vec<usize>,
    /// By how many spaces most lines are deeper than the one above them.
    pub step: usize,
}

impl<'text> Page<'text> {
    pub(super) fn new(tree: &Tree<'text>) -> Page<'text> {
        let text = tree.text();
        let mut lines = Vec::new();
        let mut at = crate::lines::text_start(text);
        while at < text.len() {
            let line = text.get(at..line_end(text, at)).unwrap_or_default();
            lines.push(Line {
                start: at,
                text: line,
                column: crate::lines::count_spaces(line, 0),
                is_block_text: false,
            });
            at = next_line(text, at);
        }
        let mut page = Page {
            text,
            lines,
            solid: Vec::new(),
            step: 2,
        };
        for token in tree.tokens().iter().filter(|token| token.kind == TokenKind::BlockText) {
            let (first, last) = (
                page.line_of(token.span.start as usize),
                page.line_of(token.span.end as usize),
            );
            let is_last_inside = line_start(text, token.span.end as usize) < token.span.end as usize;
            let end = last + usize::from(is_last_inside);
            for line in page.lines.get_mut(first..end).unwrap_or_default() {
                line.is_block_text = true;
            }
        }
        let is_solid = |line: &Line| !line.is_blank() && !line.is_comment();
        page.solid = (0..page.lines.len())
            .filter(|number| page.line(*number).is_some_and(|line| is_solid(&line)))
            .collect();
        page.step = page.usual_step();
        page
    }

    pub(super) fn line(&self, number: usize) -> Option<Line<'text>> {
        self.lines.get(number).copied()
    }

    /// The number of the line around a place, the first one is 0.
    pub(super) fn line_of(&self, at: usize) -> usize {
        self.lines.partition_point(|line| line.start <= at).saturating_sub(1)
    }

    /// The numbers of the solid lines before a line, the closest one first.
    pub(super) fn before(&self, number: usize) -> impl Iterator<Item = usize> + '_ {
        let end = self.solid.partition_point(|solid| *solid < number);
        self.solid.get(..end).unwrap_or_default().iter().rev().copied()
    }

    /// The numbers of the solid lines behind a line, the closest one first.
    pub(super) fn behind(&self, number: usize) -> impl Iterator<Item = usize> + '_ {
        let start = self.solid.partition_point(|solid| *solid <= number);
        self.solid.get(start..).unwrap_or_default().iter().copied()
    }

    fn column_of(&self, number: usize) -> usize {
        self.line(number).map_or(0, |line| line.column)
    }

    /// The last line of the lines below that are deeper than this one. A list may start in the column of its key.
    pub(super) fn end_of_deeper(&self, number: usize) -> usize {
        let Some(line) = self.line(number) else { return number };
        let opens = !line.is_item() && line.content().ends_with(':');
        let mut may_be_list = opens;
        let mut last = number;
        for below in self.behind(number) {
            let Some(other) = self.line(below) else { break };
            let is_list = may_be_list && other.column == line.column && other.is_item();
            if other.column <= line.column && !is_list {
                break;
            }
            may_be_list &= is_list || other.column > line.column;
            last = below;
        }
        last
    }

    /// The last line of the lines below that are not further left than this one. If the line is no item, the next item
    /// in its column is not taken.
    pub(super) fn end_of_group(&self, number: usize) -> usize {
        let Some(line) = self.line(number) else { return number };
        let mut last = number;
        for below in self.behind(number) {
            let Some(other) = self.line(below) else { break };
            let is_next_item = other.column == line.column && other.is_item() && !line.is_item();
            if other.column < line.column || is_next_item && !self.is_list_of_key_above(below) {
                break;
            }
            last = below;
        }
        last
    }

    /// An item right below a key without a value, in the same column.
    pub(super) fn is_list_of_key_above(&self, number: usize) -> bool {
        let column = self.column_of(number);
        let mut above = self.before(number).filter_map(|above| self.line(above));
        above
            .find(|above| above.column <= column && !(above.column == column && above.is_item()))
            .is_some_and(|above| above.column == column && above.content().ends_with(':'))
    }

    fn usual_step(&self) -> usize {
        const MOST_LINES: usize = 2000;
        let mut counts = [0_usize; 9];
        let columns = self
            .solid
            .iter()
            .take(MOST_LINES)
            .filter_map(|number| self.line(*number));
        let columns: Vec<usize> = columns
            .filter(|line| !line.is_block_text)
            .map(|line| line.column)
            .collect();
        for pair in columns.windows(2) {
            if let [above, below] = pair
                && let Some(count) = below.checked_sub(*above).and_then(|step| counts.get_mut(step))
            {
                *count += 1;
            }
        }
        let best = (1..counts.len()).max_by_key(|step| (counts.get(*step).copied(), std::cmp::Reverse(*step)));
        best.filter(|step| counts.get(*step).is_some_and(|count| *count > 0))
            .unwrap_or(2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    #[test]
    fn a_line_knows_its_key_and_its_value() {
        let shown = |text: &str| {
            let tree = parse(text);
            let line = Page::new(&tree).line(0).unwrap();
            let pair = line.pair().map(|pair| (pair.key.to_string(), pair.value.to_string()));
            (line.body().0, pair, line.value().map(|(at, _)| at))
        };
        let pair = |key: &str, value: &str| Some((key.to_string(), value.to_string()));
        assert_eq!(shown("  - - port:  80  \n"), (6, pair("port", "80"), Some(13)));
        assert_eq!(shown("\"a: b\": \"c\"\n"), (0, pair("\"a: b\"", "\"c\""), Some(8)));
        assert_eq!(shown("- run it\n"), (2, None, Some(2)));
        assert_eq!(shown("web:\n"), (0, pair("web", ""), None));
        assert_eq!(shown("http://x\n"), (0, None, None));
    }

    #[test]
    fn closing_quotes_know_both_kinds() {
        assert_eq!(closing_quote("'it''s' x"), Some(6));
        assert_eq!(closing_quote("\"a \\\" b\" x"), Some(7));
        assert_eq!(closing_quote("\"a"), None);
        assert_eq!(closing_quote("a\""), None);
    }

    #[test]
    fn groups_of_lines_end_where_people_see_their_end() {
        let text = "a:\n- b: 1\n  c: 2\n- d: 3\n\n  # why\n  e: 4\nf: 5\n";
        let tree = parse(text);
        let page = Page::new(&tree);
        assert_eq!((page.end_of_deeper(0), page.end_of_group(0)), (6, 7));
        assert_eq!((page.end_of_deeper(1), page.end_of_group(1)), (2, 7));
        assert_eq!((page.end_of_deeper(2), page.end_of_group(2)), (2, 2));
        assert_eq!(page.step, 2);
    }

    #[test]
    fn block_text_is_known() {
        let tree = parse("a: |\n  x\n  y\nb: 1\n");
        let page = Page::new(&tree);
        let inside: Vec<bool> = page.lines.iter().map(|line| line.is_block_text).collect();
        assert_eq!(inside, [false, true, true, false]);
    }
}
