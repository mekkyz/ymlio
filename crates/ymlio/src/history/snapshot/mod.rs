//! One version of a file as a sorted list of places, so that two versions are quick to compare.

mod flat;
mod spelling;

use super::names::{Names, PathId, TextId, WHOLE_FILE};
use super::numbering::Numbering;
use flat::{Care, Flat};
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::hash::RandomState;
use std::ops::Range;
use std::rc::Rc;
use ymlio_core::reader::{Form, read};
use ymlio_core::text::{Lines, decode, line_start};
use ymlio_core::{Json, Problem, Result, Settings, Span, parse_as, parse_settings, parse_toml, reads_as_toml};

/// What is at a place. Two of them are equal if every program reads the same.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) struct Content {
    pub(super) shape: Shape,
    form: Form,
    /// Only tags that are written in the file and say something new.
    tag: Option<TextId>,
    /// The same for `False` and `false`, and for `1.0` and `1.00`.
    text: TextId,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Shape {
    Map,
    List,
    Single,
    /// An alias that is not followed, and the value of a merge key.
    Alias,
    Comment,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Entry {
    pub(super) path: PathId,
    pub(super) content: Content,
    /// A single value without its quotes.
    pub(super) written: TextId,
    /// A single value, or an empty map or list.
    pub(super) is_value: bool,
    /// The key with its value.
    pub(super) span: Span,
    value_start: u32,
    /// The number among its neighbours, the first one is 0.
    pub(super) position: u32,
    /// Where the value is written, if it comes through an alias.
    pub(super) origin: Option<PathId>,
    /// It comes through a merge key, which has its own entry.
    pub(super) is_merged: bool,
    /// A hash of what is behind a merge key. Another name for the same values is not a change.
    target: u64,
}

impl Entry {
    /// Equal for two entries if every program reads the same.
    pub(super) fn meaning(&self) -> (Option<Content>, u64) {
        let is_followed = self.content.shape == Shape::Alias && self.target != 0;
        ((!is_followed).then_some(self.content), self.target)
    }

    pub(super) fn is_same(&self, other: &Entry) -> bool {
        let has_targets = self.target != 0 && other.target != 0;
        let is_same = if has_targets {
            self.target == other.target
        } else {
            self.content == other.content
        };
        is_same && !self.is_only_filled(other)
    }

    /// The same merge key with other values behind it.
    pub(super) fn is_other_behind(&self, other: &Entry) -> bool {
        self.content == other.content && self.target != other.target
    }

    /// A list or a map that is empty on one side only.
    pub(super) fn is_only_filled(&self, other: &Entry) -> bool {
        self.content == other.content && self.is_value != other.is_value
    }

    /// It is hardly twice in a file by chance.
    pub(super) fn is_telling(&self, names: &Names) -> bool {
        const SHORTEST: usize = 4;
        let is_text = matches!(self.content.shape, Shape::Single)
            && !matches!(
                self.content.form,
                Form::Null | Form::Boolean | Form::Switch | Form::Letter
            );
        is_text && names.text(self.written).len() >= SHORTEST
    }
}

#[derive(Debug, Default)]
pub(super) struct Snapshot {
    text: Rc<str>,
    is_toml: bool,
    settings: Option<Settings>,
    lines: OnceCell<Lines>,
    entries: Vec<Entry>,
    /// The numbers of the entries directly below a place, in the order of the file.
    inner: OnceCell<HashMap<PathId, Vec<usize>>>,
    /// The places where an alias is written, with the alias itself and not with what is behind it.
    aliases: HashMap<PathId, Entry>,
    /// The documents that are Kubernetes objects, with their names.
    pub(super) objects: Vec<(PathId, TextId)>,
    /// Aliases were not followed, because they would write out far too much.
    pub(super) has_open_aliases: bool,
    /// Keys whose lists hold texts such as `PORT=80`.
    pub(super) variable_keys: HashSet<TextId>,
    /// Names that several entries of a list have. The first entry is known by its name, the others by their number.
    doubles: HashMap<PathId, Vec<PathId>>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Reading<'run> {
    pub(super) has_comments: bool,
    pub(super) json: Json,
    pub(super) hasher: &'run RandomState,
}

impl Snapshot {
    /// The name says whether it is TOML, because a file can have another name in each version.
    pub(super) fn read(bytes: Vec<u8>, name: &str, names: &mut Names, reading: Reading) -> Result<Snapshot> {
        let text = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(error) => return Err(decode(error.as_bytes()).err().unwrap_or_else(unreadable)),
        };
        let is_toml = reads_as_toml(name, &text);
        let settings = Settings::of(name, &text).map(Settings::with_all_lists);
        let tree = if is_toml {
            parse_toml(&text)
        } else if let Some(settings) = settings {
            parse_settings(&text, settings)
        } else {
            parse_as(&text, reading.json)
        };
        let tree = tree.valid()?;
        names.has_toml |= is_toml;
        let mut flat = Flat::new(&tree, names, reading);
        if !is_toml && settings.is_none() {
            flat.find_variable_keys();
        }
        flat.read_documents(Care::Usual);
        if flat.has_double_paths() {
            flat.read_documents(Care::DoubleKeys);
        }
        if reading.has_comments {
            flat.add_comments();
        }
        let Flat {
            entries,
            aliases,
            objects,
            follows_aliases,
            variable_keys,
            doubles,
            ..
        } = flat;
        drop(tree);
        Ok(Snapshot {
            text: text.into(),
            is_toml,
            settings,
            lines: OnceCell::new(),
            entries,
            inner: OnceCell::new(),
            aliases,
            objects,
            has_open_aliases: !follows_aliases,
            variable_keys,
            doubles,
        })
    }

    pub(super) fn hides_values(&self) -> bool {
        self.settings.is_some_and(Settings::has_passwords)
    }

    /// With the numbers that its list entries have in the newer version.
    pub(super) fn with_numbers(&self, numbering: &Numbering, names: &mut Names) -> Snapshot {
        let mut renamed = |entry: &Entry| Entry {
            path: numbering.newer(entry.path, names),
            origin: entry.origin.map(|origin| numbering.newer(origin, names)),
            ..*entry
        };
        let mut entries: Vec<_> = self.entries.iter().map(&mut renamed).collect();
        entries.sort_unstable_by_key(|entry| entry.path);
        let aliases = self.aliases.values().map(renamed);
        Snapshot {
            text: Rc::clone(&self.text),
            is_toml: self.is_toml,
            settings: self.settings,
            lines: self.lines.clone(),
            entries,
            inner: OnceCell::new(),
            aliases: aliases.map(|entry| (entry.path, entry)).collect(),
            objects: self.objects.clone(),
            has_open_aliases: self.has_open_aliases,
            variable_keys: self.variable_keys.clone(),
            doubles: HashMap::new(),
        }
    }

    /// The other entries with the name of this one.
    pub(super) fn settings(&self) -> Option<Settings> {
        self.settings
    }

    pub(super) fn doubles_of(&self, path: PathId) -> Option<&[PathId]> {
        self.doubles.get(&path).map(Vec::as_slice)
    }

    pub(super) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub(super) fn aliases(&self) -> impl Iterator<Item = &Entry> {
        self.aliases.values()
    }

    pub(super) fn alias_at(&self, path: PathId) -> Option<&Entry> {
        self.aliases.get(&path)
    }

    pub(super) fn get(&self, path: PathId) -> Option<&Entry> {
        let index = self.entries.binary_search_by_key(&path, |entry| entry.path).ok()?;
        self.entries.get(index)
    }

    pub(super) fn has(&self, path: PathId) -> bool {
        path == WHOLE_FILE || self.get(path).is_some()
    }

    /// With their comments, in the order of the file.
    fn inner(&self, around: PathId, names: &Names) -> impl DoubleEndedIterator<Item = &Entry> {
        let inner = self.inner.get_or_init(|| {
            let mut inner: HashMap<_, Vec<_>> = HashMap::new();
            for (number, entry) in self.entries.iter().enumerate() {
                if let Some(parent) = names.parent(entry.path) {
                    inner.entry(parent).or_default().push(number);
                }
            }
            let place = |number: &usize| {
                self.entries
                    .get(*number)
                    .map(|entry| (entry.position, entry.span.start))
            };
            for numbers in inner.values_mut() {
                numbers.sort_by_key(place);
            }
            inner
        });
        let numbers = inner.get(&around).into_iter().flatten();
        numbers.filter_map(|number| self.entries.get(*number))
    }

    /// The place itself and everything below it.
    pub(super) fn below<'all>(&'all self, around: PathId, names: &'all Names) -> impl Iterator<Item = &'all Entry> {
        let mut open: Vec<_> = self.get(around).into_iter().collect();
        if around == WHOLE_FILE {
            open.extend(self.inner(around, names).rev());
        }
        std::iter::from_fn(move || {
            let next = open.pop()?;
            open.extend(self.inner(next.path, names).rev());
            Some(next)
        })
    }

    /// The single values at a place and below it, without comments.
    pub(super) fn values<'all>(&'all self, around: PathId, names: &'all Names) -> impl Iterator<Item = &'all Entry> {
        self.below(around, names)
            .filter(|entry| entry.is_value && entry.content.shape != Shape::Comment)
    }

    /// In the order of the file, without comments.
    pub(super) fn children(&self, around: PathId, names: &Names) -> Vec<&Entry> {
        let inner = self.inner(around, names);
        inner.filter(|entry| entry.content.shape != Shape::Comment).collect()
    }

    pub(super) fn child_paths(&self, around: PathId, names: &Names) -> Vec<PathId> {
        let children = self.children(around, names).into_iter();
        children.map(|entry| entry.path).collect()
    }

    pub(super) fn child_at(&self, list: PathId, position: usize, names: &Names) -> Option<&Entry> {
        let is_list = self.get(list)?.content.shape == Shape::List;
        let children = self.children(list, names);
        is_list.then(|| children.get(position).copied())?
    }

    /// The value as it is written, without its key.
    pub(super) fn raw_value(&self, entry: &Entry) -> &str {
        let range = entry.value_start as usize..entry.span.end as usize;
        self.text.get(range).unwrap_or_default()
    }

    /// Number of the first line, and all lines of an entry.
    pub(super) fn lines(&self, entry: &Entry) -> (usize, &str) {
        let range = self.line_range(entry);
        let first = self.line_of(range.start);
        (first, self.text.get(range).unwrap_or_default())
    }

    /// The first line is 1.
    fn line_of(&self, at: usize) -> usize {
        self.lines.get_or_init(|| Lines::new(&self.text)).line(at)
    }

    fn line_range(&self, entry: &Entry) -> Range<usize> {
        let start = line_start(&self.text, entry.span.start as usize);
        let end = entry.span.end as usize;
        let inside = self.text.get(..end).unwrap_or_default();
        if !entry.span.is_empty() && inside.ends_with(['\n', '\r']) {
            return start..inside.trim_end_matches(['\n', '\r']).len().max(start);
        }
        let rest = self.text.get(end..).unwrap_or_default();
        start..end + rest.find(['\n', '\r']).unwrap_or(rest.len())
    }

    /// Counted from 1.
    pub(super) fn line_numbers(&self, entry: &Entry) -> (usize, usize) {
        let Range { start, end } = self.line_range(entry);
        (self.line_of(start), self.line_of(end))
    }

    /// The byte at a line and a column, both counted from 1.
    pub(super) fn offset(&self, line: usize, column: usize) -> Option<usize> {
        let mut start = 0;
        for _ in 1..line {
            let rest = self.text.get(start..)?;
            let end = rest.find(['\n', '\r'])?;
            start += end + ymlio_core::text::break_length(rest.as_bytes(), end);
        }
        let rest = self.text.get(start..)?;
        let line = rest.get(..rest.find(['\n', '\r']).unwrap_or(rest.len()))?;
        let inside = line.char_indices().nth(column.checked_sub(1)?);
        Some(start + inside.map_or(line.len(), |(offset, _)| offset))
    }
}

fn unreadable() -> Problem {
    Problem::new("unreadable", "the file is not UTF-8", "save the file as UTF-8")
}

/// The tag in short, such as `str` or `!Sub`.
pub(super) fn type_name<'names>(snapshot: &Snapshot, entry: &Entry, names: &'names Names) -> &'names str {
    let content = &entry.content;
    let tag = match (content.shape, content.tag) {
        (_, Some(tag)) => names.text(tag),
        (Shape::Map, _) => "map",
        (Shape::List, _) => "seq",
        (Shape::Alias, _) => "alias",
        (Shape::Comment, _) => "comment",
        (Shape::Single, _) if content.form == Form::Text || snapshot.settings.is_some() => "str",
        (Shape::Single, _) if snapshot.is_toml => match content.form {
            Form::Boolean => "bool",
            Form::Integer => "int",
            Form::Date => "timestamp",
            _ => "float",
        },
        (Shape::Single, _) => read(names.text(entry.written)).yaml12.tag(),
    };
    tag.strip_prefix("tag:yaml.org,2002:").unwrap_or(tag)
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Difference<'all> {
    pub(super) path: PathId,
    pub(super) old: Option<&'all Entry>,
    pub(super) new: Option<&'all Entry>,
}

#[derive(Debug)]
pub(super) struct Compared<'all> {
    pub(super) old: Option<&'all Snapshot>,
    pub(super) new: Option<&'all Snapshot>,
    pub(super) differences: Vec<Difference<'all>>,
}

impl<'all> Compared<'all> {
    pub(super) fn new(old: Option<&'all Snapshot>, new: Option<&'all Snapshot>) -> Compared<'all> {
        let differences = differences(old, new);
        Compared { old, new, differences }
    }
}

/// A missing file has no places.
pub(super) fn differences<'all>(old: Option<&'all Snapshot>, new: Option<&'all Snapshot>) -> Vec<Difference<'all>> {
    let mut found = Vec::new();
    let mut old = old.map_or(&[][..], Snapshot::entries).iter().peekable();
    let mut new = new.map_or(&[][..], Snapshot::entries).iter().peekable();
    loop {
        let order = match (old.peek(), new.peek()) {
            (None, None) => return found,
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (Some(old), Some(new)) => old.path.cmp(&new.path),
        };
        let old = if order.is_le() { old.next() } else { None };
        let new = if order.is_ge() { new.next() } else { None };
        let is_same = old.zip(new).is_some_and(|(old, new)| old.is_same(new));
        if let Some(entry) = old.or(new).filter(|_| !is_same) {
            found.push(Difference {
                path: entry.path,
                old,
                new,
            });
        }
    }
}
