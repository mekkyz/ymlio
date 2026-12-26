//! Changes in `.env` and INI files.

use super::bash::note_open_quote;
use super::tree::{is_at, parse_settings, parts_of};
use super::{BY_HAND, COMMENT, Entry, Form, Reading, Section, Settings, around_key, edit, git, has_comment, slice_of};
use crate::change::{Action, Change, Edit, apply};
use crate::editor::Done;
use crate::expected::Checked;
use crate::find::Found;
use crate::lines::{first_break, line_start_of_text, next_line, slice, text_start};
use crate::path::{Path, Step};
use crate::problem::{Advice, Note, Problem, Result};
use crate::proof::mistake;
use crate::suggest::path_of;
use crate::text::Span;
use crate::tree::{Kind, NodeId, Tree};

/// A text with its tree and with its lines.
pub(super) struct Open<'text> {
    pub(super) settings: Settings,
    pub(super) text: &'text str,
    tree: Tree<'text>,
    pub(super) reading: Reading<'text>,
}

/// What a path leads to.
enum Target {
    Section,
    /// The numbers of the entries. A list has several.
    Entries(Vec<usize>),
}

pub(crate) fn set(settings: Settings, text: &str, path: &Path, value: &str, creates: bool) -> Result<Done> {
    let open = Open::new(settings, text)?;
    let path = &open.exact(path)?;
    let (edit, mut notes, changed) = open.set(path, value, creates)?;
    let after = apply(text, std::slice::from_ref(&edit))?;
    open.prove(&after, path, value, changed)?;
    if after == text {
        notes.clear();
    } else {
        notes.extend(note_open_quote(&open, &name_of(path), edit.span.start as usize));
    }
    let action = if changed.is_none() {
        Action::Add
    } else {
        Action::Replace
    };
    done(settings, after, change(path, action(value.to_string())), notes)
}

pub(crate) fn delete(settings: Settings, text: &str, path: &Path) -> Result<Done> {
    let open = Open::new(settings, text)?;
    let path = &open.exact(path)?;
    match open.target(path)? {
        Target::Section => delete_section(&open, path),
        Target::Entries(entries) => delete_entries(&open, path, &entries),
    }
}

/// The key on a line, also if it is there twice.
pub(crate) fn delete_on_line(settings: Settings, text: &str, line: usize) -> Result<Done> {
    let open = Open::new(settings, text)?;
    if let Some(section) = open.section_on_line(line) {
        return delete_section(&open, &open.path_of_section(section));
    }
    let at = open.entry_on_line(line)?;
    delete_entries(&open, &open.path_of_entry(at), &[at])
}

pub(crate) fn rename(settings: Settings, text: &str, paths: &[(usize, Path)], name: &str) -> Result<Done> {
    let (mut text, mut changes, mut notes) = (text.to_string(), Vec::new(), Vec::new());
    // the lines stay where they are, so one after the other works
    for (_, path) in paths {
        let open = Open::new(settings, &text)?;
        let path = &open.exact(path)?;
        let done = match open.target(path)? {
            Target::Section => rename_section(&open, path, name)?,
            Target::Entries(entries) => rename_entries(&open, path, &entries, name)?,
        };
        text = done.text;
        changes.extend(done.changes);
        notes.extend(done.notes);
    }
    done(settings, text, changes, notes)
}

/// The key on a line, also if it is there twice.
pub(crate) fn rename_on_line(settings: Settings, text: &str, line: usize, name: &str) -> Result<Done> {
    let open = Open::new(settings, text)?;
    if let Some(section) = open.section_on_line(line) {
        return rename_section(&open, &open.path_of_section(section), name);
    }
    let at = open.entry_on_line(line)?;
    rename_entries(&open, &open.path_of_entry(at), &[at], name)
}

fn change(path: &Path, action: Action) -> Vec<Change> {
    vec![Change {
        document: 0,
        path: path.clone(),
        action,
    }]
}

fn done(settings: Settings, text: String, changes: Vec<Change>, notes: Vec<Note>) -> Result<Done> {
    let tree = parse_settings(&text, settings).valid()?;
    let nodes = tree.first_root().map_or(0, |root| tree.below(root).count());
    let checked = Checked {
        nodes,
        comments: tree.all_comments().len(),
    };
    Ok(Done {
        checked,
        changes,
        notes,
        text,
    })
}

/// The keys with a dot between them and without quotes, for a message.
fn name_of(path: &Path) -> String {
    let mut name = String::new();
    for step in path.steps() {
        match step.as_key() {
            Some(key) if name.is_empty() => name.push_str(key),
            Some(key) => name.extend([".", key]),
            None => name.push_str(&Path::from_iter([step.clone()]).to_string()),
        }
    }
    name
}

impl<'text> Open<'text> {
    fn new(settings: Settings, text: &'text str) -> Result<Open<'text>> {
        Ok(Open {
            settings,
            text,
            tree: parse_settings(text, settings).valid()?,
            reading: settings.read(text)?,
        })
    }

    /// The path with the names as they are in the file.
    fn exact(&self, path: &Path) -> Result<Path> {
        let steps: Vec<&Step> = path.steps().iter().collect();
        let path = self.tree.path_in_settings(&steps).unwrap_or_else(|| path.clone());
        let is_key = |step: &&Step| step.as_key().is_some();
        let keys = path.steps().iter().take_while(is_key).count();
        let most = match self.settings.form {
            Form::Env => 1,
            Form::Git => 3,
            _ => 2,
        };
        let is_right = (1..=most).contains(&keys) && path.steps().len() <= keys + 1;
        if is_right {
            return Ok(path);
        }
        let (message, hint) = match self.settings.form {
            Form::Env => (
                "a .env file has only names, and nothing is below a name",
                "write one name such as PORT",
            ),
            Form::Git => (
                "a config file of git has only sections with keys in them",
                "write a path such as remote.origin.url",
            ),
            _ => (
                "an INI file has only sections with keys in them",
                "write a path such as server.port",
            ),
        };
        Err(Problem::new("wrong-path", message, hint))
    }

    fn target(&self, path: &Path) -> Result<Target> {
        let found = self.tree.find(0, path)?;
        let entries = match self.tree.node(found.value).kind {
            Kind::Map => return Ok(Target::Section),
            Kind::List => self.tree.children(found.value).collect(),
            _ => vec![found.value],
        };
        Ok(Target::Entries(
            entries.into_iter().filter_map(|value| self.entry_of(value)).collect(),
        ))
    }

    /// The number of the entry with this value.
    fn entry_of(&self, value: NodeId) -> Option<usize> {
        let start = self.tree.node(value).span.start;
        self.reading.entries.iter().position(|entry| is_at(entry, start))
    }

    fn entry_on_line(&self, line: usize) -> Result<usize> {
        let is_here = |entry: &Entry| {
            let first = self.reading.place(entry.span).line;
            let count = slice_of(self.text, entry.span).lines().count().max(1);
            (first..first + count).contains(&line)
        };
        let at = self.reading.entries.iter().position(is_here);
        at.ok_or_else(|| Problem::new("no-such-line", format!("there is no name on line {line}"), ""))
    }

    fn section_on_line(&self, line: usize) -> Option<&Section<'text>> {
        let is_here = |section: &&Section| self.reading.place(section.name_span).line == line;
        self.reading.sections.iter().find(is_here)
    }

    fn path_of_section(&self, section: &Section) -> Path {
        let names = self.settings.names_of(section.name).into_iter();
        names.map(|(_, name)| Step::Key(name)).collect()
    }

    fn path_of_entry(&self, at: usize) -> Path {
        let root = self.tree.first_root();
        let mut nodes = root.into_iter().flat_map(|root| self.tree.below(root));
        let value = nodes.find(|id| {
            let is_key = || {
                self.tree
                    .parent(*id)
                    .is_some_and(|map| self.tree.entries(map).any(|(key, _)| key == *id))
            };
            !self.tree.node(*id).is_collection() && self.entry_of(*id) == Some(at) && !is_key()
        });
        value.map_or_else(Path::default, |value| path_of(&self.tree, value))
    }

    fn is_same_section(&self, one: Option<&str>, two: Option<&str>) -> bool {
        one == two || self.settings.id_of_section(one) == self.settings.id_of_section(two)
    }

    /// True if another entry has the same key in the same section.
    fn has_twin(&self, at: usize) -> bool {
        let Some(own) = self.reading.entries.get(at) else {
            return false;
        };
        let key = self.settings.id_of_key(own.key);
        let mut entries = self.reading.entries.iter().enumerate();
        entries.any(|(number, entry)| {
            number != at
                && self.settings.id_of_key(entry.key) == key
                && self.is_same_section(own.section, entry.section)
        })
    }

    /// The edit, and the number of the entry that it changes, or `None` for a new one.
    fn set(&self, path: &Path, value: &str, creates: bool) -> Result<(Edit, Vec<Note>, Option<usize>)> {
        let list = match path.split_last() {
            Some((list, Step::NewItem)) => Some(list),
            _ => None,
        };
        let place = list.as_ref().unwrap_or(path);
        let found = match (self.tree.find(0, place), place.steps()) {
            (Ok(found), _) => Some(found),
            // home = 1 beside [home]
            (Err(problem), [around @ .., Step::Key(key)]) if problem.code == "double-key" => {
                let map = self.tree.find(0, &around.iter().cloned().collect())?.value;
                Some(self.tree.key_beside_section(map, key).ok_or(problem)?)
            }
            (Err(problem), steps) => {
                let is_new = problem.is_missing() && steps.last().is_some_and(|step| step.as_key().is_some());
                if !is_new {
                    return Err(problem);
                }
                None
            }
        };
        let name = name_of(path);
        let Some(Found { value: id, .. }) = found else {
            let (edit, notes) = self.add(place, value, creates)?;
            return Ok((edit, notes, None));
        };
        match self.tree.node(id).kind {
            Kind::Map => {
                let message = format!("{path} is a section, and a section has no value of its own");
                Err(Problem::new("whole-section", message, "name a key in it"))
            }
            Kind::List if list.is_some() => {
                let last = self.tree.children(id).last().and_then(|last| self.entry_of(last));
                let last = last.and_then(|last| self.reading.entries.get(last));
                let last = last.ok_or_else(|| Problem::new("no-such-item", format!("{name} is empty"), ""))?;
                let (edit, notes) = self.add_behind(last, &name, value)?;
                Ok((edit, notes, None))
            }
            Kind::List => {
                let message = format!("{name} is a list, and only one line of it can get a value");
                let hint = format!(
                    "{} is the first one, and {} a new one",
                    place.join(Step::Index(0)),
                    place.join(Step::NewItem)
                );
                Err(Problem::new("whole-list", message, hint))
            }
            // git takes one more line for every key
            Kind::Scalar if list.is_some() && self.settings.form == Form::Git => {
                let entry = self.entry_of(id).and_then(|at| self.reading.entries.get(at));
                let (edit, notes) = self.add_behind(entry.ok_or_else(other_data)?, &name, value)?;
                Ok((edit, notes, None))
            }
            // a scalar has no items
            _ if list.is_some() => Err(self
                .tree
                .find(0, path)
                .err()
                .unwrap_or_else(|| Problem::new("not-a-list", name, ""))),
            _ => {
                let entry = self.entry_of(id);
                let entry = entry.and_then(|at| Some((at, self.reading.entries.get(at)?)));
                let (at, entry) =
                    entry.ok_or_else(|| Problem::new("no-such-key", format!("there is no {name}"), ""))?;
                self.reading.check_entry(entry)?;
                if self.settings.is_env() {
                    self.check_end(at, false)?;
                }
                let (edit, notes) = self.replace(entry, &name, value)?;
                Ok((edit, notes, Some(at)))
            }
        }
    }

    fn replace(&self, entry: &Entry, name: &str, value: &str) -> Result<(Edit, Vec<Note>)> {
        let stop = |doubt: &str| {
            let message = format!("{name} cannot be changed safely: {doubt}");
            Problem::new("unsure-value", message, BY_HAND).at(self.reading.place(entry.span))
        };
        if let Some(doubt) = entry.doubt {
            return Err(self.open_quote(entry, name).unwrap_or_else(|| stop(doubt)));
        }
        let is_git = self.settings.form == Form::Git;
        if let Some(span) = entry.value.filter(|span| span.is_empty() && value.is_empty()) {
            return Ok((edit(span, String::new()), Vec::new()));
        }
        let Some(span) = entry.value else {
            if !is_git {
                return Err(stop("the line has no ="));
            }
            let (written, notes) = self.settings.written(name, value)?;
            let end = entry.key_span.end as usize;
            return Ok((edit(Span::new(end, end), format!(" = {written}")), notes));
        };
        if is_git && git::is_quoted(slice_of(self.text, span)) {
            let written = git::written(value, true).ok_or_else(|| no_form(name))?;
            return Ok((edit(span, written), Vec::new()));
        }
        let comment = (self.settings.form == Form::Ini && has_comment(self.text, entry)).then(|| Note::new(COMMENT));
        let comment = comment.or_else(|| self.note_replaced(entry, slice_of(self.text, span)));
        let comment = comment.map(|note| note.at(self.reading.place(entry.span)));
        let around = usize::from(entry.quote.is_some());
        let start = span.start as usize - around;
        let key_end = entry.key_span.end as usize;
        // bash shows the value of "A= value" and "export A = value" in its error, because it takes it for a command or a name
        let is_exported = slice(self.text, entry.span.start as usize, key_end)
            .trim_start()
            .strip_prefix("export")
            .is_some_and(|rest| rest.starts_with([' ', '\t']));
        let (start, sign) = match slice(self.text, key_end, start) {
            _ if !self.settings.is_env() => (start, ""),
            between if between.starts_with('=') => (key_end + 1, ""),
            _ if is_exported => (key_end, "="),
            _ => (start, ""),
        };
        let whole = Span::new(start, span.end as usize + around);
        if let Some(quote) = entry.quote
            && self.settings.fits(value, Some(quote))
        {
            return Ok((
                edit(whole, format!("{sign}{quote}{value}{quote}")),
                comment.into_iter().collect(),
            ));
        }
        let (mut written, mut notes) = self.settings.written(name, value)?;
        if written.is_empty() && self.settings.is_env() && has_comment(self.text, entry) {
            // Docker Compose would take the comment for the value
            written = "''".into();
        }
        if written.is_empty() && self.settings.form == Form::Ini && has_comment(self.text, entry) {
            return Err(stop(
                "some programs would take the comment for its value if it is empty",
            ));
        }
        if entry.quote.is_some() {
            notes.clear();
        }
        notes.extend(comment);
        // A= and then a comment
        let behind = slice(self.text, whole.end as usize, self.text.len());
        let has_semicolon = matches!(self.settings.form, Form::Git | Form::Npm);
        let gap = if span.is_empty() && (behind.starts_with('#') || has_semicolon && behind.starts_with(';')) {
            " "
        } else {
            ""
        };
        // name =
        let before = slice(self.text, 0, whole.start as usize);
        let is_wide = !self.settings.is_env() && (before.ends_with(" =") || before.ends_with(" :"));
        let start = if is_wide && !written.is_empty() { " " } else { sign };
        Ok((edit(whole, format!("{start}{written}{gap}")), notes))
    }

    /// The problem with a value in quotes that programs do not agree on, if it goes over several lines.
    fn open_quote(&self, entry: &Entry, name: &str) -> Option<Problem> {
        let value = entry
            .value
            .filter(|_| self.settings.is_env() && entry.quote.is_some())?;
        let (first, last) = (self.reading.place(entry.span).line, self.last_line(value));
        let doubt = entry.doubt.filter(|_| last > first)?;
        let message =
            format!("{name} cannot be changed safely: its quote is open from line {first} to line {last}, and {doubt}");
        Some(Problem::new("unsure-value", message, BY_HAND))
    }

    fn last_line(&self, value: Span) -> usize {
        let end = value.end as usize;
        self.reading.place(Span::new(end, end)).line
    }

    /// What goes with the old value, and could be something else for somebody.
    fn note_replaced(&self, entry: &Entry, old: &str) -> Option<Note> {
        if let Some(value) = entry.value.filter(|_| entry.has_other_name(self.text)) {
            let last = self.last_line(value);
            return Some(Note::new(format!(
                "the old value went on to line {last}, also over a line that looks like another name"
            )));
        }
        let signs: &[char] = match self.settings.form {
            Form::Env => &['#'],
            Form::Ini | Form::Npm => &['#', ';'],
            Form::Python | Form::Git => return None,
        };
        let sign = old
            .chars()
            .find(|letter| signs.contains(letter))
            .filter(|_| entry.quote.is_none())?;
        Some(Note::new(format!(
            "some programs start a comment at the {sign} in the old value, and it is gone too"
        )))
    }

    /// One more line behind the last one of a list.
    fn add_behind(&self, last: &Entry, name: &str, value: &str) -> Result<(Edit, Vec<Note>)> {
        self.check_line_before(last, name)?;
        let (written, notes) = self.settings.written(name, value)?;
        let at = last.span.end as usize;
        let line = format!("{}{written}", self.beginning_like(last, last.key));
        Ok((edit(Span::new(at, at), self.as_line(at, &line)), notes))
    }

    fn check_line_before(&self, last: &Entry, name: &str) -> Result<()> {
        let ends_open = slice_of(self.text, last.span).trim_end().ends_with('\\');
        let is_open = match self.settings.form {
            Form::Env | Form::Ini => ends_open,
            Form::Python | Form::Npm => false,
            Form::Git => last.doubt.is_some(),
        };
        if is_open {
            let message = format!("{name} has no safe place, the line before ends with \\");
            return Err(Problem::new("unsure-value", message, BY_HAND));
        }
        Ok(())
    }

    /// The part of a line in front of its value, with the blanks of another entry.
    fn beginning_like(&self, like: &Entry, key: &str) -> String {
        let [before, between] = around_key(self.text, like);
        let between = match like.value {
            _ if self.settings.is_env() => "=",
            Some(_) => between,
            None => " = ",
        };
        format!("{before}{key}{between}")
    }

    fn as_line(&self, at: usize, line: &str) -> String {
        let newline = first_break(self.text);
        let is_open = at > text_start(self.text) && !slice(self.text, 0, at).ends_with(['\n', '\r']);
        format!("{}{line}{newline}", if is_open { newline } else { "" })
    }

    /// A key that is not there yet, at the end of its section.
    fn add(&self, path: &Path, value: &str, creates: bool) -> Result<(Edit, Vec<Note>)> {
        let (settings, reading, text) = (self.settings, &self.reading, self.text);
        let name = name_of(path);
        reading.check_new_name(&name)?;
        let (written, mut notes) = settings.written(&name, value)?;
        notes.push(Note::new(format!("{name} is a new key")));
        let (section, key) = self.home(path, creates)?;
        if !settings.is_usual_name(key) {
            let (reader, sign) = match settings.form {
                Form::Git => ("git", "-"),
                _ => ("every program", "_"),
            };
            let message = format!("{name} is no name that {reader} can read");
            let hint = format!("a name has letters, digits and {sign}");
            return Err(Problem::new("wrong-key", message, hint));
        }
        let section = section.as_deref();
        let is_beside = |entry: &&Entry| self.is_same_section(entry.section, section);
        let beside: Vec<&Entry> = reading.entries.iter().filter(is_beside).collect();
        if let Some(last) = beside.last() {
            self.check_line_before(last, &name)?;
        }
        let is_inside = |line: &str| {
            let rest = line.trim_start().strip_prefix(key).map(str::trim_start);
            rest.is_some_and(|rest| rest.starts_with(['=', ':']))
        };
        let mut beside_lines = beside
            .iter()
            .flat_map(|entry| slice_of(text, entry.span).lines().skip(1));
        if settings.form == Form::Ini && beside_lines.any(is_inside) {
            let message = format!("some programs find {name} in a value with more than one line");
            return Err(Problem::new("unsure-value", message, BY_HAND));
        }
        if let Some(other) = beside.iter().find(|entry| settings.is_same_name(entry.key, key)) {
            let message = format!(
                "there is {} already, and many programs do not see upper and lower case",
                other.key
            );
            return Err(Problem::new("double-key", message, BY_HAND).at(reading.place(other.span)));
        }
        let is_header = |header: &&Section| section.is_some() && self.is_same_section(Some(header.name), section);
        let header = reading.sections.iter().rfind(is_header);
        let at = match (settings.form, beside.last(), header) {
            (Form::Env, ..) => text.len(),
            (_, Some(last), _) => last.span.end as usize,
            (_, None, Some(header)) => header.end,
            (Form::Npm, ..) if section.is_none() => reading.sections.first().map_or(text.len(), |first| first.start),
            (_, None, None) => text.len(),
        };
        if let Some(last) = reading.entries.last().filter(|_| at == text.len()) {
            self.check_line_before(last, &name)?;
        }
        let beginning = match beside.iter().rev().find(|entry| entry.value.is_some()) {
            Some(like) if settings.is_env() => self.beginning_like(like, key),
            Some(like) => {
                let [before, _] = around_key(text, beside.last().unwrap_or(like));
                let [_, between] = around_key(text, like);
                format!("{before}{key}{between}")
            }
            None if matches!(settings.form, Form::Env | Form::Npm) => format!("{key}="),
            None if settings.form == Form::Git => {
                let like = reading.entries.iter().find(|entry| entry.value.is_some());
                like.map_or_else(|| format!("\t{key} = "), |like| self.beginning_like(like, key))
            }
            None => format!("{key} = "),
        };
        let line = format!("{beginning}{written}");
        let newline = first_break(text);
        let line = match section {
            Some(section) if header.is_none() => {
                let has_gap = !text.trim().is_empty() && settings.form != Form::Git;
                let gap = if has_gap { newline } else { "" };
                format!("{gap}[{section}]{newline}{line}")
            }
            _ => line,
        };
        Ok((edit(Span::new(at, at), self.as_line(at, &line)), notes))
    }

    /// The section as it is written in a header, and the name of a new key.
    fn home<'path>(&self, path: &'path Path, creates: bool) -> Result<(Option<String>, &'path str)> {
        let keys: Vec<&str> = path.steps().iter().filter_map(Step::as_key).collect();
        let name = name_of(path);
        let Some((key, around @ [first, ..])) = keys.split_last() else {
            let has_own = self.reading.entries.iter().any(|entry| entry.section.is_none());
            let is_usual = self.reading.sections.is_empty() || has_own;
            let key = keys
                .first()
                .filter(|_| is_usual && self.settings.form != Form::Git || self.settings.form == Form::Npm);
            return key.map(|key| (None, *key)).ok_or_else(|| {
                let message = match self.settings.form {
                    Form::Git => format!("{name} has no section, and git needs one"),
                    _ => format!("{name} has no section, and all keys of this file have one"),
                };
                Problem::new("no-section", message, "write the path as section.key")
            });
        };
        let id = self.settings.id_of(around.iter().copied());
        let mut sections = self.reading.sections.iter();
        if let Some(known) = sections.rfind(|section| self.settings.id_of_section(Some(section.name)) == id) {
            return Ok((Some(known.name.to_string()), key));
        }
        if !creates {
            // the program knows how --create is written
            let around: Path = around.iter().map(|key| Step::Key((*key).to_string())).collect();
            let message = format!("there is no section {around}");
            return Err(Problem::new("missing-steps", message, ""));
        }
        let section = match around.get(1) {
            _ if self.settings.form == Form::Git && !git::is_word(first) => {
                let message = format!("{first} is no name for a section");
                return Err(Problem::new("wrong-key", message, "it has letters, digits and -"));
            }
            Some(part) if part.contains(char::is_control) => {
                let message = "a name in a header cannot have a line break in it";
                return Err(Problem::new("wrong-key", message, ""));
            }
            Some(part) => format!("{first} {}", git::with_quotes(part)),
            None => (*first).to_string(),
        };
        Ok((Some(section), key))
    }

    /// Reads the new text again. Only the wanted value may be different.
    fn prove(&self, text: &str, path: &Path, value: &str, changed: Option<usize>) -> Result<()> {
        let after = self.settings.read(text).map_err(|_| other_data())?;
        let keys: Vec<&str> = path.steps().iter().filter_map(Step::as_key).collect();
        let settings = self.settings;
        let (key, around) = keys.split_last().ok_or_else(other_data)?;
        let (key, section) = (settings.id_of_key(key), settings.id_of(around.iter().copied()));
        let is_new = |entry: &Entry| {
            settings.id_of_key(entry.key) == key
                && settings.id_of_section(entry.section) == section
                && entry
                    .value
                    .is_some_and(|span| settings.plain(slice_of(text, span)) == value)
        };
        let expected = all_lines(settings, &self.reading, |number, _| Some(number) != changed);
        let is_right = |(place, entry): (usize, &Entry)| {
            changed.is_none_or(|changed| changed == place)
                && is_new(entry)
                && all_lines(settings, &after, |number, _| number != place) == expected
        };
        let is_proven = after.entries.iter().enumerate().any(is_right);
        if is_proven { Ok(()) } else { Err(other_data()) }
    }

    /// Stops if some programs find the end of an entry at another place.
    fn check_end(&self, at: usize, has_lines: bool) -> Result<()> {
        let entries = &self.reading.entries;
        let is_env = self.settings.is_env();
        let ends_open = |entry: &Entry| match entry.value {
            // the reader has a doubt too if only some programs go on
            Some(value) if is_env => {
                let line = slice_of(self.text, entry.span).trim_end();
                entry.doubt.is_some() && (line.ends_with('\\') || slice_of(self.text, value).starts_with('`'))
            }
            _ => slice_of(self.text, entry.span).trim_end().ends_with('\\'),
        };
        let has_open_end = matches!(self.settings.form, Form::Ini | Form::Env);
        let Some(entry) = entries.get(at).filter(|_| has_open_end) else {
            return Ok(());
        };
        let before = at.checked_sub(1).and_then(|before| entries.get(before));
        let is_open = before.is_some_and(|before| before.span.end == entry.span.start && ends_open(before));
        if let Some(problem) = self.open_quote(entry, entry.key).filter(|_| has_lines) {
            return Err(problem);
        }
        let has_more = !is_env && slice_of(self.text, entry.span).lines().count() > 1;
        let is_long = has_lines && (ends_open(entry) || has_more);
        if !is_open && !is_long {
            return Ok(());
        }
        let message = format!(
            "{} cannot be changed safely: programs do not agree where it ends",
            self.path_of_entry(at)
        );
        Err(Problem::new("unsure-value", message, BY_HAND).at(self.reading.place(entry.span)))
    }

    /// Other values with `$NAME`, `${NAME}` or `%(NAME)s` in them.
    fn users(&self, own: usize, what: &str) -> Vec<Note> {
        let Some(owner) = self.reading.entries.get(own) else {
            return Vec::new();
        };
        if self.settings.form == Form::Git {
            return Vec::new();
        }
        let name = owner.key;
        let for_python = format!("%({name})s");
        let is_used = |value: &str| {
            !self.settings.is_env() && value.contains(&for_python)
                || value.match_indices(name).any(|(at, _)| {
                    let is_start = slice(value, 0, at).ends_with(['$', '{']) && slice(value, 0, at).contains('$');
                    let next = slice(value, at + name.len(), value.len()).chars().next();
                    is_start && !next.is_some_and(|next| next.is_alphanumeric() || next == '_')
                })
        };
        let entries = self.reading.entries.iter().enumerate();
        let using = entries.filter(|(number, entry)| {
            let value = entry.value.map_or("", |value| slice_of(self.text, value));
            // DEFAULT is for all sections
            let is_near = entry.section == owner.section || owner.section == Some("DEFAULT");
            *number != own && is_near && entry.quote != Some('\'') && is_used(value)
        });
        let note = |(_, entry): (usize, &Entry)| {
            let note = Note::new(format!("{name} {what}")).at(self.reading.place(entry.span));
            note.advise(Advice::ChangeOthers)
        };
        using.map(note).collect()
    }
}

fn delete_entries(open: &Open, path: &Path, entries: &[usize]) -> Result<Done> {
    let (mut text, mut notes) = (open.text.to_string(), Vec::new());
    // from the last one to the first one, so the numbers stay
    for at in entries.iter().rev() {
        let open = Open::new(open.settings, &text)?;
        let (after, mut more) = delete_entry(&open, *at)?;
        let entry = open.reading.entries.get(*at);
        more.extend(entry.and_then(|entry| note_open_quote(&open, entry.key, entry.span.start as usize)));
        text = after;
        for note in more {
            if !notes.contains(&note) {
                notes.push(note);
            }
        }
    }
    done(open.settings, text, change(path, Action::Delete), notes)
}

fn delete_entry(open: &Open, at: usize) -> Result<(String, Vec<Note>)> {
    let (settings, reading, text) = (open.settings, &open.reading, open.text);
    let entry = reading.entries.get(at).ok_or_else(other_data)?;
    if entry.is_beside_header(text) {
        let message = format!("{} is on the line of its section", open.path_of_entry(at));
        return Err(Problem::new("unsure-value", message, BY_HAND).at(reading.place(entry.span)));
    }
    reading.check_entry(entry)?;
    open.check_end(at, true)?;
    let next = reading.entries.get(at + 1);
    let is_followed = next.is_some_and(|next| next.span.start == entry.span.end);
    let mut notes = Vec::new();
    let above = comments_above(settings, text, entry.span.start as usize);
    // the last line of a value can start with a # too
    let above = above.map(|start| start.max(reading.end_above(entry)));
    let start = match above.filter(|start| *start < entry.span.start as usize) {
        Some(_) if is_followed => {
            let message = "the comment above stays, because it can be about the lines below it too";
            notes.push(Note::new(message));
            entry.span.start as usize
        }
        Some(start) => start,
        None => entry.span.start as usize,
    };
    let span = without_double_gap(text, Span::new(start, entry.span.end as usize));
    let after = apply(text, &[edit(span, String::new())])?;
    check_rest(
        settings,
        &after,
        &all_lines(settings, reading, |number, _| number != at),
    )?;
    if entry.has_other_name(text) {
        let old = entry.value.map_or("", |value| slice_of(text, value));
        notes.extend(
            open.note_replaced(entry, old)
                .map(|note| note.at(reading.place(entry.span))),
        );
    }
    if !open.has_twin(at) {
        notes.extend(open.users(at, "is gone, but this value uses it"));
    }
    Ok((after, notes))
}

/// The header with all keys below it, in every part of the file.
fn delete_section(open: &Open, path: &Path) -> Result<Done> {
    let (settings, reading, text) = (open.settings, &open.reading, open.text);
    let parts = parts_of(reading, settings, path);
    let is_inside = |include: &&Span| {
        let mut parts = parts.iter();
        parts.any(|(section, end)| (section.start..*end).contains(&(include.start as usize)))
    };
    if let Some(include) = reading.includes.iter().find(is_inside) {
        let name = name_of(path);
        let message =
            format!("the section {name} has an !include between its keys, and it can be about more than them");
        return Err(Problem::new("unsure-value", message, BY_HAND).at(reading.place(*include)));
    }
    let is_kept = |_, entry: &Entry| {
        let mut parts = parts.iter();
        !parts.any(|(section, end)| (section.start..*end).contains(&(entry.span.start as usize)))
    };
    let expected = all_lines(settings, reading, is_kept);
    let mut spans: Vec<Span> = Vec::new();
    for (section, end) in parts {
        let start = comments_above(settings, text, section.start).unwrap_or(section.start);
        let span = without_double_gap(text, Span::new(start, end_with_comments(settings, text, end)));
        match spans.last_mut().filter(|last| last.end >= span.start) {
            Some(last) => last.end = last.end.max(span.end),
            None => spans.push(span),
        }
    }
    let edits: Vec<Edit> = spans.into_iter().map(|span| edit(span, String::new())).collect();
    let after = apply(text, &edits)?;
    check_rest(settings, &after, &expected)?;
    done(settings, after, change(path, Action::Delete), Vec::new())
}

/// The section, the key and the line of the entries.
type Lines = Vec<(Vec<String>, String)>;

fn all_lines(settings: Settings, reading: &Reading, is_wanted: impl Fn(usize, &Entry) -> bool) -> Lines {
    let entries = reading.entries.iter().enumerate();
    let entries = entries.filter(|(number, entry)| is_wanted(*number, entry));
    let line = |(_, entry): (usize, &Entry)| {
        let line = slice_of(reading.text, entry.span).trim_end().to_string();
        (settings.id_of_section(entry.section), line)
    };
    let includes = reading.includes.iter();
    let includes = includes.map(|include| (Vec::new(), slice_of(reading.text, *include).to_string()));
    entries.map(line).chain(includes).collect()
}

fn check_rest(settings: Settings, after: &str, expected: &Lines) -> Result<()> {
    if all_lines(settings, &settings.read(after)?, |_, _| true) == *expected {
        Ok(())
    } else {
        Err(other_data())
    }
}

fn no_form(name: &str) -> Problem {
    let message = format!("the new value of {name} has a character that no value can have");
    Problem::new("no-form", message, "")
}

fn other_data() -> Problem {
    let message = "something outside of the change would be different";
    Problem::new("other-data", message, mistake())
}

/// Two groups keep one blank line between them, and the file does not end with blank lines.
fn without_double_gap(text: &str, span: Span) -> Span {
    let (start, end) = (span.start as usize, span.end as usize);
    let above = slice(text, 0, start);
    let has_gap_above = start == text_start(text) || above.ends_with("\n\n") || above.ends_with("\r\n\r\n");
    let below = next_line(text, end);
    if has_gap_above && below > end && slice(text, end, below).trim().is_empty() {
        return Span::new(start, below);
    }
    if has_gap_above && end == text.len() && start > text_start(text) {
        let kept = above.trim_end_matches(['\n', '\r']).len();
        return Span::new(next_line(text, kept), end);
    }
    span
}

fn is_comment(settings: Settings, line: &str) -> bool {
    line.starts_with('#') || line.starts_with(';') && !settings.is_env()
}

/// Takes the comments directly below a section, but not the ones of the next header.
fn end_with_comments(settings: Settings, text: &str, end: usize) -> usize {
    let mut last = end;
    while last < text.len() {
        let next = next_line(text, last);
        let line = slice(text, last, next).trim();
        if line.is_empty() {
            return last;
        }
        if !is_comment(settings, line) {
            return end;
        }
        last = next;
    }
    last
}

/// The start of the comments directly above a line. The ones at the start of the file belong to the file.
fn comments_above(settings: Settings, text: &str, start: usize) -> Option<usize> {
    let mut first = start;
    while first > text_start(text) {
        let above = slice(text, 0, first);
        let above = above.strip_suffix('\n').unwrap_or(above);
        let above = above.strip_suffix('\r').unwrap_or(above).len();
        let line = line_start_of_text(text, above);
        if line >= first || !is_comment(settings, slice(text, line, above).trim_start()) {
            break;
        }
        first = line;
    }
    (first < start && first > text_start(text)).then_some(first)
}

fn rename_section(open: &Open, path: &Path, name: &str) -> Result<Done> {
    let (settings, reading) = (open.settings, &open.reading);
    let is_git = settings.form == Form::Git;
    let old = name_of(path);
    let stop = |reason: String| {
        let message = format!("the section {old} cannot be renamed: {reason}");
        Problem::new("wrong-key", message, "")
    };
    let is_wrong = |letter: char| letter.is_control() || !is_git && matches!(letter, '[' | ']' | '#' | ';');
    let is_part = path.steps().len() > 1;
    if name.is_empty() || name.trim() != name || name.contains(is_wrong) || is_git && !is_part && !git::is_word(name) {
        return Err(stop("this is no name for a section".into()));
    }
    let last = path.steps().len().saturating_sub(1);
    let old_id = settings.id_of(path.steps().iter().filter_map(Step::as_key));
    let new_path = path.steps().iter().take(last).filter_map(Step::as_key).chain([name]);
    let new_id = settings.id_of(new_path);
    let id_of = |section: &Section| settings.id_of_section(Some(section.name));
    let is_there = |section: &&Section| new_id != old_id && id_of(section).starts_with(&new_id);
    if let Some(other) = reading.sections.iter().find(is_there) {
        let line = reading.place(other.name_span).line;
        return Err(stop(format!("{name} is there already, on line {line}")));
    }
    let mut edits = Vec::new();
    for section in reading
        .sections
        .iter()
        .filter(|section| id_of(section).starts_with(&old_id))
    {
        let names = settings.names_of(section.name);
        let (place, _) = names.get(last).ok_or_else(other_data)?;
        let written = match slice(section.name, place.start, place.end).starts_with('"') {
            true if is_part => git::with_quotes(name),
            _ if is_part => return Err(stop("its header has an old form, with a dot".into())),
            _ => name.to_string(),
        };
        let start = section.name_span.start as usize;
        edits.push(edit(Span::new(start + place.start, start + place.end), written));
    }
    let after = apply(open.text, &edits)?;
    let mut expected = all_lines(settings, reading, |_, _| true);
    for (section, _) in expected.iter_mut().filter(|(section, _)| section.starts_with(&old_id)) {
        section.splice(..new_id.len(), new_id.iter().cloned());
    }
    check_rest(settings, &after, &expected)?;
    let changes = change(path, Action::Rename(name.to_string()));
    let old = path.steps().last().and_then(Step::as_key).filter(|_| is_git && is_part);
    // any other value with the old name could be a password
    let using = reading.entries.iter().filter(|entry| {
        let value = entry.value.map(|value| settings.plain(slice_of(open.text, value)));
        let key = settings.id_of_key(entry.key);
        value.zip(old).is_some_and(|(value, old)| match key.as_str() {
            "remote" | "pushremote" | "pushdefault" => value == old,
            "fetch" | "push" => value.contains(&format!("/{old}/")),
            _ => false,
        })
    });
    let note = |entry: &Entry| {
        let message = format!("{} is {name} now, but this value still has the old name", name_of(path));
        let note = Note::new(message).at(reading.place(entry.span));
        note.advise(Advice::ChangeOthers)
    };
    done(settings, after, changes, using.map(note).collect())
}

fn rename_entries(open: &Open, path: &Path, entries: &[usize], name: &str) -> Result<Done> {
    let (settings, reading) = (open.settings, &open.reading);
    let first = entries.first().and_then(|first| reading.entries.get(*first));
    let first = first.ok_or_else(other_data)?;
    let old = first.key;
    let stop = |reason: String| {
        let message = format!("{old} cannot be renamed: {reason}");
        Problem::new("wrong-key", message, "").at(reading.place(first.span))
    };
    for at in entries {
        let entry = reading.entries.get(*at).ok_or_else(other_data)?;
        // the value stays as it is, so its end does not matter
        if reading.second.as_ref().is_none_or(|second| second.has_name_of(entry)) {
            reading.check_twin(entry)?;
        } else {
            reading.check_entry(entry)?;
        }
        open.check_end(*at, false)?;
    }
    if !settings.is_usual_name(name) {
        let others = match settings.form {
            Form::Env => " and _",
            Form::Git => " and -",
            _ => ", _, - and .",
        };
        let reason = format!("a name that every program can read has only letters, digits{others}");
        return Err(stop(reason));
    }
    let mut others = reading.entries.iter().enumerate();
    let is_there = |(number, other): &(usize, &Entry)| {
        let is_near = || open.is_same_section(other.section, first.section);
        !entries.contains(number) && settings.is_same_name(other.key, name) && is_near()
    };
    if let Some((_, other)) = others.find(is_there) {
        let line = reading.place(other.span).line;
        return Err(stop(format!("{} is there already, on line {line}", other.key)));
    }
    let checked = reading.check_new_name(name);
    checked.map_err(|problem| problem.during(format!("{old} cannot be renamed")))?;
    let renamed = entries.iter().filter_map(|at| reading.entries.get(*at));
    let edits: Vec<Edit> = renamed.map(|entry| edit(entry.key_span, name.to_string())).collect();
    let after = apply(open.text, &edits)?;
    let of = |reading: &Reading| -> Vec<(Option<String>, String, Option<String>)> {
        let value = |entry: &Entry| entry.value.map(|value| slice_of(reading.text, value).to_string());
        let entries = reading.entries.iter();
        let whole = entries.map(|entry| (entry.section.map(str::to_string), entry.key.to_string(), value(entry)));
        whole.collect()
    };
    let mut expected = of(reading);
    for (number, (_, key, _)) in expected.iter_mut().enumerate() {
        if entries.contains(&number) {
            *key = name.to_string();
        }
    }
    if of(&settings.read(&after)?) != expected {
        return Err(other_data());
    }
    let what = format!("is {name} now, but this value still uses the old name");
    let mut notes = entries.first().map(|at| open.users(*at, &what)).unwrap_or_default();
    notes.extend(note_open_quote(open, name, first.span.start as usize));
    let changes = change(path, Action::Rename(name.to_string()));
    done(settings, after, changes, notes)
}

impl Settings {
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
                (Form::Git, _) => false,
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
        if self.form == Form::Git {
            let written = git::written(value, false).ok_or_else(|| no_form(name))?;
            return Ok((written, Vec::new()));
        }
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
}
