//! Files with a `key = value` on each line, such as `.env` and `app.ini`.
//!
//! Programs read them in different ways. A line is changed only if the usual programs agree on the new one.

mod names;
mod tree;

pub use names::is_env_example;
pub use tree::parse_settings;
pub(crate) use tree::{delete, delete_on_line, meaning, rename, rename_on_line, set, show, value};

use crate::change::{Edit, apply};
use crate::lines::{blanks_before, first_break, line_end, next_line, skip_blanks, slice, text_start};
use crate::path::Path;
use crate::problem::{Note, Problem, Result};
use crate::proof::MISTAKE;
use crate::text::{Lines, Span};

/// How a file with a `key = value` on each line is read.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Settings {
    form: Form,
    has_passwords: bool,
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
        if self.is_env() { "a .env file" } else { "an INI file" }
    }

    /// A name that every program can read.
    fn is_usual_name(self, name: &str) -> bool {
        let is_letter = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
        let is_number = |name: &str| name.starts_with(|first: char| first.is_ascii_digit());
        let other: &[u8] = match self.form {
            Form::Env => return !name.is_empty() && name.bytes().all(is_letter) && !is_number(name),
            Form::Ini | Form::Python => b"-.",
            Form::Npm => b"-.:/@[]",
        };
        !name.is_empty() && name.bytes().all(|byte| is_letter(byte) || other.contains(&byte)) && !name.starts_with('[')
    }

    /// `Port` and `port` are the same key for Python and git.
    fn is_same_name(self, one: &str, two: &str) -> bool {
        one == two || matches!(self.form, Form::Ini | Form::Python) && one.eq_ignore_ascii_case(two)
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
            _ => None,
        }
    }

    /// Sets one value and leaves every other byte as it is. No problem and no note has a value in it.
    pub fn set(self, text: &str, path: &Path, value: &str, creates: bool) -> Result<(String, Vec<Note>)> {
        let reading = self.read(text)?;
        let name = name_of(path)?;
        let (edit, mut notes, at) = match reading.find(&name)? {
            Some(entry) => {
                let at = reading.entries.iter().position(|other| other.span == entry.span);
                let (edit, notes) = self.replace(&reading, entry, &name, value)?;
                (edit, notes, at)
            }
            None => {
                let (edit, notes) = self.add(&reading, path, &name, value, creates)?;
                (edit, notes, None)
            }
        };
        let after = apply(text, std::slice::from_ref(&edit))?;
        self.prove(&reading, &after, (&name, value), at)?;
        if after == text {
            notes.clear();
        }
        Ok((after, notes))
    }

    fn replace(self, reading: &Reading, entry: &Entry, name: &str, value: &str) -> Result<(Edit, Vec<Note>)> {
        let stop = |doubt: &str| {
            let message = format!("{name} cannot be changed safely: {doubt}");
            Problem::new("unsure-value", message, BY_HAND).at(reading.place(entry.span))
        };
        if let Some(doubt) = entry.doubt {
            return Err(stop(doubt));
        }
        let Some(span) = entry.value else {
            return Err(stop("the line has no ="));
        };
        let comment = (self.form == Form::Ini && has_comment(reading.text, entry)).then(|| Note::new(COMMENT));
        let comment = comment.map(|note| note.at(reading.place(entry.span)));
        if let Some(quote) = entry.quote
            && self.fits(value, Some(quote))
        {
            return Ok((edit(span, value.to_string()), comment.into_iter().collect()));
        }
        let (written, mut notes) = self.written(name, value)?;
        if entry.quote.is_some() {
            notes.clear();
        }
        notes.extend(comment);
        let around = usize::from(entry.quote.is_some());
        let whole = Span::new(span.start as usize - around, span.end as usize + around);
        // A= and then a comment
        let gap = if span.is_empty() && slice(reading.text, span.end as usize, whole.end as usize + 1) == "#" {
            " "
        } else {
            ""
        };
        // name =
        let before = slice(reading.text, 0, whole.start as usize);
        let is_wide = !self.is_env() && (before.ends_with(" =") || before.ends_with(" :"));
        let start = if is_wide && !written.is_empty() { " " } else { "" };
        Ok((edit(whole, format!("{start}{written}{gap}")), notes))
    }

    fn add(self, reading: &Reading, path: &Path, name: &str, value: &str, creates: bool) -> Result<(Edit, Vec<Note>)> {
        let (written, mut notes) = self.written(name, value)?;
        notes.push(Note::new(format!("{name} is a new key")));
        let text = reading.text;
        let newline = first_break(text);
        let (section, key) = reading.home(self, path, name, creates)?;
        if !self.is_usual_name(key) {
            let message = format!("{name} is no name that every program can read");
            return Err(Problem::new("wrong-key", message, "a name has letters, digits and _"));
        }
        let beside: Vec<&Entry> = reading
            .entries
            .iter()
            .filter(|entry| entry.section == section)
            .collect();
        if beside
            .last()
            .is_some_and(|entry| slice_of(text, entry.span).trim_end().ends_with('\\'))
            && matches!(self.form, Form::Env | Form::Ini)
        {
            let message = format!("{name} has no safe place, the line before ends with \\");
            return Err(Problem::new("unsure-value", message, BY_HAND));
        }
        let is_inside = |line: &str| {
            let rest = line.trim_start().strip_prefix(key).map(str::trim_start);
            rest.is_some_and(|rest| rest.starts_with(['=', ':']))
        };
        if beside
            .iter()
            .any(|entry| slice_of(text, entry.span).lines().skip(1).any(is_inside))
            && self.form == Form::Ini
        {
            let message = format!("some programs find {name} in a value with more than one line");
            return Err(Problem::new("unsure-value", message, BY_HAND));
        }
        if let Some(other) = beside.iter().find(|entry| self.is_same_name(entry.key, key)) {
            let message = format!(
                "there is {} already, and many programs do not see upper and lower case",
                other.key
            );
            return Err(Problem::new("double-key", message, BY_HAND).at(reading.place(other.span)));
        }
        let header = section.and_then(|name| reading.sections.iter().rfind(|section| section.name == name));
        let at = match (self.form, beside.last(), header) {
            (Form::Env, ..) => text.len(),
            (_, Some(last), _) => last.span.end as usize,
            (_, None, Some(header)) => header.end,
            (_, None, None) => text.len(),
        };
        let line = match beside.iter().rev().find(|entry| entry.value.is_some()) {
            Some(like) => {
                let [before, between] = around_key(text, like);
                let between = if self.is_env() { "=" } else { between };
                format!("{before}{key}{between}{written}")
            }
            None if matches!(self.form, Form::Env | Form::Npm) => format!("{key}={written}"),
            None => format!("{key} = {written}"),
        };
        let mut added = String::new();
        if at > text_start(text) && !slice(text, 0, at).ends_with(['\n', '\r']) {
            added.push_str(newline);
        }
        if header.is_none()
            && let Some(section) = section
        {
            let gap = if text.trim().is_empty() { "" } else { newline };
            added.push_str(&format!("{gap}[{section}]{newline}"));
        }
        added.push_str(&line);
        added.push_str(newline);
        Ok((edit(Span::new(at, at), added), notes))
    }

    /// True if all usual programs read the same value.
    fn fits(self, value: &str, quote: Option<char>) -> bool {
        // a key file has several lines, and the packages for .env read them in quotes
        let has_lines = self.is_env() && quote.is_some();
        let is_quiet = !value
            .chars()
            .any(|letter| letter.is_control() && !(has_lines && letter == '\n'));
        is_quiet
            && match (self.form, quote) {
                (Form::Env, None) => value
                    .chars()
                    .all(|letter| letter.is_alphanumeric() || "_-./:@%+,=".contains(letter)),
                (Form::Env, Some('\'')) => !value.contains(['\'', '\\']),
                (Form::Env, Some('"')) => !value.contains(['"', '\\', '$', '`']),
                (Form::Env, Some(_)) => false,
                (Form::Python, _) => {
                    // ` #` is a comment for tox and pytest, and a part of the value for all others
                    let has_blank = |at: usize| self.has_passwords || slice(value, 0, at).ends_with([' ', '\t']);
                    let mut signs = value.match_indices([';', '#']);
                    value.trim() == value && (self.has_passwords || !signs.any(|(at, _)| at == 0 || has_blank(at)))
                }
                (Form::Ini | Form::Npm, None) => {
                    value.trim() == value
                        && !value.contains([';', '#', '"'])
                        && !value.starts_with(['\'', '`'])
                        && !value.ends_with('\\')
                }
                (Form::Ini | Form::Npm, Some(quote)) => !value.contains([quote, '\\']),
            }
    }

    fn written(self, name: &str, value: &str) -> Result<(String, Vec<Note>)> {
        if self.fits(value, None) {
            return Ok((value.to_string(), Vec::new()));
        }
        if !self.is_env() && value.contains(['\n', '\r']) {
            let message = format!("the new value of {name} has more than one line, and programs read that differently");
            return Err(Problem::new("no-form", message, "write it by hand"));
        }
        if !self.is_env() {
            let message = format!("programs do not agree how the new value of {name} is written");
            let hint = if self.form == Form::Python {
                "some of them start a comment at a # or ; behind a blank"
            } else {
                "write it in quotes by hand if your program knows them, then set keeps the quotes"
            };
            return Err(Problem::new("no-form", message, hint));
        }
        let quote = ['\'', '"'].into_iter().find(|quote| self.fits(value, Some(*quote)));
        let Some(quote) = quote else {
            let message = format!("programs do not agree how the new value of {name} is written");
            return Err(Problem::new(
                "no-form",
                message,
                "write it by hand as your program needs it",
            ));
        };
        let note = "the new value needs quotes, and docker run --env-file takes them as a part of it";
        Ok((format!("{quote}{value}{quote}"), vec![Note::new(note)]))
    }

    /// Reads the new text again. Only the wanted value may be different.
    fn prove(self, before: &Reading, text: &str, (name, value): (&str, &str), changed: Option<usize>) -> Result<()> {
        let failed = || {
            Problem::new(
                "other-data",
                "something outside of the change would be different",
                MISTAKE,
            )
        };
        let after = self.read(text).map_err(|_| failed())?;
        let is_new =
            |entry: &Entry| entry.is_named(name) && entry.value.map(|span| slice_of(text, span)) == Some(value);
        let place = after.entries.iter().position(is_new).ok_or_else(failed)?;
        let line = |reading: &Reading, entry: &Entry| {
            let line = slice_of(reading.text, entry.span).trim_end().to_string();
            (entry.section.map(str::to_string), entry.key.to_string(), line)
        };
        let others = |reading: &Reading, left_out: Option<usize>| {
            let others = reading
                .entries
                .iter()
                .enumerate()
                .filter(|(number, _)| Some(*number) != left_out);
            others.map(|(_, entry)| line(reading, entry)).collect::<Vec<_>>()
        };
        let is_same =
            changed.is_none_or(|changed| changed == place) && others(before, changed) == others(&after, Some(place));
        if is_same { Ok(()) } else { Err(failed()) }
    }

    fn read(self, text: &str) -> Result<Reading<'_>> {
        let mut reading = Reading {
            text,
            entries: Vec::new(),
            sections: Vec::new(),
            includes: Vec::new(),
            useless: Vec::new(),
        };
        let mut at = text_start(text);
        while at < text.len() {
            at = if self.is_env() {
                reading.env_line(at)?
            } else {
                reading.ini_line(at, self.form)?
            };
        }
        Ok(reading)
    }
}

impl Entry<'_> {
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
    fn place(&self, span: Span) -> crate::text::Place {
        Lines::new(self.text).place(self.text, span.start as usize)
    }

    fn broken<T>(&self, at: usize, message: &str) -> Result<T> {
        let place = Lines::new(self.text).place(self.text, at);
        Err(Problem::new("broken-line", message, PASSWORDS).at(place))
    }

    fn find(&self, name: &str) -> Result<Option<&Entry<'text>>> {
        let mut found = self.entries.iter().filter(|entry| entry.is_named(name));
        let first = found.next();
        if let (Some(first), Some(second)) = (first, found.next()) {
            let (first, second) = (self.place(first.span).line, self.place(second.span).line);
            let message = format!("{name} is there twice, on line {first} and on line {second}");
            let hint = match name.ends_with("[]") {
                true => "names with [] are a list, change it by hand",
                false => "delete one of the two lines",
            };
            return Err(Problem::new("double-key", message, hint));
        }
        Ok(first)
    }

    /// The section and the name of a new key. A dot can be in both.
    fn home<'name>(
        &self,
        settings: Settings,
        path: &Path,
        name: &'name str,
        creates: bool,
    ) -> Result<(Option<&'name str>, &'name str)>
    where
        'text: 'name,
    {
        if settings.is_env() {
            return Ok((None, name));
        }
        let fitting = self.sections.iter().filter_map(|section| {
            let key = name.strip_prefix(section.name)?.strip_prefix('.')?;
            Some((Some(section.name), key))
        });
        if let Some(home) = fitting.max_by_key(|(section, _)| section.map(str::len)) {
            return Ok(home);
        }
        if path.steps().len() == 1 {
            let has_own = self.entries.iter().any(|entry| entry.section.is_none());
            if self.sections.is_empty() || has_own || settings.form == Form::Npm {
                return Ok((None, name));
            }
            let message = format!("{name} has no section, and all keys of this file have one");
            return Err(Problem::new("no-section", message, "write the path as section.key"));
        }
        match name.rsplit_once('.') {
            Some((section, key)) if creates => Ok((Some(section), key)),
            _ => {
                // the program knows how --create is written
                let message = format!("there is no section for {name}. The rest of the path is missing too");
                Err(Problem::new("missing-steps", message, ""))
            }
        }
    }

    fn env_line(&mut self, start: usize) -> Result<usize> {
        let (end, next) = (line_end(self.text, start), next_line(self.text, start));
        let line = slice(self.text, start, end);
        let content = line.trim_start();
        if content.is_empty() || content.starts_with('#') {
            return Ok(next);
        }
        let named = match content.strip_prefix("export") {
            Some(rest) if rest.starts_with([' ', '\t']) => rest.trim_start(),
            _ => content,
        };
        let is_key = |letter: char| letter.is_alphanumeric() || matches!(letter, '_' | '-' | '.');
        let length = named.find(|letter| !is_key(letter)).unwrap_or(named.len());
        let (key, rest) = named.split_at(length);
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

    fn quoted(&mut self, key: Span, start: usize, from: usize, quote: char) -> Result<usize> {
        let inside = from + 1;
        let rest = slice(self.text, inside, self.text.len());
        let mut letters = rest.char_indices();
        let mut has_escape = false;
        let stop = loop {
            match letters.next() {
                None => return self.broken(from, "a quote at the start of a value is never closed"),
                Some((_, '\\')) => has_escape |= letters.next().is_some_and(|(_, letter)| letter == quote),
                Some((at, letter)) if letter == quote => break inside + at,
                Some(_) => {}
            }
        };
        let (end, next) = (line_end(self.text, stop + 1), next_line(self.text, stop + 1));
        let behind = slice(self.text, stop + 1, end).trim_start();
        let doubt = if !behind.is_empty() && !behind.starts_with('#') {
            Some("programs do not agree on text behind the closing quote")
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
        if ["<<<<<<<", "=======", ">>>>>>>"]
            .iter()
            .any(|mark| content.starts_with(mark))
            || content.starts_with('=')
        {
            self.useless.push(Span::new(start, end));
            return Ok(next);
        }
        let is_after_backslash =
            |last: &Entry| last.span.end as usize == start && slice_of(self.text, last.span).trim_end().ends_with('\\');
        let goes_on = form == Form::Ini && self.entries.last().is_some_and(is_after_backslash);
        let goes_on = goes_on.then_some("only some programs go on with the next line after \\");
        let signs: &[char] = if form == Form::Npm { &['='] } else { &['=', ':'] };
        let Some(length) = content.find(signs) else {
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
    let is_start = |at: &usize| slice(value, 0, *at).ends_with([' ', '\t']);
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
            return (inside, Some(quote), None);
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

fn name_of(path: &Path) -> Result<String> {
    let keys: Option<Vec<&str>> = path.steps().iter().map(|step| step.as_key()).collect();
    let name = keys.map(|keys| keys.join(".")).filter(|name| !name.is_empty());
    name.ok_or_else(|| {
        Problem::new(
            "wrong-path",
            "this file has only names, no lists",
            "write the path as section.key",
        )
    })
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
    };
    const INI: Settings = Settings {
        form: Form::Ini,
        has_passwords: false,
    };

    fn set(settings: Settings, text: &str, path: &str, value: &str) -> std::result::Result<String, &'static str> {
        let done = settings.set(text, &path.parse().unwrap(), value, false);
        done.map(|(text, _)| text).map_err(|problem| problem.code)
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
            ("A= # c", "2", "A= 2 # c"),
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
            (INI, "[s]\na.b = 1\n[s.a]\nb = 2", "s.a.b", "3", "double-key"),
        ] {
            assert_eq!(set(settings, before, path, value), Err(code), "{before:?}");
        }
    }
}
