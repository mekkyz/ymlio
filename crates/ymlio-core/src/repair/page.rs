//! The lines of a broken text, described without parsing it.

use crate::lines::{count_spaces, line_end, next_line, text_start};
use crate::text::line_start;
use crate::tree::{TokenKind, Tree};

#[derive(Clone, Copy, Debug)]
pub(super) struct Line<'text> {
    /// The offset of the line.
    pub start: usize,
    /// The line without its line break.
    pub text: &'text str,
    /// The number of leading spaces.
    pub column: usize,
    /// Part of block text after `|` or `>`.
    pub is_block_text: bool,
    /// Goes on with a value that started on a line above. Also known where the parser did not come.
    pub inside: Option<Inside>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Inside {
    /// Of block text or of quotes.
    Text,
    /// Of a list or a map in brackets.
    Brackets,
}

/// `key: value` on one line.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pair<'text> {
    pub key: &'text str,
    /// The offset of the colon.
    pub colon: usize,
    /// The offset of the value, or the end of the line.
    pub value_at: usize,
    /// The value without trailing blanks, but with its comment.
    pub value: &'text str,
}

impl<'text> Line<'text> {
    /// The line without surrounding spaces.
    pub(super) fn content(&self) -> &'text str {
        self.text.trim_matches([' ', '\t'])
    }

    /// The offset of the first character that is not a space.
    pub(super) fn at(&self) -> usize {
        self.start + self.column
    }

    /// The offset of the content, which is behind `at` if there are tabs in front.
    pub(super) fn content_at(&self) -> usize {
        self.start + self.margin()
    }

    /// The offset of the text after all leading dashes.
    pub(super) fn body_at(&self) -> usize {
        self.content_at() + self.body().0 - self.column
    }

    /// The number of spaces and tabs in front.
    pub(super) fn margin(&self) -> usize {
        self.text.len() - self.text.trim_start_matches([' ', '\t']).len()
    }

    /// The width of the leading blanks if a tab is so many columns wide.
    pub(super) fn width(&self, tab: usize) -> usize {
        let blanks = self.text.bytes().take(self.margin());
        blanks.map(|byte| if byte == b'\t' { tab } else { 1 }).sum()
    }

    /// The offset after the last character that is not a blank.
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
        self.text
            .get(..self.margin())
            .is_some_and(|margin| margin.contains('\t'))
    }

    /// The column after all leading dashes, and the text from there.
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

    /// The key and the value, also after a dash.
    pub(super) fn pair(&self) -> Option<Pair<'text>> {
        let (_, body) = self.body();
        let length = key_length(body)?;
        let key = body.get(..length)?;
        let behind = body.get(length + 1..)?;
        let value = behind.trim_start_matches([' ', '\t']);
        let colon = self.body_at() + length;
        Some(Pair {
            key,
            colon,
            value_at: colon + 1 + behind.len() - value.len(),
            value,
        })
    }

    /// The offset and text of the value after a key or a dash, without tag and anchor.
    pub(super) fn value(&self) -> Option<(usize, &'text str)> {
        self.whole_value().map(without_properties)
    }

    /// What can go on below: the value of any key, or a value on its own line.
    fn last_value(&self) -> &'text str {
        let value = self.pair().map_or(self.body().1, |pair| pair.value);
        without_properties((0, value)).1
    }

    /// Like [`Line::value`], but with tag and anchor.
    pub(super) fn whole_value(&self) -> Option<(usize, &'text str)> {
        let (_, body) = self.body();
        match self.pair() {
            Some(pair) if !pair.key.contains(['"', '{', '(', '=']) || is_quoted(pair.key) => {
                (!pair.value.is_empty()).then_some((pair.value_at, pair.value))
            }
            None if !self.is_item() => None,
            // such as `- A={"b": 1}`, where the colon belongs to the text
            _ => (!body.is_empty()).then_some((self.body_at(), body)),
        }
    }

    /// The key is quoted or a single word.
    pub(super) fn is_like_key(&self) -> bool {
        self.pair().is_some_and(|pair| is_word(pair.key) || is_quoted(pair.key))
    }
}

fn without_properties((mut at, mut value): (usize, &str)) -> (usize, &str) {
    while value.starts_with(['!', '&'])
        && let Some((before, behind)) = value.split_once(' ')
        && before.len() > 1
        && !behind.trim_start().is_empty()
    {
        at += value.len() - behind.trim_start().len();
        value = behind.trim_start();
    }
    (at, value)
}

/// Needs a colon followed by a space or the end of the line.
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

/// The offset of the quote that closes the first one.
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

/// `image`, `my-key.x` and `/users/{name}`, but nothing with spaces, quotes or enclosing brackets.
pub(super) fn is_word(text: &str) -> bool {
    let is_allowed = |character: char| character.is_alphanumeric() || "_-./$<{}>@\\+:~".contains(character);
    !text.is_empty() && text.chars().all(is_allowed)
}

pub(super) fn is_quoted(text: &str) -> bool {
    text.len() > 1 && closing_quote(text) == Some(text.len() - 1)
}

/// `|`, `>-` or `|2`, also with a comment.
fn is_block_header(value: &str) -> bool {
    let marks = before_comment(value).strip_prefix(['|', '>']);
    marks.is_some_and(|marks| marks.chars().all(|mark| matches!(mark, '+' | '-' | '1'..='9')))
}

/// True for a block text and for brackets or quotes that are still open.
pub(super) fn goes_on_below(value: &str) -> bool {
    let is_open = value.starts_with(['"', '\'', '[', '{']) && Open::default().end_in(value).is_none();
    is_open || is_block_header(value)
}

/// The brackets and the quote that are open at the end of a line.
#[derive(Default)]
pub(super) struct Open {
    brackets: usize,
    quote: Option<char>,
}

impl Open {
    /// The offset behind the letter that closes all of them.
    pub(super) fn end_in(&mut self, line: &str) -> Option<usize> {
        let mut letters = line.char_indices().peekable();
        // a quote inside of a word is a letter
        let mut can_open = true;
        while let Some((at, letter)) = letters.next() {
            match self.quote {
                Some('"') if letter == '\\' => {
                    letters.next();
                }
                Some('\'') if letter == '\'' && letters.next_if(|(_, next)| *next == '\'').is_some() => {}
                Some(quote) if letter == quote => self.quote = None,
                Some(_) => {}
                None => match letter {
                    '#' if can_open => return None,
                    '"' | '\'' if can_open => self.quote = Some(letter),
                    '[' | '{' => self.brackets += 1,
                    ']' | '}' => self.brackets = self.brackets.saturating_sub(1),
                    _ => {}
                },
            }
            if self.brackets == 0 && self.quote.is_none() {
                return Some(at + letter.len_utf8());
            }
            can_open = matches!(letter, ' ' | '[' | '{' | ',' | ':');
        }
        None
    }
}

/// Cuts off a comment. Ignores quotes, because they may be wrong.
pub(super) fn before_comment(value: &str) -> &str {
    value.split(" #").next().unwrap_or(value).trim_end_matches([' ', '\t'])
}

pub(super) struct Page<'text> {
    pub text: &'text str,
    pub lines: Vec<Line<'text>>,
    /// The lines that are neither blank nor a comment, counted from 0.
    pub solid: Vec<usize>,
    /// The most common indentation step.
    pub step: usize,
}

impl<'text> Page<'text> {
    pub(super) fn new(tree: &Tree<'text>) -> Page<'text> {
        Page::of(tree, tree.text())
    }

    /// Only the first lines, as if the text ended there.
    pub(super) fn start(tree: &Tree<'text>, most: usize) -> Page<'text> {
        let text = tree.text();
        let mut end = text_start(text);
        for _ in 0..most {
            end = next_line(text, end);
        }
        Page::of(tree, text.get(..end).unwrap_or(text))
    }

    fn of(tree: &Tree<'text>, text: &'text str) -> Page<'text> {
        let mut lines = Vec::new();
        let mut at = text_start(text);
        while at < text.len() {
            let line = text.get(at..line_end(text, at)).unwrap_or_default();
            lines.push(Line {
                start: at,
                text: line,
                column: count_spaces(line, 0),
                is_block_text: false,
                inside: None,
            });
            at = next_line(text, at);
        }
        let mut page = Page {
            text,
            lines,
            solid: Vec::new(),
            step: 2,
        };
        let tokens = tree.tokens().iter();
        let here = tokens.take_while(|token| (token.span.start as usize) < text.len());
        for token in here.filter(|token| token.kind == TokenKind::BlockText) {
            let (start, end) = (token.span.start as usize, token.span.end as usize);
            let (first, last) = (page.line_of(start), page.line_of(end));
            let is_last_inside = end > text.len() || line_start(text, end) < end;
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
        page.mark_inside();
        page
    }

    fn mark_inside(&mut self) {
        // each value that is never closed is looked for down to the end
        let mut budget = 4 * self.text.len();
        let mut number = 0;
        while let Some(line) = self.line(number) {
            number += 1;
            if line.is_comment() {
                continue;
            }
            let value = line.last_value();
            let end = self.end_of_value(number, &line, value, &mut budget).unwrap_or(number);
            let is_in_brackets = value.starts_with(['[', '{']);
            let inside = if is_in_brackets { Inside::Brackets } else { Inside::Text };
            for line in self.lines.get_mut(number..end).unwrap_or_default() {
                line.inside = Some(inside);
            }
            number = end;
        }
    }

    /// The first line behind a value that goes on from the line `next`. `None` if it ends on its own line or never.
    fn end_of_value(&self, next: usize, line: &Line, value: &str, budget: &mut usize) -> Option<usize> {
        let below = self.lines.get(next..).unwrap_or_default();
        if is_block_header(value) {
            // the text has to be deeper than its key or its dash
            let (column, _) = line.body();
            let before = line
                .text
                .get(..line.margin() + column - line.column)
                .unwrap_or_default();
            let column = if line.pair().is_some() {
                column
            } else {
                before.rfind('-').unwrap_or(0)
            };
            let count = below
                .iter()
                .take_while(|below| below.is_blank() || below.column > column);
            return Some(next + count.count());
        }
        let quote = value.chars().next().filter(|first| matches!(first, '"' | '\''));
        let mut open = Open::default();
        if !value.starts_with(['"', '\'', '[', '{']) || open.end_in(value).is_some() {
            return None;
        }
        let mut is_deeper = true;
        for (count, below) in below.iter().enumerate() {
            *budget = budget.checked_sub(below.text.len() + 1)?;
            let content = below.content();
            if !below.is_blank() && below.column <= line.column {
                is_deeper = false;
            }
            if !is_deeper && quote.is_none() && !content.starts_with([']', '}']) {
                return None;
            }
            if open.end_in(content).is_some() {
                // in the column of the key, it can also be the first quote of another value
                let is_last = |quote| content.ends_with(quote) || before_comment(content).ends_with(quote);
                let is_end = |quote| is_last(quote) && content.matches(quote).count() % 2 == 1;
                return (is_deeper || quote.is_none_or(is_end)).then_some(next + count + 1);
            }
        }
        None
    }

    pub(super) fn line(&self, number: usize) -> Option<Line<'text>> {
        self.lines.get(number).copied()
    }

    /// Lines count from 0.
    pub(super) fn line_of(&self, at: usize) -> usize {
        self.lines.partition_point(|line| line.start <= at).saturating_sub(1)
    }

    /// The solid lines before a line, the closest one first.
    pub(super) fn before(&self, number: usize) -> impl Iterator<Item = usize> + '_ {
        let end = self.solid.partition_point(|solid| *solid < number);
        self.solid.get(..end).unwrap_or_default().iter().rev().copied()
    }

    /// The solid lines after a line, the closest one first.
    pub(super) fn behind(&self, number: usize) -> impl Iterator<Item = usize> + '_ {
        let start = self.solid.partition_point(|solid| *solid <= number);
        self.solid.get(start..).unwrap_or_default().iter().copied()
    }

    fn column_of(&self, number: usize) -> usize {
        self.line(number).map_or(0, |line| line.column)
    }

    /// The last line of everything nested below this one. A list may start in the column of its key.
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

    /// The last line that is not further left than this one. For a key it stops at the next item in its column.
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
    fn places_count_the_tabs_in_front() {
        let tree = parse("  \t\t- port: @80\n");
        let line = Page::new(&tree).line(0).unwrap();
        assert_eq!((line.column, line.at()), (2, 2));
        assert_eq!((line.content_at(), line.body_at()), (4, 6));
        assert_eq!(line.pair().map(|pair| (pair.colon, pair.value_at)), Some((10, 12)));
        assert_eq!(line.value(), Some((12, "@80")));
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
    fn lines_inside_of_a_value_are_known() {
        for (text, expected) in [
            ("@\na: |\n  x\n\n  y\nb: 1\n", "..###."),
            ("@\n- - a: >-\n    b: 1\n", "..."),
            ("@\n- |\n x\n- 1\n", "..#."),
            ("@\n- - |\n    x\n  - 1\n", "..#."),
            ("@\na(1): &b |2-\n  x\nb:\n  {c: 1,\n   d: 2}\n", "..#..#"),
            ("@\n- - a: |\n     x\n    b: 1\n", "..#."),
            ("@\na: {b: 1,\n  c: \"}\", # }\n  d: 1\n}\ne: 1\n", "..###."),
            ("@\na: \"x\n  \\\" y\n  z\"\nb: 1\n", "..##."),
            ("@\na: [it's,\n  x]\nb: 'it''s\n  x'\nc: 1\n", "..#.#."),
            ("@\na:\n  b: \"x\n  c: d\" # e\n  f: 1\n", "...#."),
            ("@\na:\n  b: \"x\n  c: #d\"\n  f: 1\n", "...#."),
            // never closed
            ("@\na: [b,\nc: d]\n", "..."),
            ("@\na: \"x\n  b: 1\n", "..."),
            ("@\na: \"x\nb: 1\nc: \"y\"\nd: 2\"x\n", "....."),
            ("@\na: |x\n  b: 1\n", "..."),
        ] {
            let tree = parse(text);
            let page = Page::new(&tree);
            let inside = page
                .lines
                .iter()
                .map(|line| if line.inside.is_some() { '#' } else { '.' });
            assert_eq!(inside.collect::<String>(), expected, "{text:?}");
        }
    }

    #[test]
    fn values_that_are_never_closed_are_found_quickly() {
        let start = std::time::Instant::now();
        let lines = |count: usize, line: &dyn Fn(usize) -> String| (0..count).map(line).collect::<String>();
        let braces = lines(50_000, &|number| format!(" }}, k{number}: {{a: 1\n"));
        let deeper = lines(2_000, &|number| format!("{}k: [\n", " ".repeat(number)));
        for text in [braces, deeper] {
            Page::new(&parse(&format!("x: @a\nr:\n k0: {{a: 1\n{text}")));
        }
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    }

    #[test]
    fn block_text_is_known() {
        let tree = parse("a: |\n  x\n  y\nb: 1\n");
        let page = Page::new(&tree);
        let inside: Vec<bool> = page.lines.iter().map(|line| line.is_block_text).collect();
        assert_eq!(inside, [false, true, true, false]);
    }
}
