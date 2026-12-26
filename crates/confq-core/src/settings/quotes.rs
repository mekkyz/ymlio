//! Which quotes in a `.env` file are probably closed by the wrong one.
//!
//! If a quote is missing, the next one closes the value in place of opening another, and so does every second one below.
//! So the file is followed in two ways, as it is and with an end of the value above one of the names in it. The way that
//! comes first to something that a right file never has is the wrong one.

use super::bash::{open_at_the_end, open_quotes};
use super::{Entry, Reading, is_base64, is_start_of_value, name_in_line, split_name};
use crate::lines::{line_end, next_line, slice, text_start};
use crate::problem::Problem;
use crate::text::Span;
use std::collections::HashSet;
use std::iter::successors;

/// A file as if every quote that is probably missing stood at the end of its line.
pub(super) struct SecondReading<'text> {
    pub(super) entries: Vec<Entry<'text>>,
    /// The lines in which no program finds a name.
    pub(super) useless: Vec<Span>,
    pub(super) open: Vec<OpenQuote>,
}

/// A quote that is probably closed by one that belongs to something else.
pub(super) struct OpenQuote {
    /// Where its line starts.
    line: u32,
    pub(super) quote: Span,
    /// The one that closes it.
    pub(super) end: Span,
    /// False if bash finds an end for every quote, or if another one can be the open one too.
    pub(super) is_sure: bool,
}

/// `None` if no value is in doubt.
pub(super) fn read_again<'text>(first: &Reading<'text>) -> Option<SecondReading<'text>> {
    let text = first.text;
    let has_names = |entry: &&Entry| entry.names_below(text).next().is_some();
    let mut long = first.entries.iter().filter(has_names).peekable();
    long.peek()?;
    let ways = Ways::new(text);
    if !long.any(|entry| ways.better_end(entry).is_some()) {
        return None;
    }
    let content = slice(text, text_start(text), text.len());
    let is_missing = open_quotes(content, [content.len()]) == [true];
    let mut second = Reading::new(text, first.has_passwords);
    let mut open = Vec::new();
    let mut at = text_start(text);
    while at < text.len() {
        let count = second.entries.len();
        let next = second.env_line(at).ok();
        let entry = second.entries.get(count);
        let better_end = entry.and_then(|entry| ways.better_end(entry));
        if let Some(next) = next.filter(|_| better_end.is_none()) {
            at = next;
            continue;
        }
        // a quote without a second one has a message of its own
        if let Some((entry, name)) = entry.zip(better_end) {
            let others = ways.others(first, entry, name);
            let is_sure = is_missing && others.is_empty() && ways.is_wrong_before(entry, name);
            open.extend(OpenQuote::of(entry, is_sure));
            let others = others.iter().filter_map(|start| entry_at(&first.entries, *start));
            open.extend(others.filter_map(|other| OpenQuote::of(other, false)));
        }
        second.entries.truncate(count);
        let (stop, next) = (line_end(text, at), next_line(text, at));
        let (key, behind) = split_name(slice(text, at, stop));
        let key = Span::new(stop - behind.len() - key.len(), stop - behind.len());
        let quote = stop - behind.trim_start_matches(['=', ' ', '\t']).len();
        second.push(key, Some(Span::new(quote, stop)), None, Span::new(at, next), None);
        at = next;
    }
    Some(SecondReading {
        entries: second.entries,
        useless: second.useless,
        open,
    })
}

impl OpenQuote {
    fn of(entry: &Entry, is_sure: bool) -> Option<OpenQuote> {
        let value = entry.value?;
        let quote_at = |at| Span::new(at, at + 1);
        Some(OpenQuote {
            line: entry.span.start,
            quote: quote_at((value.start as usize).saturating_sub(1)),
            end: quote_at(value.end as usize),
            is_sure,
        })
    }
}

impl SecondReading<'_> {
    /// True if an entry of the first reading is the same one here.
    pub(super) fn has(&self, entry: &Entry) -> bool {
        entry_at(&self.entries, entry.span.start).is_some_and(|other| other.span == entry.span)
    }

    /// True if at least its name is the same one here.
    pub(super) fn has_name_of(&self, entry: &Entry) -> bool {
        entry_at(&self.entries, entry.span.start).is_some()
    }

    /// Says why an entry is not the same in both readings, and what helps.
    pub(super) fn problem(&self, first: &Reading, entry: &Entry, code: &'static str, what: &str) -> Problem {
        let mut above = self.open.iter().rev().filter(|open| open.line <= entry.span.start);
        // the other ones only look wrong because of it
        let open = above.find(|open| entry_at(&first.entries, open.line).is_some());
        let place = |span: fn(&OpenQuote) -> Span| first.place(open.map_or(entry.span, span));
        let (quote, last) = (place(|open| open.quote), place(|open| open.end).line);
        let line = quote.line;
        let (reason, hint) = if open.is_some_and(|open| open.is_sure) {
            let reason = format!("the quote on line {line} is closed only on line {last}, probably by the wrong one");
            (reason, format!("close the quote on line {line} first"))
        } else {
            let reason = format!("it is not clear if the value on line {line} really goes on to line {last}");
            (
                reason,
                format!("check the quotes on line {line} and on line {last} first"),
            )
        };
        Problem::new(code, format!("{what}{reason}"), hint).at(quote)
    }
}

fn entry_at<'reading, 'text>(entries: &'reading [Entry<'text>], start: u32) -> Option<&'reading Entry<'text>> {
    let found = entries.binary_search_by_key(&start, |entry| entry.span.start).ok();
    found.and_then(|number| entries.get(number))
}

/// One step from the start of a line on, if no quote is open there. Lines are counted from 0.
#[derive(Clone, Copy)]
struct Step {
    next: usize,
    /// `5"` or `it's` outside of a value in quotes, which a right file can have too.
    has_lone_quote: bool,
    /// The same, but not `'x'"`, which has two ends. The other one is of a value further up.
    can_be_open: bool,
    /// A value over several lines that ends where no right file ends one.
    is_wrong_value: bool,
    /// A value that ends with `NAME=`, and a word alone below it.
    has_word_below: bool,
    /// The first line on the whole way down with something that a right file never has.
    wrong: usize,
}

impl Step {
    fn to(next: usize) -> Step {
        Step {
            next,
            has_lone_quote: false,
            can_be_open: false,
            is_wrong_value: false,
            has_word_below: false,
            wrong: NEVER,
        }
    }
}

const NEVER: usize = usize::MAX;

struct Ways<'text> {
    text: &'text str,
    starts: Vec<usize>,
    steps: Vec<Step>,
}

impl<'text> Ways<'text> {
    fn new(text: &'text str) -> Ways<'text> {
        let starts = successors(Some(text_start(text)), |at| Some(next_line(text, *at)));
        let starts: Vec<usize> = starts.take_while(|at| *at < text.len()).collect();
        let mut ways = Ways {
            text,
            steps: Vec::new(),
            starts,
        };
        ways.steps = vec![Step::to(0); ways.starts.len()];
        for number in (0..ways.starts.len()).rev() {
            let mut step = ways.read(number);
            step.wrong = step.wrong.min(ways.step(step.next).wrong);
            if let Some(place) = ways.steps.get_mut(number) {
                *place = step;
            }
        }
        ways
    }

    fn start(&self, number: usize) -> usize {
        self.starts.get(number).copied().unwrap_or(self.text.len())
    }

    fn line(&self, number: usize) -> &'text str {
        slice(self.text, self.start(number), line_end(self.text, self.start(number)))
    }

    /// The first line that starts at a place or behind it.
    fn number(&self, place: usize) -> usize {
        self.starts.partition_point(|start| *start < place)
    }

    /// Nothing is wrong at the end of the file.
    fn step(&self, number: usize) -> Step {
        self.steps.get(number).copied().unwrap_or(Step::to(number))
    }

    /// Looks only at this line and at the end of a value that starts there.
    fn read(&self, number: usize) -> Step {
        let line = self.line(number);
        let mut reading = Reading::new(self.text, false);
        let Ok(next) = reading.env_line(self.start(number)) else {
            let wrong = self.starts.len();
            return Step {
                wrong,
                ..Step::to(wrong)
            };
        };
        let step = Step::to(self.number(next));
        let entry = reading.entries.first();
        let Some((value, quote)) = entry.and_then(|entry| entry.value.zip(entry.quote)) else {
            let lone = lone_quote(line);
            let has_two_ends = [r#""'"#, r#"'""#].iter().any(|ends| line.trim_end().ends_with(ends));
            let is_usual = !has_no_name(line) || lone.unwrap_or(!line.trim_start().starts_with(['"', '\'']));
            return Step {
                has_lone_quote: lone.is_some(),
                can_be_open: lone.is_some() && !has_two_ends,
                wrong: if is_usual { NEVER } else { number },
                ..step
            };
        };
        let (end, last) = (value.end as usize, step.next.saturating_sub(1));
        let behind = slice(self.text, end + 1, line_end(self.text, end + 1));
        let has_lone_quote = open_at_the_end(behind, quote).is_some();
        if last == number {
            return Step { has_lone_quote, ..step };
        }
        let ends_with_name = entry.is_some_and(|entry| entry.ends_with_name(self.text));
        let is_usual = is_over(behind) || behind.trim_start().starts_with(';');
        if !is_usual || has_lone_quote || ends_with_name && behind.starts_with('#') {
            return Step {
                wrong: last,
                is_wrong_value: true,
                ..step
            };
        }
        if !ends_with_name {
            let has_lone_quote = self.is_commented_out(last, end, quote);
            return Step {
                has_lone_quote,
                can_be_open: has_lone_quote,
                ..step
            };
        }
        // C=" # y"
        let has_lone_quote = behind.split_once(quote).is_some_and(|(_, rest)| is_over(rest));
        Step {
            has_lone_quote,
            can_be_open: has_lone_quote,
            has_word_below: is_word(self.line(step.next)),
            wrong: self.text_below(step.next).unwrap_or(NEVER),
            ..step
        }
    }

    /// True if a value ends in a line such as `# C="`, and a comment below it has the second quote.
    fn is_commented_out(&self, last: usize, end: usize, quote: char) -> bool {
        let line = slice(self.text, self.start(last), end).trim_start();
        let lines = (last + 1..self.starts.len()).map(|number| self.line(number).trim_start());
        let mut comments = lines.take_while(|line| line.starts_with('#'));
        line.starts_with('#') && is_start_of_value(line) && comments.any(|line| line.matches(quote).count() == 1)
    }

    /// The first line from here on that belongs to a longer text, such as a private key, if only words stand above it.
    fn text_below(&self, number: usize) -> Option<usize> {
        let mut lines = (number..self.starts.len()).map(|number| (number, self.line(number)));
        let (number, line) = lines.find(|(_, line)| !is_word(line) || is_text(line))?;
        is_text(line).then_some(number)
    }

    /// The line of a name in this value, if the file is right for longer as soon as the value ends above it.
    fn better_end(&self, entry: &Entry) -> Option<usize> {
        let value = self.number(entry.span.start as usize);
        let mut names = entry.names_below(self.text).map(|at| self.number(at));
        let mut known = HashSet::new();
        names.find(|name| {
            let (first, second) = (self.step(value).wrong, self.step(*name).wrong);
            first < second
                || first == second && self.has_until_both_meet(value, *name, &mut known, |step| step.has_lone_quote)
        })
    }

    /// True if something is wrong below this value first. False if only a quote such as the one in `SIZE=5"` makes it unclear.
    fn is_wrong_before(&self, entry: &Entry, name: usize) -> bool {
        let value = self.number(entry.span.start as usize);
        self.step(value).wrong < self.step(name).wrong
            || !self.has_until_both_meet(value, name, &mut HashSet::new(), |step| step.can_be_open)
    }

    /// True if the way from the value on has such a step, and nothing is wrong until both ways are at the same line.
    /// The lines that are known already lead to the same place.
    fn has_until_both_meet(
        &self,
        value: usize,
        name: usize,
        known: &mut HashSet<usize>,
        is_wanted: fn(Step) -> bool,
    ) -> bool {
        let (mut first, mut second, mut has_wanted) = (value, name, false);
        while first != second {
            if first < second {
                has_wanted |= is_wanted(self.step(first));
                first = self.step(first).next;
            } else if known.insert(second) {
                second = self.step(second).next;
            } else {
                return false;
            }
        }
        has_wanted && self.step(first).wrong == self.step(value).wrong
    }

    /// Where the lines of the values start that can be the open one in place of this one.
    fn others(&self, reading: &Reading, entry: &Entry, name: usize) -> Vec<u32> {
        let value = self.number(entry.span.start as usize);
        let (mut first, mut second) = (self.step(value).next, name);
        let (mut has_word, mut second_has_word) = (self.step(value).has_word_below, false);
        let (mut others, mut likely) = (Vec::new(), 0);
        while first != second && first <= self.step(value).wrong {
            if first < second {
                let start = self.start(first) as u32;
                let step = self.step(first);
                let is_never_closed = [step.next, step.wrong] == [self.starts.len(); 2];
                let other = entry_at(&reading.entries, start);
                if is_never_closed || step.is_wrong_value || other.is_some_and(|other| self.better_end(other).is_some())
                {
                    others.push(start);
                    likely = if has_word { likely } else { others.len() };
                }
                has_word |= self.step(first).has_word_below;
                first = self.step(first).next;
            } else {
                second_has_word |= self.step(second).has_word_below;
                second = self.step(second).next;
            }
        }
        // a word alone is more often a line of a private key than a name
        others.truncate(if second_has_word { others.len() } else { likely });
        others
    }
}

/// Nothing, or a comment.
fn is_over(content: &str) -> bool {
    content.trim_start().is_empty() || content.trim_start().starts_with('#')
}

/// `export B`
fn is_word(line: &str) -> bool {
    let (word, behind) = split_name(line);
    !word.is_empty() && is_over(behind)
}

/// True for a line that no program knows outside of a value.
fn has_no_name(line: &str) -> bool {
    !is_over(line) && !is_word(line) && name_in_line(line).is_none()
}

/// True for a line of a private key or of JSON.
fn is_text(line: &str) -> bool {
    let (word, behind) = split_name(line);
    has_no_name(line) && (line.trim_start().starts_with(['"', '\'', '{', '}']) || is_part_of_key(line.trim()))
        || is_base64(word) && behind.trim().is_empty()
        || !word.is_empty() && behind.trim() == "=="
}

/// `-----BEGIN KEY-----` or `MIIB+x/y=`, but not `bin/run`.
fn is_part_of_key(line: &str) -> bool {
    let is_letter = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '+' | '/' | '=');
    line.starts_with("-----")
        || line.chars().all(is_letter) && line.contains(|letter: char| letter.is_ascii_uppercase())
}

/// `set -a`, `. ./other` or `[ -f x ] && y`
fn is_command(line: &str) -> bool {
    let first = line.split_whitespace().next().unwrap_or_default();
    matches!(first, "." | ":" | "[") || first.bytes().all(|byte| byte.is_ascii_lowercase())
}

/// If a line without a value in quotes has an open quote at its end or in front of a comment, true for the one of `it's`.
fn lone_quote(line: &str) -> Option<bool> {
    let is_in_word = |content: &str| {
        let quote = open_at_the_end(content, '\n')?;
        let (front, behind) = content.rsplit_once(quote)?;
        let is_letter = behind.starts_with(char::is_alphabetic) && front.ends_with(char::is_alphanumeric);
        Some(quote == '\'' && is_letter)
    };
    let comment = line.split_once(" #").or_else(|| line.split_once("\t#"));
    let content = comment.map(|(content, _)| content).filter(|_| !is_command(line));
    is_in_word(line).or_else(|| content.and_then(is_in_word))
}

#[cfg(test)]
mod tests {
    use crate::settings::{Form, Settings, delete, rename, set};

    const ENV: Settings = Settings {
        form: Form::Env,
        has_passwords: true,
        has_all_lists: false,
        needs_proof: false,
    };

    /// The text after `set` of A, `delete` of A, `set` of B and `rename` of A to B, or the code of the problem.
    fn changed(text: &str) -> [Result<String, &'static str>; 4] {
        let (own, inner) = ("A".parse().unwrap(), "B".parse().unwrap());
        [
            set(ENV, text, &own, "2", false),
            delete(ENV, text, &own),
            set(ENV, text, &inner, "2", false),
            rename(ENV, text, &[(0, own.clone())], "B"),
        ]
        .map(|done| done.map(|done| done.text).map_err(|problem| problem.code))
    }

    /// The lines with a quote in doubt, each with true if it is surely the wrong one.
    fn in_doubt(text: &str) -> Vec<(usize, bool)> {
        let reading = ENV.read(text).unwrap();
        let open = reading.second.iter().flat_map(|second| &second.open);
        open.map(|open| (reading.place(open.quote).line, open.is_sure))
            .collect()
    }

    fn assert_in_doubt(text: &str, is_sure: bool) {
        let expected = ["unsure-value", "unsure-value", "open-quote", "open-quote"].map(Err);
        assert_eq!(changed(text), expected, "{text:?}");
        assert_eq!(in_doubt(text).first(), Some(&(1, is_sure)), "{text:?}");
        // a name that is nowhere has no second line
        assert!(set(ENV, text, &"X".parse().unwrap(), "2", false).is_ok(), "{text:?}");
    }

    #[test]
    fn a_quote_that_is_closed_by_the_wrong_one_stops_every_change_of_its_lines() {
        for text in [
            // the next quote opens another value
            "A=\"x\nB=1\nC=\"y\"\nD=1\n",
            "A='x\r\nB=1\r\nC='y'\r\n",
            "A=\"x\rB=1\rC=\"y\"\r",
            "\u{FEFF}A = \"x\nB = 1\nC = \"y\"\n",
            "\u{FEFF}A=\"x\nB=1\nC=\"y\"\n# don't\n",
            "export A=\"x\n  export\tB=\nexport C=\"y\"\n",
            "A=\"x\nB\nC=\"y\"\n",
            "A=\"x\nB=\"y\"\n",
            "A=\"x\nB=\"\"\n",
            "A=\"x\\\"\nB=1\nC=\"y\"\n",
            "A=\"x\nB=1\nC='\"'\n",
            // or several lines
            "A=\"x\nB=1\nC=\"\nMIIB\nEND\"\nD=1\n",
            "A = \"x\nB = 1\nC = \"\nMIIB\nEND\"\nD = 1\n",
            "A=\"x\nB=1\nC=\"\nMIIB\nZm9v=\"\nD=1\nE=\"y\"\n",
            "A=\"x\nB=1\nC=\"\nMIIB\n\"\nD=\"\ny\n\"\n",
            // which hides one of the other kind, or is hidden by it
            "A=\"x\nB=1\nC=\"\nMIIB\nZm9v=\"\nD='ab\"12'\n",
            "A=\"x\nB=1\nC=\"\nMIIB\nZm9v=\"\nD='5\"'\n",
            // or stands in a text of the other kind
            "A='x\nB=1\nC=\"Hello\nit's fine\nbye\"\nD=1\n",
            "A='x\nB=1\nC=\"\nBob's\nmen's\nbye\"\nD=1\n",
            "A=\"x\nB=1\nC='\n5\" wide\n'\n",
            "A=\"x\nB=1\nC=$(y \"z\")\nD=\"#f\"\n",
            // or in a comment or in the middle of a value
            "A=\"x\nB=1\n# say \"y\"\n",
            "A=\"x\nB=1\n# C=\"#fff\"\nD=1\n",
            "A=\"x\nB=1\nC: \"#fff\"\nD=1\n",
            "A=\"x\nB=1\nC=red \"#fff\"\nD=1\n",
            "A=\"x\nB: 1\nC: \"y\"\nD=1\n",
            // or a text with quotes of the other kind
            "A=\"x\nB=1\nC=\"\nD='y'\nE='z'\"\nF=1\n",
            "A='x\nB=1\nC='\nD=\"y\"\nE=\"z\"\nF=\"\"'\nG=1\n",
            "A=\"x\nB=1\nC=\"\nd: 'y'\ne: '1'\"\nF=1\n",
            "A=\"x\nB=1\nC=\"\nD=y\nE='z'\" # it's\nF=1\n",
            // the same lines are strange with and without the quote
            "A=\"x\nB=1\nC=\"$A\"/y\nD=\"#fff\"\nE=1\n",
            "A=\"x\r\nB=1\r\nC=\"$A\"/y\r\nD=\"#fff\"\r\n",
            "A=\"x\nB=1\nC=\"$A\"/y\nD=\"\nMIIB\nZm9v=\"\nE=1\n",
            "A=\"x\nB=1\nC=\"y\"\nexport A B\nD=\"#fff\"\n",
            "A=\"x\nB=1\nset -a\nC=\"#fff\"\nD=1\n",
            "A=\"x\nB=1\nsource ./x\nC=\"\nMIIB\nZm9v=\"\nD=\"y\"\n",
            "A=\"x\nB=1\nC=\"\nMIIB\nZm9v=\"\nD=5'\nE=\"\nMIIC\nZm9w=\"\nF=1\nG=\"y\"\nH=1\n",
            "A=\"x\nB=1\nC=\"\nMIIB\nZm9v=\"\nset -a\nE=\"\nMIIC\nZm9w=\"\nF=1\nG=\"y\"\n",
        ] {
            assert_in_doubt(text, true);
        }
    }

    /// Nobody can say that a quote is missing there, but the lines look like names of their own.
    #[test]
    fn a_value_in_doubt_is_not_changed_if_bash_finds_an_end_for_every_quote() {
        for text in [
            "A=\"x\nB=1\nC=5\" wide\nD=1\n",
            "A=\"x\nB=1\nC=ab\"12\nD=1\n",
            "A=\"x\nB=1\nC=\" # y\"\n",
            "A = \"x\nB = 1\nC = \" # y\"\n",
            "A=\"x\nB=1\nC=\"\nZm9v=\"\nD=\" # y\"\n",
            "A=\"x\nB=1\nC=\"y\"\nD=1 # 5\"\nE=1\n",
            "A='x\nB=it's\nC='y'\n",
            "A='x\nB=1\ndon't\nD=1\n",
            "A='x\nB=1\nC='\nMIIB\nZm9v='\nD=it's\n",
            "A='x\nB=1\nC='\nMIIB\nZm9vYg=='\nD=it's\nE='y\nz'\n",
            // another odd quote is the second one
            "A=\"x\nB=1\nC=it's\nD=\"y\"\nE=5\"\nF=1\n",
            "A='x\nB=1\nC='\nD=y\nE=z' # it's\nF=1\n",
            "A='x\nB=1\nC='\nMIIB+/x\nEND' # it's\nF=1\n",
            // two quotes are missing
            "A=\"x\nB=1\nC=\"y\nD=1\n",
            "A=\"x\nB=1\nC=\"#fff\nD=1\n",
            "A=\"x\nB=\"\n-----BEGIN KEY-----\nMIIB+/x\n-----END KEY-----\nD=1\n",
            "A=\"x\nB=\"\nMIIB\nZm9v==\nD=\"y\"\n",
            "A=\"x\nB=\" # c\nMIIBIjANBgkqhkiG\nD=1\n",
            "A='x\nB='\n{\n\"a\": 1\n}\nD=1\n",
            "A=\"x\nB=1\nC=\"\nMIIB\nEND\"\nD=\"x\nE=\"\nMIIB\nEND\"\n",
            // the open quote can be the one of 5" too
            "A=\"x\nB=\"\nC=5\"\nD=1\n",
            "A=\"[s]\nB=1\nC = \"\nD=5\"\nE=1\n",
            "A=\"MIIB+/x\nB=\"\nC=y\"\nD=1\n",
            "A=\"x\nB=1\nexport A B\nC=\"\nk=1\nl=2\"\n",
            "A=\"x\nB=1\nC=\"\nD=y\nE=z\"\nF=1\n",
            // or the one of a value below
            "A='C=\nB='\nD=\"x\n# say \"y\"\nE=1\n",
            // a value below was turned off
            "A=\"x\nB=1\n#C=\"\n#MIIB\n#END\"\nD=1\n",
            "A='x\nB=1\n# C='\n# MIIB\n# Zm9v='\nD=1\n",
            // bash joins these texts, and other programs find a name in between
            "A=\"C: 1\nB: \"x\"\nD: 2\"\n",
            "A=\"[s]\nB=\"db\"\nC=1\"\nD=1\n",
            "A=\"[s]\nB=\"$C\"\nD=\"$E\"\nF=1\"\nG=1\n",
            "A=\"[s]\nB=\"'\"db\"'\"\nC=1\"\nD=1\n",
        ] {
            assert_in_doubt(text, false);
        }
    }

    #[test]
    fn a_value_over_several_lines_can_have_every_text_in_it() {
        for text in [
            "A=\"x\nB=1\ny\"\n",
            "A=\"x\nB=\n\" # c\n",
            "A='\nB=1\n# the end'\nD=1\n",
            "A=\"C: 1\nB: \" # it's\n",
            "A='{\n  \"C\": 1,\nB: 1\n}'\n",
            "A = \"[s]\nC = 1\nB = \"\nD = 1\n",
            "A=\"[s]\nB=1\nC =\" # c\n",
            "A=\"MIIB\nB=\n3Zm9v=\"\n",
            "A=\"B=1\nserver.port=\"\n",
            "A=\"-----BEGIN KEY-----\nB=\n-----END KEY-----\"\n",
            // with odd lines below that are not about this value
            "A='C=1\nB=2' # c\nI don't know\nD=1\n",
            "A=\"C=1\nB: 'x'\"\nset -a\nD=\"#fff\"\n",
            "A=\"\nC='x'\nB='y'\"\nset -a\nD=\"#fff\"\nE=1\n",
            "A=\"C: x\nB:\"\n# the disk is 5\"\nD=1\n",
            "A=\"-----BEGIN KEY-----\nB=\n-----END KEY-----\"\nD=5\"\nE=1\n",
            "A=\"[s]\nB=1\nC = x\"\nD=5\"\nE=1\n",
            "A=\"[s]\nB = 'x'\"\nD=5\"\nE=1\n",
            // and with lines that only bash knows
            "A=\"[s]\nC=1\nB =\"\n[[ -f x ]] && . ./x\nD=1\n",
            "A=\"[s]\nC=1\nB =\"\ndocker-compose up\nD=1\n",
            "A=\"MIIB+/x\nB =\"\n/usr/bin/x y\nD=1\n",
            "A=\"C=1\nB =\" # say \"y\"\nD+=\"y\"\n",
            "A=\"\nC=1\nB=\n\"\n{ x; }\n",
        ] {
            let [own, gone, inner, renamed] = changed(text);
            assert!(own.is_ok() && gone.is_ok(), "{text:?} {own:?} {gone:?}");
            assert_eq!(inner, Ok(format!("{text}B=2\n")), "{text:?}");
            assert_eq!(renamed, Ok(text.replacen('A', "B", 1)), "{text:?}");
            assert_eq!(in_doubt(text), [], "{text:?}");
        }
    }

    /// Only `set` and `delete` of the value itself stop there, because lines would go with it.
    #[test]
    fn a_value_with_an_unusual_end_is_not_in_doubt() {
        for text in [
            // the last quote could be the first one of B
            "A=\"[s]\nC=1\nB=\"\nD=1\n",
            "A='x\nC=1\nexport B='\nD=1\n",
            "A=\"C=\nB=\"\n",
            "A='C=\nB=' # it's\nD='y'\n# don't\nE='y\nz'\n",
            "A=\"C=\nB=\"\nD=\"\nMIIB\nZm9v=\"\nE=\"y\"\n",
            "A=\"C=\nB=\"\nD='\n5\" y\n'\n# 5\" y\nE=it's\n",
            // other values that end in the same way, and quotes of other kinds
            "A='[s]\nC=1\nB='\nD= \"E=\nF=\"\nG = \"H=\nI=\" # \"x\"\nJ = x\n",
            "A=\"[s]\nC = 1\nB=\"\nD='k=\nm='\nE='k=\nm='\nF=\" # y\"\n",
            "A='[s]\nC=1\nB='\nD=a\"b\nE=5\" wide\n",
            "A='C=\nB='\nD=$(x \"y\")\nE=$(x 'y')\n",
            "A='C=\nB='\nD=5\" wide\nE='#f'\n",
            "A='C=\nB='\nD=5\" wide\nE=it's\nF=1\n",
            "A=\"C=\nB=\"\nD=it's\nE=\"y\"\n",
            "A=\"C=\nB=\"\n# the disk is 5\"\nD=1\n",
            // lines without a value
            "A=\"C=\nB=\"\nD\nE\n# don't\nF=1\n",
            "A='[s]\nC=1\nB='\nI don't know\n",
            "A='C=1\nB='\n<<<<<<< C\nD='y'\n=======\nD='z'\n>>>>>>> E\n",
            "A=\"C=\nB=\"\nset -a\nD=\"#fff\"\n",
            "A=\"C=\nB=\"\n[ -f x ] && . ./x\nD=1\n",
            // programs do not agree on what is behind the quote
            "A=\"x\nB=1\"#c\n",
            "A=\"x\nB=\ny\"z\nD=1\n",
            "A=\"x\nB=1\ny\" z\nD=1\n",
            "A=\"C=\nB=\"; export A\nD=1\n",
            "A=\"{\nB: 1,\n\"C\": 1\n}\"\nD=1\n",
        ] {
            let [own, gone, inner, renamed] = changed(text);
            assert_eq!([own, gone], ["unsure-value"; 2].map(Err), "{text:?}");
            assert_eq!(inner, Ok(format!("{text}B=2\n")), "{text:?}");
            assert_eq!(renamed, Ok(text.replacen('A', "B", 1)), "{text:?}");
            assert_eq!(in_doubt(text), [], "{text:?}");
        }
    }

    #[test]
    fn only_the_quotes_that_are_wrong_themselves_are_named() {
        for (text, lines) in [
            // the quote on line 5 only looks wrong because of the one on line 1
            ("A=\"x\nB=1\nC=\"\nMIIB\nZm9v=\"\nD=1\nE=\"y\"\n", vec![1]),
            ("A=\"C=\nD=\"\nE=\"x\nB=1\nF=\"y\"\n", vec![3]),
            ("A=\"x\nB=1\nC=\"y\"\nD=1\nE='x\nF=1\nG='y'\n", vec![1, 5]),
            ("A='\nB=1\n'\nC=\"x\nD=1 \nE='y\nF=1\nG=\"z\"\nH='z'\n", vec![4, 6]),
        ] {
            let lines: Vec<(usize, bool)> = lines.into_iter().map(|line| (line, true)).collect();
            assert_eq!(in_doubt(text), lines, "{text:?}");
        }
        // it can be each of the two
        for (text, lines) in [
            ("A=\"C=\nB=\"\nD=\"\nE=1\nF=\"y\"\n", vec![1, 3]),
            ("A=\"C=\nB=\"\nD=\"\nMIIB\nEND\nE=1\nF=\"y\"\n", vec![1, 3]),
            ("A=\"C=\nB=\"\nD='\"\nE='y'\nF=\"z\"\n", vec![1, 3]),
            ("A='x\nB=1\nC='\nk=1\nE='\nD=\"'\"\n", vec![1, 5]),
            ("A=\"x\nB=1\nC=\"\nZm9v=\"\nD='k=\nm='\nE=\"#f\"\n", vec![1, 4]),
        ] {
            let lines: Vec<(usize, bool)> = lines.into_iter().map(|line| (line, false)).collect();
            assert_eq!(in_doubt(text), lines, "{text:?}");
        }
    }

    /// The names that both readings have at the same place can still be changed.
    #[test]
    fn a_line_that_belongs_to_a_value_below_the_open_quote_stays() {
        let text = "A=\"x\nC=\"\nB=it's\n# y\"\nD=1\nE=1\n";
        let set = |name: &str| set(ENV, text, &name.parse().unwrap(), "2", false).map(|done| done.text);
        let gone = |name: &str| delete(ENV, text, &name.parse().unwrap()).map(|done| done.text);
        let renamed = |name: &str| {
            let path = name.parse().unwrap();
            rename(ENV, text, &[(0, path)], "X").map(|done| done.text)
        };
        // the value of A stays as it is
        assert_eq!(renamed("A"), Ok(text.replace("A=", "X=")));
        for problem in [set("B"), gone("B"), renamed("B")].map(Result::unwrap_err) {
            let message = "B cannot be changed safely: it is not clear if the value on line 1 really goes on to line 2";
            assert_eq!((problem.code, problem.message.as_str()), ("unsure-value", message));
        }
        assert_eq!(set("D"), Ok(text.replace("D=1", "D=2")));
        // the line above looks like a comment
        assert_eq!(gone("D"), Ok(text.replace("D=1\n", "")));
        assert_eq!(gone("E"), Ok(text.replace("E=1\n", "")));
    }

    /// Only the quote of A is missing, or nothing at all.
    #[test]
    fn an_open_value_is_known_from_a_closed_one_above_every_mix_of_right_lines() {
        let parts = [
            "C=1",
            "C=\"y\"",
            "C='y'",
            "C=\"it's\"",
            "C=\"\"",
            "C='\"'",
            "C=\"#f\"",
            "C=\"$A\"/y",
            "# don't",
            "# say \"y\"",
            "set -a",
            "C=\"\nMIIB\nZm9v=\"",
            "C='\n-----BEGIN KEY-----\nMIIB+/x\n-----END KEY-----\n'",
            "C=\"\nk='a'\nm='b'\"",
            "C='k=\"a\"\nm=\"b\"'",
            "C=\"[s]\nk = 1\nm = 5\"",
            "C=\"\nit's fine\nk: 1\"",
        ];
        let mixes = parts
            .iter()
            .flat_map(|first| parts.iter().map(move |second| (first, second)));
        for (first, second) in mixes {
            for quote in ["\"", "'"] {
                let below = format!("{first}\nD=1\n{second}\nE=\"y\"\nF='z'\n");
                for closed in ["[s]\nB=1\ny=2", "-----BEGIN KEY-----\nB=\n-----END KEY-----", "C=\nB="] {
                    let text = format!("A={quote}{closed}{quote}\n{below}");
                    assert_eq!(in_doubt(&text), [], "{text:?}");
                }
                let text = format!("A={quote}x\nB=1\n{below}");
                let is_named = match ENV.read(&text) {
                    Ok(_) => in_doubt(&text).iter().any(|(line, _)| *line == 1),
                    Err(problem) => problem.place.unwrap().line == 1 || problem.message.contains("on line 1 "),
                };
                assert!(is_named, "{text:?}");
            }
        }
    }

    /// The lines of a key can be names or not.
    #[test]
    fn an_empty_name_below_a_private_key_is_a_name() {
        for line in ["MIIB+x/y\nZm9v/w==", "MIIB\nZm9v", "MIIBozCC\nZm9vYg=="] {
            let key = format!("-----BEGIN PRIVATE KEY-----\n{line}\n-----END PRIVATE KEY-----\n");
            assert_in_doubt(&format!("A=\"{key}B=\nC=\"y\"\nD=1\n"), true);
            // the same without quotes
            let text = format!("A={key}B=\nC=1\n");
            let after = set(ENV, &text, &"B".parse().unwrap(), "2", false).unwrap().text;
            assert_eq!(after, text.replace("B=\n", "B=2\n"));
        }
    }

    /// As soon as the quote is closed, the name is there twice.
    #[test]
    fn a_name_that_stands_in_the_open_quote_too_is_not_changed() {
        let inner = "A=\"x\nB=1\nC=\"y\"\n";
        for (text, hidden) in [
            (format!("{inner}B=2\n"), 2),
            (format!("B=2\n{inner}"), 3),
            (format!("B=2\n{inner}D=1\n"), 3),
        ] {
            let path = "B".parse().unwrap();
            for problem in [
                set(ENV, &text, &path, "3", false),
                delete(ENV, &text, &path),
                rename(ENV, &text, &[(0, path.clone())], "E"),
            ]
            .map(|done| done.err().unwrap())
            {
                assert_eq!(problem.code, "open-quote", "{text:?}");
                let start = format!("B is on line {hidden} too, but the quote on line ");
                assert!(problem.message.contains(&start), "{}", problem.message);
            }
        }
        // the one for a name that is there twice anyway comes first
        assert_eq!(changed(&format!("{inner}B"))[2], Err("double-key"));
        assert_eq!(changed(&format!("{inner}B=1\nB=2\n"))[2], Err("double-key"));
    }

    #[test]
    fn a_quote_above_the_one_that_is_never_closed_can_be_the_open_one() {
        for (text, line, other) in [
            ("A=\"x\nB=1\nC=\"\nMIIB\nZm9v=\"\nD=1\n", 1, Some(5)),
            ("A=\"x\nB=1\nset -a\nC=\"\nMIIB\nZm9v=\"\n", 1, Some(6)),
            ("A=\"x\nB=1\"\nC=\"\nD=1\n", 3, None),
            ("A=\"C=\nB=\"\nD=\"x\nE=1\n", 3, None),
            // the lines of a private key belong to the value above them
            ("A=\"C=\nB=\"\nD=\"\nMIIB\nZm9v==\n", 3, None),
            (
                "A=\"C=\nB=\"\nD=\"\n-----BEGIN KEY-----\nZm9v=\n-----END KEY-----\n",
                3,
                None,
            ),
            // nobody knows which one
            ("A=\"C=\nB=\"\nD=\"\nMIIB\nE=1\n", 3, Some(1)),
            ("A=\"C=\nB=\"\nD='\"\n", 3, Some(1)),
        ] {
            let problem = ENV.read(text).err().unwrap();
            let other = other
                .map(|other| format!(" or of the one on line {other}"))
                .unwrap_or_default();
            let message = format!("the quote at the start of this value{other} is never closed");
            assert_eq!((problem.code, problem.message), ("broken-line", message), "{text:?}");
            assert_eq!(problem.place.unwrap().line, line, "{text:?}");
        }
    }

    #[test]
    fn a_large_file_is_read_in_one_go() {
        let start = std::time::Instant::now();
        for part in [
            "N=\"x\nM=1\nO=\"y\"\n",
            "N=\"M=\nO=\"\n",
            "N=\"\nM=1\nO=\"\n",
            "N='M=\n",
            "N=\"\\\nM='",
            "N=\"x\nM=1 ####\n",
            "\\\\\\\"'\n",
        ] {
            let text = format!("A=\"x\nB=1\nC=\"y\"\n{}Z=\"\"\n", part.repeat(20_000));
            let _ = ENV.read(&text);
        }
        for part in ["k=1\n", "k=1\nl='\n", "l=x' y\n"] {
            let text = format!("A=\"[s]\n{}\"\nB=it's\n", part.repeat(20_000));
            let _ = ENV.read(&text);
        }
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    }
}
