//! Changes in `.env` and INI files.

use super::tree::{is_at, parse_settings, parts_of};
use super::{BY_HAND, COMMENT, Entry, Form, Reading, Section, Settings, around_key, edit, has_comment, slice_of};
use crate::change::{Action, Change, Edit, apply};
use crate::editor::Done;
use crate::expected::Checked;
use crate::find::Found;
use crate::lines::{first_break, line_start_of_text, next_line, slice, text_start};
use crate::path::{Path, Step};
use crate::problem::{Advice, Note, Problem, Result};
use crate::proof::MISTAKE;
use crate::suggest::path_of;
use crate::text::Span;
use crate::tree::{Kind, NodeId, Tree};

/// A text with its tree and with its lines.
struct Open<'text> {
    settings: Settings,
    text: &'text str,
    tree: Tree<'text>,
    reading: Reading<'text>,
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
        let is_env = self.settings.is_env();
        let is_right = (1..=if is_env { 1 } else { 2 }).contains(&keys) && path.steps().len() <= keys + 1;
        if is_right {
            return Ok(path);
        }
        let (message, hint) = match is_env {
            true => (
                "a .env file has only names, and nothing is below a name",
                "write one name such as PORT",
            ),
            false => (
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
        Path::from_iter([Step::Key(section.name.to_string())])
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

    /// The entries with the same key in the same section.
    fn twins(&self, at: usize) -> impl Iterator<Item = usize> + '_ {
        let own = self.reading.entries.get(at);
        let entries = self.reading.entries.iter().enumerate();
        let is_twin = move |entry: &Entry| own.is_some_and(|own| own.section == entry.section && own.key == entry.key);
        entries
            .filter(move |(number, entry)| *number != at && is_twin(entry))
            .map(|(number, _)| number)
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
            (Err(problem), [Step::Key(key)]) if problem.code == "double-key" => {
                Some(self.tree.key_beside_section(key).ok_or(problem)?)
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
            return Err(stop(doubt));
        }
        let Some(span) = entry.value else {
            return Err(stop("the line has no ="));
        };
        let comment = (self.settings.form == Form::Ini && has_comment(self.text, entry)).then(|| Note::new(COMMENT));
        let comment = comment.map(|note| note.at(self.reading.place(entry.span)));
        if let Some(quote) = entry.quote
            && self.settings.fits(value, Some(quote))
        {
            return Ok((edit(span, value.to_string()), comment.into_iter().collect()));
        }
        let (written, mut notes) = self.settings.written(name, value)?;
        if entry.quote.is_some() {
            notes.clear();
        }
        notes.extend(comment);
        let around = usize::from(entry.quote.is_some());
        let whole = Span::new(span.start as usize - around, span.end as usize + around);
        // A= and then a comment
        let gap = if span.is_empty() && slice(self.text, span.end as usize, whole.end as usize + 1) == "#" {
            " "
        } else {
            ""
        };
        // name =
        let before = slice(self.text, 0, whole.start as usize);
        let is_wide = !self.settings.is_env() && (before.ends_with(" =") || before.ends_with(" :"));
        let start = if is_wide && !written.is_empty() { " " } else { "" };
        Ok((edit(whole, format!("{start}{written}{gap}")), notes))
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
        let is_open = slice_of(self.text, last.span).trim_end().ends_with('\\');
        if is_open && matches!(self.settings.form, Form::Env | Form::Ini) {
            let message = format!("{name} has no safe place, the line before ends with \\");
            return Err(Problem::new("unsure-value", message, BY_HAND));
        }
        Ok(())
    }

    /// The part of a line in front of its value, with the blanks of another entry.
    fn beginning_like(&self, like: &Entry, key: &str) -> String {
        let [before, between] = around_key(self.text, like);
        let between = if self.settings.is_env() { "=" } else { between };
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
        let (written, mut notes) = settings.written(&name, value)?;
        notes.push(Note::new(format!("{name} is a new key")));
        let (section, key) = self.home(path, creates)?;
        if !settings.is_usual_name(key) {
            let message = format!("{name} is no name that every program can read");
            return Err(Problem::new("wrong-key", message, "a name has letters, digits and _"));
        }
        let is_beside = |entry: &&Entry| entry.section == section;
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
        let header = section.and_then(|name| reading.sections.iter().rfind(|section| section.name == name));
        let at = match (settings.form, beside.last(), header) {
            (Form::Env, ..) => text.len(),
            (_, Some(last), _) => last.span.end as usize,
            (_, None, Some(header)) => header.end,
            (_, None, None) => text.len(),
        };
        let beginning = match beside.iter().rev().find(|entry| entry.value.is_some()) {
            Some(like) => self.beginning_like(like, key),
            None if matches!(settings.form, Form::Env | Form::Npm) => format!("{key}="),
            None => format!("{key} = "),
        };
        let line = format!("{beginning}{written}");
        let newline = first_break(text);
        let line = match section {
            Some(section) if header.is_none() => {
                let gap = if text.trim().is_empty() { "" } else { newline };
                format!("{gap}[{section}]{newline}{line}")
            }
            _ => line,
        };
        Ok((edit(Span::new(at, at), self.as_line(at, &line)), notes))
    }

    /// The section and the name of a new key.
    fn home<'path>(&self, path: &'path Path, creates: bool) -> Result<(Option<&'path str>, &'path str)> {
        let keys: Vec<&str> = path.steps().iter().filter_map(Step::as_key).collect();
        let name = name_of(path);
        match keys.as_slice() {
            [key] => {
                let has_own = self.reading.entries.iter().any(|entry| entry.section.is_none());
                if self.reading.sections.is_empty() || has_own || self.settings.form == Form::Npm {
                    return Ok((None, key));
                }
                let message = format!("{name} has no section, and all keys of this file have one");
                Err(Problem::new("no-section", message, "write the path as section.key"))
            }
            [section, key] if creates || self.reading.sections.iter().any(|known| known.name == *section) => {
                Ok((Some(section), key))
            }
            // the program knows how --create is written
            _ => {
                let message = format!("there is no section for {name}. The rest of the path is missing too");
                Err(Problem::new("missing-steps", message, ""))
            }
        }
    }

    /// Reads the new text again. Only the wanted value may be different.
    fn prove(&self, text: &str, path: &Path, value: &str, changed: Option<usize>) -> Result<()> {
        let after = self.settings.read(text).map_err(|_| other_data())?;
        let keys: Vec<&str> = path.steps().iter().filter_map(Step::as_key).collect();
        let is_new = |entry: &Entry| {
            entry.section.into_iter().chain([entry.key]).eq(keys.iter().copied())
                && entry.value.is_some_and(|span| slice_of(text, span) == value)
        };
        let expected = all_lines(&self.reading, |number, _| Some(number) != changed);
        let is_right = |(place, entry): (usize, &Entry)| {
            changed.is_none_or(|changed| changed == place)
                && is_new(entry)
                && all_lines(&after, |number, _| number != place) == expected
        };
        let is_proven = after.entries.iter().enumerate().any(is_right);
        if is_proven { Ok(()) } else { Err(other_data()) }
    }

    /// Stops if some programs find the end of an entry at another place.
    fn check_end(&self, at: usize, has_lines: bool) -> Result<()> {
        let entries = &self.reading.entries;
        let ends_open = |entry: &Entry| slice_of(self.text, entry.span).trim_end().ends_with('\\');
        let Some(entry) = entries.get(at).filter(|_| self.settings.form == Form::Ini) else {
            return Ok(());
        };
        let before = at.checked_sub(1).and_then(|before| entries.get(before));
        let is_open = before.is_some_and(|before| before.span.end == entry.span.start && ends_open(before));
        let is_long = has_lines && (ends_open(entry) || slice_of(self.text, entry.span).lines().count() > 1);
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
        let (after, more) = delete_entry(&open, *at)?;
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
    open.check_end(at, true)?;
    let next = reading.entries.get(at + 1);
    let is_followed = next.is_some_and(|next| next.span.start == entry.span.end);
    let mut notes = Vec::new();
    let start = match comments_above(settings, text, entry.span.start as usize) {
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
    check_rest(settings, &after, &all_lines(reading, |number, _| number != at))?;
    if open.twins(at).next().is_none() {
        notes.extend(open.users(at, "is gone, but this value uses it"));
    }
    Ok((after, notes))
}

/// The header with all keys below it, in every part of the file.
fn delete_section(open: &Open, path: &Path) -> Result<Done> {
    let (settings, reading, text) = (open.settings, &open.reading, open.text);
    let parts = parts_of(reading, path);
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
    let expected = all_lines(reading, is_kept);
    let edits = parts.iter().map(|(section, end)| {
        let start = comments_above(settings, text, section.start).unwrap_or(section.start);
        let end = end_with_comments(settings, text, *end);
        edit(without_double_gap(text, Span::new(start, end)), String::new())
    });
    let after = apply(text, &edits.collect::<Vec<Edit>>())?;
    check_rest(settings, &after, &expected)?;
    done(settings, after, change(path, Action::Delete), Vec::new())
}

/// The section, the key and the line of the entries.
type Lines = Vec<(Option<String>, String)>;

fn all_lines(reading: &Reading, is_wanted: impl Fn(usize, &Entry) -> bool) -> Lines {
    let entries = reading.entries.iter().enumerate();
    let entries = entries.filter(|(number, entry)| is_wanted(*number, entry));
    let line = |(_, entry): (usize, &Entry)| {
        let line = slice_of(reading.text, entry.span).trim_end().to_string();
        (entry.section.map(str::to_string), line)
    };
    let includes = reading.includes.iter();
    let includes = includes.map(|include| (None, slice_of(reading.text, *include).to_string()));
    entries.map(line).chain(includes).collect()
}

fn check_rest(settings: Settings, after: &str, expected: &Lines) -> Result<()> {
    if all_lines(&settings.read(after)?, |_, _| true) == *expected {
        Ok(())
    } else {
        Err(other_data())
    }
}

fn other_data() -> Problem {
    let message = "something outside of the change would be different";
    Problem::new("other-data", message, MISTAKE)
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
    let old = name_of(path);
    let stop = |reason: String| {
        let message = format!("the section {old} cannot be renamed: {reason}");
        Problem::new("wrong-key", message, "")
    };
    let is_wrong = |letter: char| letter.is_control() || matches!(letter, '[' | ']' | '#' | ';');
    if name.is_empty() || name.trim() != name || name.contains(is_wrong) {
        return Err(stop("this is no name for a section".into()));
    }
    let is_there = |section: &&Section| section.name == name && name != old;
    if let Some(other) = reading.sections.iter().find(is_there) {
        let line = reading.place(other.name_span).line;
        return Err(stop(format!("{name} is there already, on line {line}")));
    }
    let edits = reading.sections.iter().filter(|section| section.name == old);
    let edits: Vec<Edit> = edits.map(|section| edit(section.name_span, name.to_string())).collect();
    let after = apply(open.text, &edits)?;
    let mut expected = all_lines(reading, |_, _| true);
    let sections = expected.iter_mut().filter_map(|(section, _)| section.as_mut());
    let old_ones = sections.filter(|section| **section == old);
    old_ones.for_each(|section| *section = name.to_string());
    check_rest(settings, &after, &expected)?;
    let changes = change(path, Action::Rename(name.to_string()));
    done(settings, after, changes, Vec::new())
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
        open.check_end(*at, false)?;
    }
    if !settings.is_usual_name(name) {
        let others = if settings.is_env() { " and _" } else { ", _, - and ." };
        let reason = format!("a name that every program can read has only letters, digits{others}");
        return Err(stop(reason));
    }
    let mut others = reading.entries.iter().enumerate();
    let is_there = |(number, other): &(usize, &Entry)| {
        !entries.contains(number) && other.section == first.section && settings.is_same_name(other.key, name)
    };
    if let Some((_, other)) = others.find(is_there) {
        let line = reading.place(other.span).line;
        return Err(stop(format!("{} is there already, on line {line}", other.key)));
    }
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
    let notes = entries.first().map(|at| open.users(*at, &what)).unwrap_or_default();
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
}
