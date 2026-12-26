//! Files with a `key = value` on each line, such as `.env` and `app.ini`.
//!
//! Programs read them in different ways. A line is changed only if the usual programs agree on the new one.

mod bash;
mod change;
mod git;
mod names;
mod quotes;
mod tree;

pub(crate) use change::{delete, delete_on_line, rename, rename_on_line, set};
pub use names::{is_env_example, with_list_names};
pub use tree::parse_settings;
pub(crate) use tree::{meaning, show, value};

use crate::change::Edit;
use crate::lines::{blanks_before, line_end, line_start_of_text, next_line, skip_blanks, slice, text_start};
use crate::problem::{Problem, Result};
use crate::text::{Lines, Span};
use quotes::SecondReading;
use std::collections::HashSet;
use std::iter::successors;
use std::ops::Range;

/// How a file with a `key = value` on each line is read.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Settings {
    form: Form,
    has_passwords: bool,
    /// Each name that is there more than once is a list.
    has_all_lists: bool,
    /// The name can also be one of another file, such as `nginx.conf`. Then the text has to look like INI.
    needs_proof: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Form {
    /// `PORT=80`, without sections.
    Env,
    /// `port = 80` below `[server]`, for a program that nobody knows.
    Ini,
    /// For `configparser`, where a value goes on in deeper lines and quotes are a part of it.
    Python,
    /// `.npmrc`, where a key such as `//registry.npmjs.org/:_authToken` has a `:` in it.
    Npm,
    /// `.gitconfig`, where `[remote "origin"]` is a section in a section.
    Git,
}

const PASSWORDS: &str = "the message does not show the line, because it could be a password";
const BY_HAND: &str = "change it by hand";
const COMMENT: &str = "Python takes the comment behind the value as a part of it, most others do not";

#[derive(Clone, Debug)]
struct Entry<'text> {
    section: Option<&'text str>,
    key: &'text str,
    key_span: Span,
    /// Without the quotes. `None` for a key alone.
    value: Option<Span>,
    quote: Option<char>,
    /// From the start of the line to its end, or to the end of the last line of the value.
    span: Span,
    /// Why programs do not agree on the value.
    doubt: Option<&'static str>,
}

struct Section<'text> {
    name: &'text str,
    name_span: Span,
    start: usize,
    /// Behind the line of its header.
    end: usize,
}

struct Reading<'text> {
    text: &'text str,
    entries: Vec<Entry<'text>>,
    sections: Vec<Section<'text>>,
    /// The lines with `!include` and `!includedir` of MySQL.
    includes: Vec<Span>,
    /// Lines in which no program finds a name.
    useless: Vec<Span>,
    has_passwords: bool,
    /// Only if a quote is probably closed by the wrong one.
    second: Option<SecondReading<'text>>,
}

impl Settings {
    /// True for `.env`, which has only names and no sections.
    pub fn is_env(self) -> bool {
        self.form == Form::Env
    }

    /// True if no value is shown, unless somebody asks for it.
    pub fn has_passwords(self) -> bool {
        self.has_passwords
    }

    /// For a message, such as `an INI file`.
    pub fn language(self) -> &'static str {
        match self.form {
            Form::Env => "a .env file",
            Form::Git => "a config file of git",
            _ => "an INI file",
        }
    }

    /// For two versions of a file, which are compared line by line where a name is there twice.
    pub fn with_all_lists(self) -> Settings {
        Settings {
            has_all_lists: true,
            ..self
        }
    }

    /// `extension[]` is a list for PHP and npm.
    fn makes_list(self, key: &str, count: usize) -> bool {
        matches!(self.form, Form::Ini | Form::Npm) && key.ends_with("[]")
            || (self.has_all_lists || self.form == Form::Git) && count > 1
    }

    /// The names of a section in a path, each with its place in the header. Only git has two.
    fn names_of(self, section: &str) -> Vec<(Range<usize>, String)> {
        match self.form {
            Form::Git => git::names(section),
            _ => vec![(0..section.len(), section.to_string())],
        }
    }

    /// Equal for two names of a section that are the same one, and for the start of a path that leads there.
    fn id_of<'name>(self, names: impl IntoIterator<Item = &'name str>) -> Vec<String> {
        let mut names: Vec<String> = names.into_iter().map(str::to_string).collect();
        if let Some(first) = names.first_mut().filter(|_| self.form == Form::Git) {
            first.make_ascii_lowercase();
        }
        names
    }

    fn id_of_section(self, section: Option<&str>) -> Vec<String> {
        let names = section.map(|section| self.names_of(section)).unwrap_or_default();
        self.id_of(names.iter().map(|(_, name)| name.as_str()))
    }

    /// Equal for two keys that are always the same one.
    fn id_of_key(self, key: &str) -> String {
        match self.form {
            Form::Git => key.to_ascii_lowercase(),
            _ => key.to_string(),
        }
    }

    /// What a program reads.
    fn plain(self, written: &str) -> String {
        match self.form {
            Form::Git => git::value(written),
            _ => written.to_string(),
        }
    }

    /// A name that every program can read.
    fn is_usual_name(self, name: &str) -> bool {
        let is_letter = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
        let other: &[u8] = match self.form {
            Form::Env => return is_env_name(name),
            Form::Ini | Form::Python => b"-.",
            Form::Npm => b"-.:/@[]",
            Form::Git => return git::is_key(name),
        };
        let name = match self.form {
            Form::Ini => name.strip_suffix("[]").unwrap_or(name),
            _ => name,
        };
        !name.is_empty() && name.bytes().all(|byte| is_letter(byte) || other.contains(&byte)) && !name.starts_with('[')
    }

    /// `Port` and `port` are the same key for Python and git.
    fn is_same_name(self, one: &str, two: &str) -> bool {
        one == two || matches!(self.form, Form::Ini | Form::Python | Form::Git) && one.eq_ignore_ascii_case(two)
    }

    fn doubt_of(self, text: &str, entry: &Entry, value: &str) -> Option<&'static str> {
        match (self.form, entry.quote) {
            (Form::Env, None | Some('"')) if value.contains(['$', '\\']) => {
                Some("programs read $ and \\ here in different ways, this is the text in the file")
            }
            (Form::Env, None) if value.starts_with('`') => Some("only Node takes ` as quotes"),
            (Form::Env, None) if value.contains('#') => Some("some programs start a comment at this #"),
            (Form::Ini | Form::Npm, None) if value.contains([';', '#']) => {
                Some("some programs start a comment at this ; or #")
            }
            (Form::Ini, _) if has_comment(text, entry) => Some(COMMENT),
            (Form::Git, _) if entry.value.is_none() => Some("git reads a name without = as true"),
            _ => None,
        }
    }

    fn read(self, text: &str) -> Result<Reading<'_>> {
        let mut reading = Reading::new(text, self.has_passwords);
        let mut at = text_start(text);
        while at < text.len() {
            at = match self.form {
                Form::Env => reading
                    .env_line(at)
                    .map_err(|problem| reading.with_open_quote_above(problem))?,
                Form::Git => reading.git_line(at)?,
                form => reading.ini_line(at, form)?,
            };
        }
        if self.is_env() {
            reading.read_again();
        }
        Ok(reading)
    }
}

/// The name at the start of a line in a `.env` file, and what is behind it.
fn split_name(line: &str) -> (&str, &str) {
    let content = line.trim_start();
    let named = match content.strip_prefix("export") {
        Some(rest) if rest.starts_with([' ', '\t']) => rest.trim_start(),
        _ => content,
    };
    let is_key = |letter: char| letter.is_alphanumeric() || matches!(letter, '_' | '-' | '.');
    let length = named.find(|letter| !is_key(letter)).unwrap_or(named.len());
    named.split_at(length)
}

/// The name of a line such as `NAME=value` or `NAME: value`, its sign and what is behind it.
fn name_in_line(line: &str) -> Option<(&str, char, &str)> {
    let (name, rest) = split_name(line);
    let mut rest = rest.trim_start().chars();
    let sign = rest
        .next()
        .filter(|sign| !name.is_empty() && matches!(sign, '=' | ':'))?;
    Some((name, sign, rest.as_str()))
}

/// True for a word that is long and has small and large letters, such as a line of a private key.
fn is_base64(word: &str) -> bool {
    let has = |is_kind: fn(&u8) -> bool| word.bytes().any(|byte| is_kind(&byte));
    has(u8::is_ascii_lowercase) && has(u8::is_ascii_uppercase) && word.len() >= 12 && !word.contains('_')
}

/// `<<<<<<< HEAD`
pub(crate) fn is_conflict_mark(line: &str) -> bool {
    ["<<<<<<<", "=======", ">>>>>>>"]
        .iter()
        .any(|mark| line.starts_with(mark))
}

/// A name that every program can read in a `.env` file.
fn is_env_name(name: &str) -> bool {
    let is_letter = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    !name.is_empty() && name.bytes().all(is_letter) && !name.starts_with(|first: char| first.is_ascii_digit())
}

/// True for `NAME=`, where a value starts, also in a comment. `name =` is more often a line of an INI text.
fn is_start_of_value(line: &str) -> bool {
    let line = line.trim_start().trim_start_matches(['#', ' ']);
    let named = line.trim_end().strip_suffix('=').map(split_name);
    named.is_some_and(|(name, behind)| is_env_name(name) && behind.is_empty())
}

/// False for `_authToken npm_x`, where the `=` is missing, but true for a switch such as `save-exact`.
fn is_switch(content: &str) -> bool {
    content.len() <= 40
        && content.contains(|letter: char| letter.is_ascii_alphabetic())
        && content
            .bytes()
            .all(|byte| byte.is_ascii_alphabetic() || matches!(byte, b'-' | b'_' | b'.'))
}

impl Entry<'_> {
    /// The lines of a value in quotes below its first one, each with its start.
    fn lines_below<'text>(&self, text: &'text str) -> impl Iterator<Item = (usize, &'text str)> {
        let value = self.value.filter(|_| self.quote.is_some());
        let (start, end) = value.map_or((0, 0), |value| (value.start as usize, value.end as usize));
        let starts = successors(Some(next_line(text, start)), |at| Some(next_line(text, *at)));
        let starts = starts.take_while(move |at| *at < end);
        starts.map(move |at| (at, slice(text, at, line_end(text, at).min(end))))
    }

    /// The lines of a value in quotes that look like `NAME=value` or `NAME: value`.
    fn names_below(&self, text: &str) -> impl Iterator<Item = usize> {
        let named = self.lines_below(text).filter(|(_, line)| name_in_line(line).is_some());
        named.map(|(at, _)| at)
    }

    /// True if a line of a value in quotes looks like `NAME=value`, or if the last one looks like `NAME =`.
    fn has_other_name(&self, text: &str) -> bool {
        let mut named = self.lines_below(text).filter_map(|(_, line)| name_in_line(line));
        // the end of Base64 has a = too
        named.any(|(_, sign, value)| sign == '=' && !value.trim_start_matches('=').trim().is_empty())
            || self.ends_with_name(text)
    }

    /// True if the quote that closes a value over several lines stands behind `NAME=`.
    fn ends_with_name(&self, text: &str) -> bool {
        // a private key can have it on a line of its own
        let has_own_line = |value: Span| slice_of(text, value).ends_with(['\n', '\r']);
        let last = self.lines_below(text).last().and_then(|(_, line)| name_in_line(line));
        last.is_some_and(|(_, sign, value)| sign == '=' && value.trim().is_empty())
            && !self.value.is_some_and(has_own_line)
    }

    fn name(&self) -> String {
        self.section
            .map_or_else(|| self.key.to_string(), |section| format!("{section}.{}", self.key))
    }

    /// `[remote "origin"]` is `remote.origin` too.
    fn is_named(&self, name: &str) -> bool {
        self.name() == name
            || self.section.is_some_and(|section| {
                let parts = section.strip_suffix('"').and_then(|section| section.split_once(" \""));
                parts.is_some_and(|(section, part)| format!("{section}.{part}.{}", self.key) == name)
            })
    }
}

impl<'text> Reading<'text> {
    fn new(text: &'text str, has_passwords: bool) -> Reading<'text> {
        Reading {
            text,
            entries: Vec::new(),
            sections: Vec::new(),
            includes: Vec::new(),
            useless: Vec::new(),
            has_passwords,
            second: None,
        }
    }

    fn place(&self, span: Span) -> crate::text::Place {
        Lines::new(self.text).place(self.text, span.start as usize)
    }

    /// Looks for entries that start or end somewhere else as soon as every quote that is probably missing stands there.
    fn read_again(&mut self) {
        self.second = quotes::read_again(self);
        let Some(second) = &self.second else { return };
        let known: HashSet<u32> = self.entries.iter().map(|entry| entry.span.start).collect();
        let hidden = second.entries.iter().filter(|entry| !known.contains(&entry.span.start));
        let hidden: HashSet<&str> = hidden.map(|entry| entry.key).collect();
        for entry in &mut self.entries {
            if !second.has(entry) {
                entry.doubt.get_or_insert("it is not clear where its quote is closed");
            } else if hidden.contains(entry.key) {
                let twin = "the name is there once more in a value, and it is not clear where the quote of that value is closed";
                entry.doubt.get_or_insert(twin);
            }
        }
    }

    /// Names one more value that can be the one without a second quote, if there is one above.
    fn with_open_quote_above(&self, problem: Problem) -> Problem {
        let second = quotes::read_again(self);
        let above = second.as_ref().and_then(|second| second.open.first());
        let Some((above, here)) = above.zip(problem.place) else {
            return problem;
        };
        let is_first = above.is_sure;
        let above = self.place(above.quote);
        let (place, other) = if is_first { (above, here) } else { (here, above) };
        let message = format!(
            "the quote at the start of this value or of the one on line {} is never closed",
            other.line
        );
        Problem { message, ..problem }.at(place)
    }

    /// Where the entry above this one ends, in both readings.
    fn end_above(&self, entry: &Entry) -> usize {
        let second = self.second.iter().flat_map(|second| &second.entries);
        let ends = self.entries.iter().chain(second).map(|other| other.span.end);
        let end = ends.filter(|end| *end <= entry.span.start).max();
        end.map_or(0, |end| end as usize)
    }

    /// Stops at a name that is not there, but will be as soon as the missing quote stands there.
    fn check_new_name(&self, name: &str) -> Result<()> {
        let is_named = |entry: &&Entry| entry.key == name;
        let is_known = self.entries.iter().any(|entry| is_named(&entry));
        let Some(second) = self.second.as_ref().filter(|_| !is_known) else {
            return Ok(());
        };
        let Some(hidden) = second.entries.iter().find(is_named) else {
            return Ok(());
        };
        let what = format!("{name} is on line {}, but ", self.place(hidden.span).line);
        Err(second.problem(self, hidden, "open-quote", &what))
    }

    /// Stops at an entry that starts or ends somewhere else as soon as the missing quote stands there.
    fn check_entry(&self, entry: &Entry) -> Result<()> {
        if let Some(second) = self.second.as_ref().filter(|second| !second.has(entry)) {
            let what = format!("{} cannot be changed safely: ", entry.key);
            return Err(second.problem(self, entry, "unsure-value", &what));
        }
        self.check_twin(entry)
    }

    /// Stops at a name that is there once more as soon as the missing quote stands there.
    fn check_twin(&self, entry: &Entry) -> Result<()> {
        let Some(second) = &self.second else {
            return Ok(());
        };
        let is_known = |other: &Entry| self.entries.iter().any(|entry| entry.span.start == other.span.start);
        let mut named = second.entries.iter().filter(|other| other.key == entry.key);
        let Some(hidden) = named.find(|other| !is_known(other)) else {
            return Ok(());
        };
        let what = format!("{} is on line {} too, but ", entry.key, self.place(hidden.span).line);
        Err(second.problem(self, hidden, "open-quote", &what))
    }

    fn broken<T>(&self, at: usize, message: &str) -> Result<T> {
        let place = Lines::new(self.text).place(self.text, at);
        Err(Problem::new("broken-line", message, PASSWORDS).at(place))
    }

    fn env_line(&mut self, start: usize) -> Result<usize> {
        let (end, next) = (line_end(self.text, start), next_line(self.text, start));
        let line = slice(self.text, start, end);
        let content = line.trim_start();
        if content.is_empty() || content.starts_with('#') {
            return Ok(next);
        }
        let (key, rest) = split_name(line);
        let key_end = end - rest.len();
        let key_span = Span::new(key_end - key.len(), key_end);
        let sign = rest.trim_start().chars().next();
        if sign != Some('=') || key.is_empty() {
            let doubt = match sign {
                Some(':') => Some("only some programs know a : in place of ="),
                _ => None,
            };
            if !key.is_empty() && matches!(sign, None | Some(':')) {
                self.push(key_span, None, None, Span::new(start, next), doubt);
            } else if content.starts_with('=') || !content.contains(['=', ':']) {
                self.useless.push(Span::new(start, end));
            }
            return Ok(next);
        }
        let from = skip_blanks(self.text, skip_blanks(self.text, key_end) + 1);
        let quote = self.text.get(from..end).and_then(|value| value.chars().next());
        if let Some(quote @ ('"' | '\'')) = quote {
            return self.quoted(key_span, start, from, quote);
        }
        let value = slice(self.text, from, end);
        if self.is_end_of_base64(key, value, start) {
            self.useless.push(Span::new(start, end));
            return Ok(next);
        }
        let comment = value.char_indices().find(|(at, letter)| {
            *letter == '#' && (*at == 0 && from > key_end + 1 || slice(value, 0, *at).ends_with([' ', '\t']))
        });
        let stop = comment.map_or(end, |(at, _)| from + at);
        let stop = blanks_before(self.text, stop).max(from);
        let written = slice(self.text, from, stop);
        let doubt = if written.ends_with('\\') {
            Some("only some programs go on with the next line after \\")
        } else if written.starts_with('`') && written.matches('`').count() == 1 {
            Some("only Node goes on to the next `")
        } else {
            None
        };
        self.push(
            key_span,
            Some(Span::new(from, stop)),
            None,
            Span::new(start, next),
            doubt,
        );
        Ok(next)
    }

    /// The last line of a private key without quotes, such as `Zm9vYg==`.
    fn is_end_of_base64(&self, key: &str, value: &str, start: usize) -> bool {
        let line_above = self
            .useless
            .last()
            .filter(|line| next_line(self.text, line.start as usize) == start);
        if line_above.is_some_and(|line| slice_of(self.text, *line).contains("-----END")) {
            return false;
        }
        let is_first = self.entries.last().is_some_and(|entry| {
            let value = entry.value.map_or("", |value| slice_of(self.text, value));
            value.contains("-----BEGIN") && !value.contains("-----END")
        });
        let above = self.entries.last().filter(|entry| entry.value.is_none() || is_first);
        let above = above.map(|entry| entry.span.end as usize);
        let is_below = above == Some(start) || line_above.is_some();
        is_below && (value.trim_end() == "=" || value.trim_end().is_empty() && (is_base64(key) || is_first))
    }

    /// True if the name of the line could be a password, because the `=` is missing in front of it.
    fn hides_password(&self, content: &str, sign: Option<usize>, start: usize) -> bool {
        let Some(length) = sign else {
            return !is_switch(content);
        };
        let key = slice(content, 0, length).trim_end();
        let value = slice(content, length + 1, content.len());
        let has_blank = key.contains([' ', '\t']);
        self.is_end_of_base64(key, value, start) || has_blank && !key.split_whitespace().all(is_switch)
    }

    fn quoted(&mut self, key: Span, start: usize, from: usize, quote: char) -> Result<usize> {
        let inside = from + 1;
        let rest = slice(self.text, inside, self.text.len());
        let mut letters = rest.char_indices();
        let mut has_escape = false;
        let stop = loop {
            match letters.next() {
                None => return self.broken(from, "the quote at the start of this value is never closed"),
                Some((_, '\\')) => has_escape |= letters.next().is_some_and(|(_, letter)| letter == quote),
                Some((at, letter)) if letter == quote => break inside + at,
                Some(_) => {}
            }
        };
        let (end, next) = (line_end(self.text, stop + 1), next_line(self.text, stop + 1));
        let behind = slice(self.text, stop + 1, end);
        let last_line = line_start_of_text(self.text, stop);
        let doubt = if behind.starts_with('#') {
            Some("programs do not agree on a # directly behind the closing quote")
        } else if !behind.trim_start().is_empty() && !behind.trim_start().starts_with('#') {
            Some("programs do not agree on text behind the closing quote")
        } else if last_line > inside && is_start_of_value(slice(self.text, last_line, stop)) {
            Some("the closing quote stands where the value of another name can start")
        } else if has_escape {
            Some("programs do not agree on \\ before a quote")
        } else {
            None
        };
        self.push(
            key,
            Some(Span::new(inside, stop)),
            Some(quote),
            Span::new(start, next),
            doubt,
        );
        Ok(next)
    }

    fn ini_line(&mut self, start: usize, form: Form) -> Result<usize> {
        let (end, next) = (line_end(self.text, start), next_line(self.text, start));
        let from = skip_blanks(self.text, start);
        let content = slice(self.text, from, end).trim_end();
        if content.is_empty() || content.starts_with(['#', ';']) {
            return Ok(next);
        }
        let is_include = |mark: &str| {
            content
                .strip_prefix(mark)
                .is_some_and(|rest| rest.starts_with([' ', '\t']))
        };
        if form == Form::Ini && (is_include("!include") || is_include("!includedir")) {
            self.includes.push(Span::new(start, end));
            return Ok(next);
        }
        let section = self.sections.last().map(|section| section.end);
        let section = section.max(self.useless.last().map(|line| line.end as usize));
        let is_beside = |entry: &&mut Entry| section.is_none_or(|end| entry.span.start as usize >= end);
        if let Some(last) = self
            .entries
            .last_mut()
            .filter(|entry| form != Form::Npm && is_beside(entry))
        {
            let last_from = skip_blanks(self.text, last.span.start as usize);
            // "a = 1" with an indented [s] below it, but not a list of [a] and [b] below "a ="
            let is_full = last.value.is_none_or(|value| !value.is_empty());
            let is_header = form == Form::Ini && content.starts_with('[') && last.doubt.is_none() && is_full;
            // configparser goes on with the value before, others start a new key
            if from - start > last_from - last.span.start as usize && !is_header {
                last.span = Span::new(last.span.start as usize, next);
                last.value = last
                    .value
                    .map(|value| Span::new(value.start as usize, from + content.len()));
                last.quote = None;
                last.doubt = (form == Form::Ini).then_some("it has more than one line");
                return Ok(next);
            }
        }
        if let Some(header) = content.strip_prefix('[') {
            return self.header(header, Span::new(start, next), from);
        }
        if is_conflict_mark(content) || content.starts_with('=') {
            self.useless.push(Span::new(start, end));
            return Ok(next);
        }
        let is_after_backslash =
            |last: &Entry| last.span.end as usize == start && slice_of(self.text, last.span).trim_end().ends_with('\\');
        let goes_on = form == Form::Ini && self.entries.last().is_some_and(is_after_backslash);
        let goes_on = goes_on.then_some("only some programs go on with the next line after \\");
        let signs: &[char] = if form == Form::Npm { &['='] } else { &['=', ':'] };
        let sign = content.find(signs);
        if self.has_passwords && self.hides_password(content, sign, start) {
            self.useless.push(Span::new(start, end));
            return Ok(next);
        }
        let Some(length) = sign else {
            let key = Span::new(from, from + content.len());
            self.push(key, None, None, Span::new(start, next), goes_on);
            return Ok(next);
        };
        let key = Span::new(from, from + slice(content, 0, length).trim_end().len());
        let value_from = skip_blanks(self.text, from + length + 1).min(from + content.len());
        let value = slice(self.text, value_from, from + content.len());
        let behind = slice(content, length, content.len());
        // url:x = 1
        let is_unclear =
            form == Form::Ini && behind.starts_with(':') && !behind.starts_with(": ") && behind.contains('=');
        let is_unclear = is_unclear.then_some("programs do not agree if the key ends at : or at =");
        let (value, quote, doubt) = ini_value(value, value_from, form);
        self.push(
            key,
            Some(value),
            quote,
            Span::new(start, next),
            goes_on.or(is_unclear).or(doubt),
        );
        Ok(next)
    }

    fn header(&mut self, header: &'text str, span: Span, from: usize) -> Result<usize> {
        let Some((name, behind)) = header.split_once(']') else {
            return self.broken(from, "this section has no ]");
        };
        let behind = behind.trim_start();
        if !behind.is_empty() && !behind.starts_with(['#', ';']) {
            return self.broken(from, "something follows behind the ] of this section");
        }
        let start = from + 1 + name.len() - name.trim_start().len();
        let name = name.trim();
        self.sections.push(Section {
            name,
            name_span: Span::new(start, start + name.len()),
            start: span.start as usize,
            end: span.end as usize,
        });
        Ok(span.end as usize)
    }

    fn push(
        &mut self,
        key_span: Span,
        value: Option<Span>,
        quote: Option<char>,
        span: Span,
        doubt: Option<&'static str>,
    ) {
        let key = slice_of(self.text, key_span);
        self.entries.push(Entry {
            section: self.sections.last().map(|section| section.name),
            key,
            key_span,
            value,
            quote,
            span,
            doubt,
        });
    }
}

/// The value without quotes and without a comment behind it.
fn ini_value(value: &str, from: usize, form: Form) -> (Span, Option<char>, Option<&'static str>) {
    let whole = Span::new(from, from + value.len());
    // color = #fff
    let is_start = |at: &usize| slice(value, 0, *at).ends_with([' ', '\t']) || *at == 0 && form == Form::Npm;
    let comment = value.match_indices([';', '#']).map(|(at, _)| at).find(is_start);
    if form == Form::Python {
        let doubt = "programs do not agree if the ; or # behind it starts a comment";
        return (whole, None, comment.map(|_| doubt));
    }
    if let Some(quote) = value.chars().next().filter(|first| matches!(first, '"' | '\''))
        && let Some(length) = slice(value, 1, value.len()).find(quote)
    {
        let behind = slice(value, length + 2, value.len()).trim_start();
        if behind.is_empty() || behind.starts_with([';', '#']) {
            let inside = Span::new(from + 1, from + 1 + length);
            let doubt = "npm takes the quotes as a part of the value if a comment is behind them";
            let has_doubt = form == Form::Npm && !behind.is_empty();
            return (inside, Some(quote), has_doubt.then_some(doubt));
        }
        return (
            whole,
            None,
            Some("programs do not agree on text behind the closing quote"),
        );
    }
    if value.ends_with('\\') && form == Form::Ini {
        return (
            whole,
            None,
            Some("only some programs go on with the next line after \\"),
        );
    }
    match comment {
        Some(at) => (Span::new(from, from + slice(value, 0, at).trim_end().len()), None, None),
        None => (whole, None, None),
    }
}

/// True for `a = b ; c`.
fn has_comment(text: &str, entry: &Entry) -> bool {
    let end = entry.value.map_or(0, |value| value.end as usize) + usize::from(entry.quote.is_some());
    let behind = slice(text, end, entry.span.end as usize).trim_start();
    entry.value.is_some() && behind.starts_with([';', '#'])
}

/// What stands before the key and between the key and its value.
fn around_key<'text>(text: &'text str, entry: &Entry) -> [&'text str; 2] {
    let key = entry.key_span;
    let value = entry.value.map_or(key.end, |value| value.start) as usize;
    let between = slice(text, key.end as usize, value).trim_end_matches(['"', '\'']);
    [slice(text, entry.span.start as usize, key.start as usize), between]
}

fn edit(span: Span, text: String) -> Edit {
    Edit { span, text }
}

fn slice_of(text: &str, span: Span) -> &str {
    slice(text, span.start as usize, span.end as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENV: Settings = Settings {
        form: Form::Env,
        has_passwords: true,
        has_all_lists: false,
        needs_proof: false,
    };
    const INI: Settings = Settings {
        form: Form::Ini,
        has_passwords: false,
        has_all_lists: false,
        needs_proof: false,
    };

    fn set(settings: Settings, text: &str, path: &str, value: &str) -> std::result::Result<String, &'static str> {
        let done = super::set(settings, text, &path.parse().unwrap(), value, false);
        done.map(|done| done.text).map_err(|problem| problem.code)
    }

    #[test]
    fn a_value_keeps_its_quotes_and_its_comment() {
        for (before, value, after) in [
            ("A=1", "2", "A=2"),
            ("A=1 # c\nC=3", "1\nB=2", "A='1\nB=2' # c\nC=3"),
            ("A = 1 # c\r\n", "2", "A = 2 # c\r\n"),
            ("A='1' # c", "b c", "A='b c' # c"),
            ("A='1'", "it's", "A=\"it's\""),
            ("A=\"1\nB=2\"\nC=3", "2", "A=\"2\"\nC=3"),
            ("A=# c", "2", "A=2"),
            ("A= # c", "2", "A=2 # c"),
        ] {
            assert_eq!(set(ENV, before, "A", value).as_deref(), Ok(after), "{before:?}");
        }
        for (before, value, after) in [
            ("[s]\na: 1 ; c", "2", "[s]\na: 2 ; c"),
            ("[s]\na = \"1\"", "b ; c", "[s]\na = \"b ; c\""),
            ("[s]\na =\nb = 1\n", "2", "[s]\na = 2\nb = 1\n"),
            (
                "[t]\na = 1\n[s]\nb = 1\n\n[u]\n",
                "2",
                "[t]\na = 1\n[s]\nb = 1\na = 2\n\n[u]\n",
            ),
        ] {
            assert_eq!(set(INI, before, "s.a", value).as_deref(), Ok(after), "{before:?}");
        }
    }

    #[test]
    fn a_line_that_programs_read_differently_is_refused() {
        for (settings, before, path, value, code) in [
            (ENV, "A=\"b\\\"c\"", "A", "2", "unsure-value"),
            (ENV, "A=b\\\nc", "A", "2", "unsure-value"),
            (ENV, "A=1", "A", "'\"", "no-form"),
            (ENV, "A=1", "A", "1\rB=2", "no-form"),
            (INI, "[s]\na = 1", "s.a", "1\nb = 2", "no-form"),
            (ENV, "A='1\nB=2", "B", "2", "broken-line"),
            (INI, "[s]\na = 1", "s.a", "b ; c", "no-form"),
            (INI, "[s]\na = 1", "s.a", "b \"c\"", "no-form"),
            (INI, "[s]\nb = 1\n  a = 2", "s.a", "3", "unsure-value"),
            (INI, "[s]\na.b = 1\n[s.a]\nb = 2", "s.a.b", "3", "wrong-path"),
        ] {
            assert_eq!(set(settings, before, path, value), Err(code), "{before:?}");
        }
    }
}
