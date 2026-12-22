//! Looks for data in a clean result of git that neither side wrote. It only speaks if it is certain.

use super::data::{Data, Key, twice};
use super::tables::{Names, Place, Tables, Text};
use super::{Doubt, rule};
use crate::address::Address;
use crate::path::{Step, Typed};
use std::collections::{BTreeSet, HashMap, HashSet};

/// The fields that can name an item of a list.
const NAMING_FIELDS: [&str; 7] = ["name", "id", "key", "path", "alias", "title", "host"];

/// More comparisons than this are not made for the items of one file.
const MOST_ATTEMPTS: usize = 100_000;

/// Names the first mistake in a text that git joined from the lines of both sides. `Err` if the texts cannot be judged.
pub(crate) fn find_mistake(base: &str, ours: &str, theirs: &str, joined: &str) -> Result<Option<String>, Doubt> {
    let [b, o, t] = [base, ours, theirs].map(Text::read);
    let (b, o, t) = (b?, o?, t?);
    let sides = [&b, &o, &t];
    if let Some(double) = sides.iter().find_map(|text| text.double_key.as_ref()) {
        return Err(Doubt::new(double.show()));
    }
    let r = match Text::read(joined) {
        Ok(text) => text,
        Err(doubt) => {
            return Ok(Some(format!("the result cannot be used: {}", doubt.0)));
        }
    };
    if let Some(double) = &r.double_key {
        return Ok(Some(double.show()));
    }
    let has_double_anchors = sides.iter().any(|text| text.source.double_anchor.is_some());
    if let Some((name, lines)) = r.source.double_anchor.as_ref().filter(|_| !has_double_anchors) {
        return Ok(Some(twice("anchor", name, *lines)));
    }
    let texts = [&b, &o, &t, &r];
    let documents = texts.map(|text| {
        // nothing stands behind the last `---`
        let filled = text.documents.iter().filter(|data| !data.is_null());
        filled.collect::<Vec<_>>()
    });
    let mut search = Search::default();
    let mistake = if let [[b], [o], [t], [r]] = documents.each_ref().map(Vec::as_slice) {
        search.compare(Some(b), Some(o), Some(t), Some(r))
    } else {
        search.items(documents, Group::Documents)
    };
    if search.attempts > MOST_ATTEMPTS {
        return Err(Doubt::new("its lists are too long"));
    }
    if mistake.is_some() {
        return Ok(mistake);
    }
    let mut places = Names::default();
    let tables = texts.map(|text| Tables::of(text, false, &mut places));
    let [Ok(b), Ok(o), Ok(t), Ok(r)] = tables else {
        return Ok(None);
    };
    Ok(returned_block(&b, &o, &t, &places).or_else(|| double_comment(&b, &o, &t, &r, &places)))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Group {
    Items,
    Documents,
}

#[derive(Debug, Default)]
struct Search {
    /// Empty if there is only one.
    document: String,
    path: Vec<Typed>,
    attempts: usize,
}

type One<'data> = Option<&'data Data>;

impl Search {
    fn place(&self) -> String {
        let path = Address::from_steps(self.path.clone()).to_string();
        match (self.document.is_empty(), path.is_empty()) {
            (true, true) => "the file".into(),
            (true, false) => path,
            (false, true) => self.document.clone(),
            (false, false) => format!("{}: {path}", self.document),
        }
    }

    /// Compares the versions of one entry, whose step is a document if it is `Err`.
    fn below(&mut self, step: Result<Typed, String>, versions: [One; 4]) -> Option<String> {
        let depth = self.path.len();
        match step {
            Ok(step) => self.path.push(step),
            Err(document) => self.document = document,
        }
        let [b, o, t, r] = versions;
        let found = self.compare(b, o, t, r);
        self.path.truncate(depth);
        found
    }

    /// The first place whose data neither side wrote.
    fn compare(&mut self, b: One, o: One, t: One, r: One) -> Option<String> {
        let wanted = rule(b, o, t);
        if wanted == Some(r) {
            return None;
        }
        let wrong = |search: &Search| {
            let place = search.place();
            Some(match (&wanted, o, t, r) {
                (None, Some(_), Some(_), _) => format!("both sides changed {place}"),
                (None, ..) => format!("one side took {place} out, the other one changed it"),
                (Some(None), .., Some(_)) => format!("{place} is there again"),
                (Some(Some(_)), .., None) => format!("{place} is lost"),
                _ => format!("{place} is not as the two sides wrote it"),
            })
        };
        let (Some(o), Some(t), Some(r)) = (o, t, r) else {
            return wrong(self);
        };
        match (b.unwrap_or(o), o, t, r) {
            (
                Data::Map { tag: old_tag, .. },
                Data::Map { tag: our_tag, .. },
                Data::Map { tag: their_tag, .. },
                Data::Map { tag, .. },
            ) => {
                if rule(old_tag, our_tag, their_tag) != Some(tag) {
                    return wrong(self);
                }
                let all = [b, Some(o), Some(t), Some(r)];
                let keys: BTreeSet<&Key> = all.iter().flatten().flat_map(|data| keys(data)).collect();
                keys.into_iter().find_map(|key| {
                    let versions = all.map(|data| data.and_then(|data| entry(data, key)));
                    self.below(Ok(Typed::Step(Step::Key(key.text.clone()))), versions)
                })
            }
            (Data::List { .. }, Data::List { .. }, Data::List { .. }, Data::List { .. }) => {
                let items = [b, Some(o), Some(t), Some(r)].map(|data| data.map(items).unwrap_or_default());
                self.items(items, Group::Items)
            }
            (Data::Text { .. }, Data::Text { value: one, .. }, Data::Text { value: two, .. }, Data::Text { .. })
                if wanted.is_none() && has_blank(one) && has_blank(two) =>
            {
                // a longer text that git joined by lines
                None
            }
            _ => wrong(self),
        }
    }

    /// Fine if one explanation holds: by names, by place, or by counting equal items.
    fn items(&mut self, items: [Vec<&Data>; 4], group: Group) -> Option<String> {
        let mut first = format!("{} has other items than the two sides wrote", self.place());
        let fields: &[&str] = if group == Group::Items {
            &NAMING_FIELDS
        } else {
            &["document"]
        };
        for field in fields {
            let named = items.each_ref().map(|items| by_name(items, field, group));
            let [Some(b), Some(o), Some(t), r] = named else {
                continue;
            };
            let Some(r) = r else {
                let place = self.place();
                return Some(match group {
                    Group::Items => format!("{place} has two items with the same {field}"),
                    Group::Documents => format!("{place} has the same document twice"),
                });
            };
            let all = [b, o, t, r];
            let known: BTreeSet<&String> = all.iter().flat_map(HashMap::keys).collect();
            let mistake = known.into_iter().find_map(|name| {
                let step = match group {
                    Group::Items => Ok(Typed::Item {
                        key: (*field).into(),
                        value: name.clone(),
                    }),
                    Group::Documents => Err(name.clone()),
                };
                self.below(step, all.each_ref().map(|named| named.get(name).copied()))
            });
            first = mistake?;
            break;
        }
        if self.is_right_by_place(&items, group) || self.is_right_by_count(&items, group) {
            return None;
        }
        Some(first)
    }

    fn is_right_by_place(&mut self, items: &[Vec<&Data>; 4], group: Group) -> bool {
        let [b, o, t, r] = items;
        if [o, t, r].iter().any(|side| side.len() != b.len()) {
            return false;
        }
        // an item that moved is not known by its place
        let has_moved = [o, t].iter().any(|side| {
            let all: HashSet<&Data> = side.iter().copied().collect();
            b.iter()
                .zip(side.iter())
                .any(|(old, new)| old != new && all.contains(old))
        });
        let versions = b.iter().zip(o).zip(t).zip(r).map(|(((b, o), t), r)| [*b, *o, *t, *r]);
        !has_moved
            && versions.enumerate().all(|(number, versions)| {
                let [b, o, t, _] = versions;
                let is_same = b == o || b == t || o == t || has_same_names(o, t) && o.title() == t.title();
                let step = match group {
                    Group::Items => Ok(Typed::Step(Step::Index(number))),
                    Group::Documents => Err(format!("document {}", number + 1)),
                };
                is_same && self.below(step, versions.map(Some)).is_none()
            })
    }

    fn is_right_by_count(&mut self, items: &[Vec<&Data>; 4], group: Group) -> bool {
        let mut counts: HashMap<&Data, [usize; 4]> = HashMap::new();
        for (number, items) in items.iter().enumerate() {
            for item in items {
                if let Some(count) = counts.entry(item).or_default().get_mut(number) {
                    *count += 1;
                }
            }
        }
        // an item that both sides changed in part is a merge of its own
        let new = items[3]
            .iter()
            .filter(|item| counts.get(**item).is_some_and(|[b, o, t, _]| b + o + t == 0));
        for new in new.copied().collect::<Vec<_>>() {
            let Some(three) = (group == Group::Items).then(|| self.origin(items, new)).flatten() else {
                return false;
            };
            for (number, item) in three.into_iter().chain([new]).enumerate() {
                if let Some(count) = counts.get_mut(item).and_then(|counts| counts.get_mut(number)) {
                    *count = count.saturating_sub(1);
                }
            }
        }
        counts.values().all(|[b, o, t, r]| r + b == o + t || o == t && t == r)
    }

    /// The three versions of an item that this one can be the merge of.
    fn origin<'data>(&mut self, items: &[Vec<&'data Data>; 4], new: &Data) -> Option<[&'data Data; 3]> {
        let [b, o, t, _] = items;
        let is_like = |item: &&&'data Data| has_same_names(item, new);
        for old in b.iter().filter(is_like) {
            for ours in o.iter().filter(is_like).filter(|ours| *ours != old) {
                for theirs in t.iter().filter(is_like).filter(|theirs| *theirs != old) {
                    self.attempts += 1;
                    if self.attempts > MOST_ATTEMPTS {
                        return None;
                    }
                    let is_merge = self.compare(Some(old), Some(ours), Some(theirs), Some(new)).is_none();
                    if is_merge {
                        return Some([old, ours, theirs]);
                    }
                }
            }
        }
        None
    }
}

fn keys(data: &Data) -> impl Iterator<Item = &Key> {
    let entries = if let Data::Map { entries, .. } = data {
        Some(entries)
    } else {
        None
    };
    entries.into_iter().flat_map(|entries| entries.keys())
}

fn entry<'data>(data: &'data Data, key: &Key) -> One<'data> {
    if let Data::Map { entries, .. } = data {
        entries.get(key)
    } else {
        None
    }
}

fn items(data: &Data) -> Vec<&Data> {
    if let Data::List { items, .. } = data {
        items.iter().collect()
    } else {
        Vec::new()
    }
}

fn has_blank(text: &str) -> bool {
    text.contains(char::is_whitespace)
}

/// True if no field that names an item is different.
fn has_same_names(one: &Data, two: &Data) -> bool {
    NAMING_FIELDS.iter().all(|field| one.field(field) == two.field(field))
}

/// The items by one of their fields, or documents by their titles. `None` if this does not tell them apart.
fn by_name<'data>(items: &[&'data Data], field: &str, group: Group) -> Option<HashMap<String, &'data Data>> {
    let mut named = HashMap::new();
    for item in items {
        let name = match group {
            Group::Items => (item.field(field))
                .or_else(|| item.only_value()?.field(field))?
                .to_string(),
            Group::Documents => item.title()?.show(),
        };
        if named.insert(name, *item).is_some() {
            return None;
        }
    }
    Some(named)
}

/// Both sides took a block out, and one of them has it at another place now.
fn returned_block(b: &Tables, o: &Tables, t: &Tables, names: &Names) -> Option<String> {
    for (gone, data) in b.whole.iter().filter(|(_, data)| data.is_open()) {
        let has_place = |side: &Tables| {
            let around = names.parent(*gone);
            !side.values.contains_key(gone) && around.is_some_and(|around| side.values.contains_key(&around))
        };
        if !has_place(o) || !has_place(t) {
            continue;
        }
        let is_moved = |(place, new): (&Place, &&Data)| {
            !b.values.contains_key(place) && names.has_same_name(*place, *gone) && new == data
        };
        if o.whole.iter().chain(&t.whole).any(is_moved) {
            let gone = names.show(*gone);
            return Some(format!("both sides took {gone} out, and it is at another place again"));
        }
    }
    None
}

/// Both sides wrote the same new comment, and git kept both.
fn double_comment(b: &Tables, o: &Tables, t: &Tables, r: &Tables, names: &Names) -> Option<String> {
    let comments = |tables: &Tables<'_>, place: Place| {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for table in [&tables.above, &tables.lines] {
            let lines = table.get(&place).copied().unwrap_or_default();
            for line in lines
                .iter()
                .map(|line| line.trim())
                .filter(|line| line.starts_with('#'))
            {
                *counts.entry(line.to_string()).or_default() += 1;
            }
        }
        counts
    };
    r.order.iter().copied().find_map(|place| {
        let [old, one, two, all] = [b, o, t, r].map(|tables| comments(tables, place));
        let new = |side: &HashMap<String, usize>| -> HashMap<String, usize> {
            let count = |line: &String| old.get(line).copied().unwrap_or_default();
            let more = side
                .iter()
                .map(|(line, times)| (line.clone(), times.saturating_sub(count(line))));
            more.filter(|(_, times)| *times > 0).collect()
        };
        let (ours, theirs) = (new(&one), new(&two));
        let is_double = |line: &String| all.get(line) > one.get(line);
        let is_found = !ours.is_empty() && ours == theirs && ours.keys().all(is_double);
        is_found.then(|| format!("the comment above {} is there twice", names.show(place)))
    })
}
