//! Looks for data and comments in a clean result of git that neither side wrote.

use super::alike::{Lone, Look, Numbers, Pair, count_names, pairs};
use super::data::{Data, DoubleKey, Key, NAMING_FIELDS, SECOND_NAMES, Title, twice};
use super::read::LineKind;
use super::tables::{Item, Names, Place, Tables, Text, is_comment};
use super::{Doubt, allowed, count_each, each, rule};
use crate::address::Address;
use crate::path::{Step, Typed};
use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap, HashSet};

/// More comparisons than this are not made for one file.
const MOST_STEPS: usize = 2_000_000;
/// The same for one list without names, and for all of them together.
const MOST_TRIES: usize = 500_000;
const MOST_TRIES_IN_ALL: usize = 5_000_000;

/// What a text has that git joined.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Finding {
    /// Neither side wrote it like this.
    Mistake(String),
    /// It is right as far as anybody can tell, but both sides changed the same place in it.
    Look(String),
    /// Nothing is wrong, but a part was left out, such as a map in which a key was there twice before.
    NotAll(String),
}

/// What is said about a text without a mistake.
#[derive(Debug, Default)]
struct Told {
    /// What both sides changed.
    places: Vec<String>,
    left_out: Option<String>,
}

/// Judges a text that git joined from the lines of both sides. `Err` if not everything in it can be judged.
pub(crate) fn judge(base: &str, ours: &str, theirs: &str, joined: &str) -> Result<Option<Finding>, Doubt> {
    let mut told = Told::default();
    if let Some(mistake) = find_mistake([base, ours, theirs], joined, &mut told)? {
        return Ok(Some(Finding::Mistake(mistake)));
    }
    let Told { mut places, left_out } = told;
    let mut known = HashSet::new();
    places.retain(|place| known.insert(place.clone()));
    let Some(first) = places.first() else {
        return Ok(left_out.map(Finding::NotAll));
    };
    let more = match places.len() {
        1 => String::new(),
        2 => " (and one more place)".into(),
        count => format!(" (and {} more places)", count - 1),
    };
    let doubt = left_out.map(|reason| format!(", and not all lines could be checked: {reason}"));
    Ok(Some(Finding::Look(format!(
        "{first}{more}{}",
        doubt.unwrap_or_default()
    ))))
}

/// The first mistake.
fn find_mistake([base, ours, theirs]: [&str; 3], joined: &str, told: &mut Told) -> Result<Option<String>, Doubt> {
    let read = |text, name| Text::with_data(text).map_err(|doubt| doubt.about(name));
    let (b, o, t) = (read(base, "the base"), read(ours, "ours")?, read(theirs, "theirs")?);
    let r = match Text::read(joined) {
        Ok(text) => text,
        Err(doubt) => {
            return Ok(Some(format!("the result cannot be used: {}", doubt.0)));
        }
    };
    if r.documents.is_empty() {
        return Ok(Some("no entry is left".into()));
    }
    if let Some(double) = new_double([&o, &t], &r) {
        return Ok(Some(double));
    }
    let b = b?;
    let sides = [&b, &o, &t];
    let texts = [&b, &o, &t, &r];
    let [b_lines, o_lines, t_lines, r_lines] = each(texts.map(Text::with_aliases))?;
    let mut search = Search::default();
    let mistake = search.documents([
        documents(&b, b_lines.as_deref()),
        documents(&o, o_lines.as_deref()),
        documents(&t, t_lines.as_deref()),
        documents(&r, r_lines.as_deref()),
    ]);
    if mistake.is_some() {
        return Ok(mistake);
    }
    if search.steps > MOST_STEPS {
        return Err(Doubt::new("there are too many entries to compare"));
    }
    if sides.iter().any(|text| text.source.versions() != r.source.versions()) {
        return Err(Doubt::other_version());
    }
    if let Some(double) = double_comment(texts) {
        return Ok(Some(double));
    }
    let mut names = Names::default();
    let count = r.documents.len();
    let by_title = count > 1 && texts.iter().all(|text| text.titles().is_some());
    let has_same_documents = by_title || sides.iter().all(|text| text.documents.len() == count);
    let tables = each(texts.map(|text| Tables::of(text, by_title, false, &mut names)))?;
    let tables = tables.each_ref();
    let moved = returned_block(tables, &names).or_else(|| moved_line(tables, &names, texts));
    if let Some(moved) = moved.filter(|_| has_same_documents) {
        return Ok(Some(moved));
    }
    told.places = search.places;
    let doubles = sides.iter().zip(["the base", "ours", "theirs"]);
    let double = doubles
        .filter_map(|(text, name)| Some(format!("in {name}, {}", text.double_keys.first()?.show())))
        .next();
    let too_long = search.too_long;
    told.left_out = double.or_else(|| Some(format!("{} has too many changed items to compare", too_long?)));
    Ok(None)
}

/// A key or an anchor that is there twice, but not in one of the sides.
fn new_double(sides: [&Text; 2], r: &Text) -> Option<String> {
    // the place of a key does not say in which item it is, so an old one can have the same
    let mut old = HashSet::new();
    let mut counts: HashMap<&Vec<String>, [usize; 2]> = HashMap::new();
    let written = |text: &Text, double: &DoubleKey| double.lines.map(|line| text.source.line(line).trim().to_string());
    for (text, count) in sides.iter().zip(0..) {
        for double in &text.double_keys {
            old.insert((&double.place, written(text, double)));
            let count = counts.entry(&double.place).or_default().get_mut(count);
            count.into_iter().for_each(|count| *count += 1);
        }
    }
    let mut left: HashMap<_, usize> = counts.iter().map(|(place, [o, t])| (*place, o + t)).collect();
    let mut one_more = None;
    for double in &r.double_keys {
        if !old.contains(&(&double.place, written(r, double))) {
            return Some(double.show());
        }
        match left.get_mut(&double.place).filter(|left| **left > 0) {
            Some(left) => *left -= 1,
            None => one_more = one_more.or(Some(double)),
        }
    }
    if let Some(double) = one_more {
        return Some(double.show());
    }
    let old: HashSet<&String> = sides
        .iter()
        .flat_map(|text| &text.source.double_anchors)
        .map(|(name, _)| name)
        .collect();
    let double = r.source.double_anchors.iter().find(|(name, _)| !old.contains(name));
    double.map(|(name, lines)| twice("anchor", name, *lines))
}

/// What the lines at a place say, with their aliases and merge keys as they stand.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Written<'data> {
    Here(Option<&'data Data>),
    /// The data comes out of this alias, or out of these merge keys.
    Elsewhere(&'data Data),
}

impl<'data> Written<'data> {
    /// What is written below, if `find` looks for it.
    fn below(self, find: impl FnOnce(&'data Data) -> Option<&'data Data>) -> Written<'data> {
        match self {
            Written::Here(Some(data)) if data.is_alias() => Written::Elsewhere(data),
            Written::Here(Some(data)) => match (find(data), data.merge_keys()) {
                (None, Some(merged)) => Written::Elsewhere(merged),
                (found, _) => Written::Here(found),
            },
            Written::Here(None) | Written::Elsewhere(_) => self,
        }
    }

    /// True if no change at another place can change this.
    fn is_complete(self) -> bool {
        match self {
            Written::Here(data) => data.is_none_or(|data| !data.has_aliases()),
            Written::Elsewhere(_) => false,
        }
    }
}

/// An entry in one of the four texts.
#[derive(Clone, Copy, Debug)]
struct One<'data> {
    data: Option<&'data Data>,
    written: Written<'data>,
}

impl<'data> One<'data> {
    const NOTHING: One<'static> = One {
        data: None,
        written: Written::Here(None),
    };

    fn entry(self, key: &Key) -> One<'data> {
        One {
            data: self.data.and_then(|data| data.entry(key)),
            written: self.written.below(|data| data.entry(key)),
        }
    }

    fn items(self) -> List<'data> {
        let item = |(number, data)| One {
            data: Some(data),
            written: self.written.below(|data| data.items().get(number)),
        };
        List {
            items: self
                .data
                .map(Data::items)
                .unwrap_or_default()
                .iter()
                .enumerate()
                .map(item)
                .collect(),
            missing: One {
                data: None,
                written: self.written.below(|_| None),
            },
        }
    }
}

/// The items of a list, or the documents of a text.
#[derive(Debug)]
struct List<'data> {
    items: Vec<One<'data>>,
    /// Stands for an item that is not in it.
    missing: One<'data>,
}

fn documents<'data>(text: &'data Text, with_aliases: Option<&'data [Data]>) -> List<'data> {
    let written = with_aliases.unwrap_or(&text.documents);
    let documents = text.documents.iter().zip(written).map(|(data, written)| One {
        data: Some(data),
        written: Written::Here(Some(written)),
    });
    List {
        // nothing stands behind the last `---`
        items: documents.filter(|one| !one.data.is_some_and(Data::is_null)).collect(),
        missing: One::NOTHING,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Group {
    Items,
    Documents,
}

/// The names that a side can have changed.
fn new_names(entries: &[Entry]) -> Vec<Pair> {
    let is_in = |entry: &Entry, list: usize| entry.versions.get(list).is_some_and(|one| one.data.is_some());
    let mut numbers = Numbers::default();
    let mut only_in = |list: usize, other: usize| -> Vec<Lone> {
        let entries = entries.iter().enumerate();
        let lone = entries.filter(|(_, entry)| is_in(entry, list) && !is_in(entry, other));
        let lone = lone.map(|(place, entry)| Lone {
            place,
            number: entry.numbers.get(list).copied(),
            look: Look::with_name(
                entry.versions.get(list).and_then(|one| one.data),
                entry.name,
                &mut numbers,
            ),
        });
        lone.collect()
    };
    let sides = [1, 2].map(|side| pairs(&only_in(0, side), &only_in(side, 0)));
    sides.concat()
}

/// The versions of an entry in the base, ours, theirs and the result.
type Versions<'data> = [One<'data>; 4];

/// An entry with a name: a key of a map, an item, or a document.
struct Entry<'name, 'data> {
    name: &'name str,
    step: NextStep,
    versions: Versions<'data>,
    /// False if it is only known by its first entry.
    is_named: bool,
    /// Its number in each list. The keys of a map are sorted.
    numbers: [usize; 4],
}

/// How messages lead to an entry.
#[derive(Clone, Debug)]
enum NextStep {
    Document(String),
    Entry(Typed),
    /// The name could be a secret, so it is a number, and this field is the name. The item is in the result, or only in
    /// this version.
    Number(usize, &'static str, Option<&'static str>),
}

#[derive(Debug, Default)]
struct Search<'data> {
    /// Empty if there is only one.
    document: String,
    path: Vec<Typed>,
    /// The version in which the items of the path are counted, if it is not the result.
    counted_in: Option<&'static str>,
    /// The entries around this one.
    around: Vec<Versions<'data>>,
    /// The answers for lists that were compared before. In lists of lists, each of them is met many times.
    lists: HashMap<[Option<*const Data>; 4], Option<String>>,
    steps: usize,
    /// The attempts to explain the items of the outermost list without names.
    tries: usize,
    tries_in_all: usize,
    is_inside: bool,
    /// The first list with too many of them.
    too_long: Option<String>,
    /// What both sides changed although the result can be right.
    places: Vec<String>,
    /// An item could be explained as a merge, but not for sure.
    looks_alike: bool,
}

impl<'data> Search<'data> {
    fn place(&self) -> String {
        let path = Address::from_steps(self.path.clone()).to_string();
        let place = match (self.document.is_empty(), path.is_empty()) {
            (true, true) => "the file".into(),
            (true, false) => path,
            (false, true) => self.document.clone(),
            (false, false) => format!("{}: {path}", self.document),
        };
        match self.counted_in {
            Some(version) => format!("{place} of {version}"),
            None => place,
        }
    }

    /// Does this at the place that is one step further.
    fn at<T>(&mut self, step: NextStep, call: impl FnOnce(&mut Self) -> T) -> T {
        let (depth, counted_in) = (self.path.len(), self.counted_in);
        let document = self.document.clone();
        match step {
            NextStep::Document(name) => self.document = name,
            NextStep::Entry(step) => self.path.push(step),
            NextStep::Number(number, _, version) => {
                self.path.push(Typed::Step(Step::Index(number)));
                self.counted_in = version;
            }
        }
        let found = call(self);
        self.path.truncate(depth);
        (self.document, self.counted_in) = (document, counted_in);
        found
    }

    /// Such as `steps[1] and steps[4]`: the items of the result for which this is true.
    fn places_of(&mut self, items: &[One], group: Group, is_wanted: impl Fn(&One) -> bool) -> String {
        let found = items.iter().enumerate().filter(|(_, one)| is_wanted(one));
        let places = found.map(|(number, _)| self.at(NextStep::nth(number, group), |search| search.place()));
        let places: Vec<_> = places.collect();
        match places.split_last() {
            Some((last, others)) if !others.is_empty() => format!("{} and {last}", others.join(", ")),
            _ => places.concat(),
        }
    }

    fn documents(&mut self, lists: [List<'data>; 4]) -> Option<String> {
        if let [[b], [o], [t], [r]] = lists.each_ref().map(|list| list.items.as_slice()) {
            self.compare([*b, *o, *t, *r])
        } else {
            self.items(&lists, Group::Documents)
        }
    }

    /// The first place whose data neither side wrote.
    fn compare(&mut self, versions: Versions<'data>) -> Option<String> {
        self.steps += 1;
        let [b, o, t, r] = versions.map(|one| one.data);
        let wanted = rule(b, o, t);
        if wanted == Some(r) || self.steps > MOST_STEPS {
            return None;
        }
        if [b, o, t, r].contains(&Some(&Data::Unclear)) {
            return None;
        }
        let (Some(o), Some(t), Some(r)) = (o, t, r) else {
            return self.wrong(versions);
        };
        let data = [b.unwrap_or(o), o, t, r];
        if rule(data[0].tag(), o.tag(), t.tag()) != Some(r.tag()) {
            return self.wrong(versions);
        }
        if data.iter().all(|data| matches!(data, Data::Map { .. })) {
            let keys: BTreeSet<&Key> = data.into_iter().flat_map(Data::keys).collect();
            self.around.push(versions);
            let entries = keys.into_iter().enumerate().map(|(number, key)| Entry {
                name: &key.text,
                step: NextStep::Entry(Typed::Step(Step::Key(key.text.clone()))),
                versions: versions.map(|one| one.entry(key)),
                is_named: true,
                numbers: [number; 4],
            });
            let found = self.entries(&entries.collect::<Vec<_>>());
            self.around.pop();
            return found;
        }
        if data.iter().all(|data| matches!(data, Data::List { .. })) {
            let same = versions.map(|one| one.data.map(std::ptr::from_ref));
            if let Some(known) = self.lists.get(&same) {
                return known.clone();
            }
            let known = self.places.len();
            self.around.push(versions);
            let mut found = self.items(&versions.map(One::items), Group::Items);
            self.around.pop();
            if self.is_as_written(versions) {
                self.places.truncate(known);
                found = None;
            }
            self.lists.insert(same, found.clone());
            return found;
        }
        if let [
            Data::Text { value: old, .. },
            Data::Text { value: ours, .. },
            Data::Text { value: theirs, .. },
            Data::Text { value: new, .. },
        ] = data
            && wanted.is_none()
            && data
                .iter()
                .any(|data| matches!(data, Data::Text { value, .. } if value.contains(is_gap)))
            && is_joined([if b.is_some() { old } else { "" }, ours, theirs, new])
        {
            // a longer text that git joined by lines
            return None;
        }
        self.wrong(versions)
    }

    /// Names the place, except if a side wrote it like this and the other one only changed what an alias led to before.
    fn wrong(&mut self, versions: Versions<'data>) -> Option<String> {
        let [.., r] = versions;
        if self.is_as_written(versions) {
            return None;
        }
        if !r.written.is_complete() && (follows(versions) || self.is_inside_of_one_change()) {
            self.uses_changed_anchor();
            return None;
        }
        Some(self.reason(versions))
    }

    fn uses_changed_anchor(&mut self) {
        let place = self.place();
        self.places
            .push(format!("{place} uses an anchor that the other side changed"));
    }

    fn is_as_written(&self, versions: Versions<'data>) -> bool {
        let [.., r] = versions;
        r.written.is_complete() && (follows(versions) || r.data.is_some() && self.is_inside_of_one_change())
    }

    fn reason(&self, versions: Versions<'data>) -> String {
        let place = self.place();
        let [b, o, t, r] = versions.map(|one| one.data);
        match (rule(b, o, t), r) {
            (None, _) if o.is_some() && t.is_some() => format!("both sides changed {place}"),
            (None, _) => format!("one side took {place} out, the other one changed it"),
            (Some(None), Some(_)) => format!("{place} is there again"),
            (Some(Some(_)), None) => format!("{place} is lost"),
            _ => format!("{place} is not as the two sides wrote it"),
        }
    }

    fn is_inside_of_one_change(&self) -> bool {
        self.around.iter().any(|around| follows(*around))
    }

    /// Compares entries that have names. One that got another name on a side is still the same entry.
    fn entries(&mut self, entries: &[Entry<'_, 'data>]) -> Option<String> {
        let mut known: HashSet<usize> = HashSet::new();
        let mut pairs = None;
        for (place, entry) in entries.iter().enumerate() {
            if known.contains(&place) {
                continue;
            }
            if let Some(mistake) = self.at(entry.step.clone(), |search| search.compare(entry.versions)) {
                let pairs = pairs.get_or_insert_with(|| new_names(entries));
                let mut pairs = pairs.iter().filter(|pair| pair.places.contains(&place));
                let Some(pair) = pairs.find(|pair| self.is_same_entry(entries, **pair)) else {
                    return Some(mistake);
                };
                known.extend(pair.places);
            }
        }
        None
    }

    /// True if the result is right with the old and the new name of this entry.
    fn is_same_entry(&mut self, entries: &[Entry<'_, 'data>], pair: Pair) -> bool {
        let [Some(before), Some(after)] = pair.places.map(|place| entries.get(place)) else {
            return false;
        };
        let newer = |old: One<'data>, new: One<'data>| if new.data.is_some() { new } else { old };
        let ([b, o, t, gone], [_, ours, theirs, r]) = (before.versions, after.versions);
        let count = self.places.len();
        let is_right =
            gone.data.is_none() && r.data.is_some() && self.compare([b, newer(o, ours), newer(t, theirs), r]).is_none();
        if !is_right {
            self.places.truncate(count);
        } else if (ours.data.is_none() || theirs.data.is_none()) && (before.is_named || pair.has_more) {
            let [old, new] = [before, after].map(|entry| self.at(entry.step.clone(), |search| search.place()));
            self.places.push(match after.step {
                NextStep::Number(_, field, _) => {
                    format!("{new} got another {field} on one side, and the other side changed something in it")
                }
                _ => format!("{old} is gone on one side, and what the other side changed in it is in {new} now"),
            });
        }
        is_right
    }

    /// A list that takes too many attempts is left out.
    fn items(&mut self, lists: &[List<'data>; 4], group: Group) -> Option<String> {
        if self.tries_in_all > MOST_TRIES_IN_ALL {
            return None;
        }
        let mut found = self.explain(lists, group);
        if self.tries > MOST_TRIES {
            let place = self.place();
            self.too_long.get_or_insert(place);
            found = None;
        }
        if !self.is_inside {
            self.tries_in_all += self.tries;
            self.tries = 0;
        }
        found
    }

    /// Fine if one explanation holds: by names, by place, or by counting equal items.
    fn explain(&mut self, lists: &[List<'data>; 4], group: Group) -> Option<String> {
        let [b, o, t, r] = lists
            .each_ref()
            .map(|list| list.items.iter().map(|one| one.data).collect::<Vec<_>>());
        // there is only something to explain if both sides changed the list
        let wanted = rule(&b, &o, &t);
        if wanted == Some(&r) {
            return None;
        }
        let place = self.place();
        self.looks_alike = false;
        let mut mistake = None;
        let ways: Vec<By> = match group {
            Group::Items => NAMING_FIELDS
                .map(By::Field)
                .into_iter()
                .chain([By::FirstEntry])
                .collect(),
            Group::Documents => vec![By::Title],
        };
        for by in ways {
            let named = lists.each_ref().map(|list| Named::of(list, by));
            let [Ok(b), Ok(o), Ok(t), r] = named else {
                continue;
            };
            let r = match (r, by) {
                (Ok(r), _) => r,
                (Err(None), _) => continue,
                // two new ones can start alike
                (Err(Some(name)), By::FirstEntry) if !b.items.contains_key(&name) => continue,
                (Err(Some(name)), By::Field(_))
                    if !b.items.contains_key(&name) && has_second_names(lists, by, &name) =>
                {
                    continue;
                }
                (Err(Some(name)), _) => {
                    let what = match by {
                        By::Field(field) => field,
                        By::FirstEntry => name.split_once(": ").map_or("name", |(key, _)| key),
                        By::Title => "kind and name",
                    };
                    let [.., r] = lists;
                    let places = self.places_of(&r.items, group, |one| name_by(one, by).as_ref() == Some(&name));
                    return Some(format!("{places} have the same {what}, which neither side wrote"));
                }
            };
            let named = [&b, &o, &t, &r];
            let known: BTreeSet<&String> = named.iter().flat_map(|named| &named.order).collect();
            let entries = known.into_iter().map(|name| Entry {
                name,
                step: NextStep::to(name, by, named.map(|named| named.numbers.get(name).copied())),
                versions: named.map(|named| named.item(name)),
                is_named: match by {
                    By::FirstEntry => name
                        .split_once(": ")
                        .is_some_and(|(key, _)| NAMING_FIELDS.contains(&key)),
                    By::Field(_) | By::Title => true,
                },
                numbers: named.map(|named| named.numbers.get(name).copied().unwrap_or_default()),
            });
            let told = self.places.len();
            mistake = self.entries(&entries.collect::<Vec<_>>());
            if mistake.is_none() {
                let order = rule(&b.order, &o.order, &t.order);
                let is_other = order.is_some_and(|order| *order != r.order);
                return is_other.then(|| format!("{place} has another order than the two sides wrote"));
            }
            self.places.truncate(told);
            break;
        }
        let mut counted = count(lists, |one| one.data);
        let mut looks = Vec::new();
        let mut numbers = Numbers::default();
        for item in &mut counted {
            let [b, o, t, _] = item.before;
            if b != o || b != t {
                item.look.count_words(&mut numbers);
            }
            looks.push((&mut item.look, [b, o, t]));
        }
        count_names(&mut looks);
        let likes = [1, 2].map(|side| {
            let (likes, tries) = Likes::of(&counted, side);
            self.tries += tries;
            likes
        });
        if self.tries > MOST_TRIES {
            return None;
        }
        let known = self.places.len();
        let was_inside = std::mem::replace(&mut self.is_inside, true);
        let is_right = self.is_right_by_place(lists, group, &counted, &likes);
        self.is_inside = was_inside;
        if is_right {
            return None;
        }
        self.places.truncate(known);
        if wanted.is_none() && mistake.is_none() {
            // if both sides have the same items, the result has to have them too
            let is_same = counted.iter().all(|item| matches!(item.before, [_, o, t, _] if o == t));
            let is_complete = |item: &Counted| matches!(item.before, [_, o, _, r] if o == r);
            let is_explained = if is_same {
                counted.iter().all(is_complete)
            } else {
                let was_inside = std::mem::replace(&mut self.is_inside, true);
                let is_explained = self.is_explained(&mut counted, group, &likes);
                self.is_inside = was_inside;
                is_explained || counted.iter().all(Counted::is_right)
            };
            if is_explained {
                return None;
            }
            if is_same && !counted.iter().any(Counted::is_double) {
                return Some(format!("{place} has lost an item that both sides kept"));
            }
        }
        if mistake.is_some() {
            return mistake;
        }
        if let Some(double) = counted.iter().find(|item| item.is_double()) {
            let same = double.one.data;
            let [.., r] = lists;
            let places = self.places_of(&r.items, group, |one| one.data == same);
            return Some(format!("{places} are the same, which neither side wrote"));
        }
        if counted.iter().all(Counted::is_right) {
            // the ones that are not counted can be the reason
            let is_clear = |one: &One| one.data != Some(&Data::Unclear);
            let are_clear = lists.iter().flat_map(|list| &list.items).all(is_clear);
            return are_clear.then(|| format!("{place} has another order than the two sides wrote"));
        }
        // only what an alias leads to can differ from what a side wrote
        let as_written = lists
            .each_ref()
            .map(|list| list.items.iter().map(|one| one.written).collect::<Vec<_>>());
        let [b, o, t, r] = &as_written;
        let is_right = match rule(b, o, t) {
            Some(wanted) => wanted == r,
            None => count(lists, |one| match one.written {
                Written::Here(data) => data,
                Written::Elsewhere(_) => None,
            })
            .iter()
            .all(Counted::is_right),
        };
        if is_right && as_written.iter().flatten().any(|one| !one.is_complete()) {
            if r.iter().any(|one| !one.is_complete()) {
                self.uses_changed_anchor();
            }
            return None;
        }
        let one = if group == Group::Items { "item" } else { "document" };
        Some(if self.looks_alike {
            format!("in {place}, more than one {one} can be the changed one")
        } else {
            format!("{place} has other {one}s than the two sides wrote")
        })
    }

    fn is_right_by_place(
        &mut self,
        lists: &[List<'data>; 4],
        group: Group,
        counted: &[Counted],
        likes: &[Likes; 2],
    ) -> bool {
        let [b, o, t, r] = lists.each_ref().map(|list| &list.items);
        if [o, t, r].iter().any(|side| side.len() != b.len()) {
            return false;
        }
        // an item that moved is not known by its place
        let has_moved = [o, t].iter().any(|side| {
            let all: HashSet<Option<&Data>> = side.iter().map(|one| one.data).collect();
            b.iter()
                .zip(side.iter())
                .any(|(old, new)| old.data != new.data && all.contains(&old.data))
        });
        let places: HashMap<_, _> = counted
            .iter()
            .enumerate()
            .map(|(place, item)| (item.one.data, place))
            .collect();
        let place_of = |one: &One| places.get(&one.data).copied().unwrap_or_default();
        let versions = b.iter().zip(o).zip(t).zip(r).map(|(((b, o), t), r)| [*b, *o, *t, *r]);
        !has_moved
            && versions.enumerate().all(|(number, versions)| {
                let [b, o, t, _] = versions.map(|one| one.data);
                let is_same =
                    b == o || b == t || o == t || NamesOf::item(o).fit(&NamesOf::item(t)) && title(o) == title(t);
                let [old, ours, theirs, _] = versions.each_ref().map(place_of);
                let mut sides = likes.iter().zip([ours, theirs]);
                let is_sure = b == o
                    || b == t
                    || sides.all(|(likes, new)| old == new || likes.is_changed_into(counted, [old, new], true));
                is_same
                    && is_sure
                    && self
                        .at(NextStep::nth(number, group), |search| search.compare(versions))
                        .is_none()
            })
    }

    /// Each item is there as often as both sides together want it, or it is the merge of two changes of one item.
    fn is_explained(&mut self, counted: &mut [Counted<'data>], group: Group, likes: &[Likes; 2]) -> bool {
        let mut merges = HashMap::new();
        for odd in (0..counted.len()).filter(|place| !counted.get(*place).is_some_and(Counted::is_right)) {
            let found = self.merges_with(counted, group, Some(likes), odd);
            if found.is_empty() {
                self.looks_alike = !self.merges_with(counted, group, None, odd).is_empty();
                return false;
            }
            merges.insert(odd, found);
        }
        let is_explained = self.fit_together(counted, group, likes, &mut merges);
        self.looks_alike = false;
        is_explained
    }

    /// Takes the four items of a merge out of the count until nothing is odd any more.
    fn fit_together(
        &mut self,
        counted: &mut [Counted<'data>],
        group: Group,
        likes: &[Likes; 2],
        merges: &mut HashMap<usize, Vec<[usize; 4]>>,
    ) -> bool {
        let Some(odd) = counted.iter().position(|item| !item.is_right()) else {
            return true;
        };
        let found = match merges.get(&odd) {
            Some(found) => found.clone(),
            None => self.merges_with(counted, group, Some(likes), odd),
        };
        merges.insert(odd, found.clone());
        for places in found {
            self.tries += 1;
            if self.tries > MOST_TRIES {
                return false;
            }
            if take(counted, places) {
                if self.fit_together(counted, group, likes, merges) {
                    return true;
                }
                put_back(counted, places);
            }
        }
        false
    }

    /// All ways in which an item can be one of the four: the old one, that of each side, and the merge of them.
    /// Without `likes`, also the ones that are not for sure, but only the first of them.
    fn merges_with(
        &mut self,
        counted: &[Counted<'data>],
        group: Group,
        likes: Option<&[Likes; 2]>,
        item: usize,
    ) -> Vec<[usize; 4]> {
        const MOST_UNSURE: usize = 20_000;
        let most = likes.map_or(self.tries + MOST_UNSURE, |_| MOST_TRIES);
        let places = |is_wanted: fn([usize; 4]) -> bool| -> Vec<usize> {
            let items = counted.iter().enumerate();
            let wanted = items.filter(|(_, item)| is_wanted(item.counts));
            wanted.map(|(place, _)| place).collect()
        };
        let roles = [
            places(|[b, o, t, _]| b > o && b > t),
            places(|[b, o, _, _]| o > b),
            places(|[b, _, t, _]| t > b),
            places(|[b, _, _, r]| r > b),
        ];
        let mut found = Vec::new();
        for role in 0..roles.len() {
            let mut roles = roles.clone();
            match roles.get_mut(role).filter(|places| places.contains(&item)) {
                Some(places) => *places = vec![item],
                None => continue,
            }
            let [olds, ours, theirs, news] = &roles;
            for old in olds.iter().copied() {
                let changed = |side: usize, places: &[usize]| -> Vec<usize> {
                    let likes = likes.and_then(|likes| likes.get(side));
                    let is_sure =
                        |new: &usize| likes.is_none_or(|likes| likes.is_changed_into(counted, [old, *new], false));
                    places.iter().copied().filter(is_sure).collect()
                };
                let (ours, theirs) = (changed(0, ours), changed(1, theirs));
                let sides = ours
                    .iter()
                    .flat_map(|our| theirs.iter().map(move |their| [*our, *their]));
                for ([our, their], new) in sides.flat_map(|sides| news.iter().map(move |new| (sides, *new))) {
                    if self.tries > most {
                        return found;
                    }
                    let places = [old, our, their, new];
                    let count = self.places.len();
                    if found.contains(&places) || !self.is_merge(counted, places, group) {
                        self.places.truncate(count);
                        continue;
                    }
                    found.push(places);
                    if likes.is_none() {
                        self.places.truncate(count);
                        return found;
                    }
                }
            }
        }
        found
    }

    /// True if the last item can be the merge of the others.
    fn is_merge(&mut self, counted: &[Counted<'data>], places: [usize; 4], group: Group) -> bool {
        self.tries += 1;
        let items = places.map(|place| counted.get(place));
        let [Some(old), Some(ours), Some(theirs), Some(new)] = items else {
            return false;
        };
        let is_open = |data: &Data| match data {
            Data::Text { value, .. } => value.contains(is_gap),
            _ => true,
        };
        let fits = |side: &Counted| {
            let (Some(old), Some(side), Some(new)) = (old.one.data, side.one.data, new.one.data) else {
                return false;
            };
            let is_kept = |key: &Key| {
                let value = side.entry(key);
                value == old.entry(key) || value == new.entry(key) || value.is_some_and(is_open)
            };
            is_open(side) && old.keys().chain(side.keys()).all(is_kept)
        };
        let has_new_name = [ours, theirs].map(|side| !old.names.fit(&side.names));
        let is_named = [ours, theirs]
            .into_iter()
            .zip(has_new_name)
            .all(|(side, has_new_name)| !has_new_name || side.names == new.names);
        let versions = [old, ours, theirs, new].map(|item| item.one);
        let is_merge = is_named && fits(ours) && fits(theirs) && self.compare(versions).is_none();
        if is_merge && has_new_name.iter().filter(|is_new| **is_new).count() == 1 {
            let place = self.at(NextStep::nth(new.number.unwrap_or_default(), group), |search| {
                search.place()
            });
            self.places.push(format!(
                "{place} got another name on one side, and the other side changed something in it"
            ));
        }
        is_merge
    }
}

/// How much the items that a side took out are like the ones that it added.
#[derive(Debug, Default)]
struct Likes {
    side: usize,
    /// For an item, how much the most similar one is like it, and if there is only one like that.
    highest: HashMap<usize, (usize, bool)>,
}

impl Likes {
    /// `side` is 1 for ours and 2 for theirs. Also returns how many tries it took.
    fn of(counted: &[Counted], side: usize) -> (Likes, usize) {
        let mut highest = HashMap::new();
        let of_kind = |kind: Ordering| {
            let items = counted.iter().enumerate();
            let is_wanted = move |(_, item): &(usize, &Counted)| {
                let count = |list: usize| item.before.get(list).copied().unwrap_or_default();
                count(side).cmp(&count(0)) == kind
            };
            items.filter(is_wanted).collect::<Vec<_>>()
        };
        let (olds, news) = (of_kind(Ordering::Less), of_kind(Ordering::Greater));
        const COMPARED_IN_ONE_TRY: usize = 4;
        let count = olds.len() * news.len() / COMPARED_IN_ONE_TRY;
        if count > MOST_TRIES {
            return (Likes::default(), count);
        }
        for ((old, one), (new, two)) in olds.iter().flat_map(|old| news.iter().map(move |new| (*old, *new))) {
            let likeness = one.look.likeness(&two.look);
            for place in [old, new] {
                let found: Option<&(usize, bool)> = highest.get(&place);
                match found.map(|(highest, _)| likeness.cmp(highest)) {
                    None | Some(Ordering::Greater) => highest.insert(place, (likeness, true)),
                    Some(Ordering::Equal) => highest.insert(place, (likeness, false)),
                    Some(Ordering::Less) => None,
                };
            }
        }
        (Likes { side, highest }, count)
    }

    /// True if this side can have changed the item `old` into `new`, and no other item fits better.
    fn is_changed_into(&self, counted: &[Counted], [old, new]: [usize; 2], is_same_place: bool) -> bool {
        let (Some(one), Some(two)) = (counted.get(old), counted.get(new)) else {
            return false;
        };
        one.look.is_same(&two.look, self.side).unwrap_or_else(|| {
            let own = one.look.likeness(&two.look);
            [old, new].iter().all(|place| {
                let highest = self.highest.get(place);
                highest.is_none_or(|(highest, is_alone)| own == *highest && (is_same_place || *is_alone))
            })
        })
    }
}

/// An item with how often each list has it.
#[derive(Debug)]
struct Counted<'data> {
    one: One<'data>,
    names: NamesOf<'data>,
    look: Look<'data>,
    counts: [usize; 4],
    /// The counts before a merge was taken out of them.
    before: [usize; 4],
    /// Its first number in the result.
    number: Option<usize>,
}

impl Counted<'_> {
    /// A new item of both sides is there once.
    fn is_right(&self) -> bool {
        let [b, o, t, r] = self.counts;
        allowed([b, o, t]).contains(&r) && r <= o.max(t)
    }

    /// Neither side has it as often as the result.
    fn is_double(&self) -> bool {
        let [_, o, t, r] = self.counts;
        r > 1 && r > o.max(t)
    }
}

/// The number of the result among the four lists.
const RESULT: usize = 3;

/// The different items of all lists.
fn count<'data>(lists: &[List<'data>; 4], by: impl Fn(&One<'data>) -> Option<&'data Data>) -> Vec<Counted<'data>> {
    let mut places = HashMap::new();
    let mut counted: Vec<Counted> = Vec::new();
    for (number, list) in lists.iter().enumerate() {
        // nobody knows what is in a map with a key that is there twice
        let items = list.items.iter().enumerate();
        for (at, one) in items.filter(|(_, one)| one.data != Some(&Data::Unclear)) {
            let place = *places.entry(by(one)).or_insert(counted.len());
            if place == counted.len() {
                counted.push(Counted {
                    one: *one,
                    names: NamesOf::item(one.data),
                    look: Look::of(one.data),
                    counts: [0; 4],
                    before: [0; 4],
                    number: None,
                });
            }
            if let Some(item) = counted.get_mut(place) {
                item.counts.get_mut(number).into_iter().for_each(|count| *count += 1);
                item.number = item.number.or((number == RESULT).then_some(at));
            }
        }
    }
    counted.iter_mut().for_each(|item| item.before = item.counts);
    counted
}

/// False if one of the four is not left.
fn take(counted: &mut [Counted], places: [usize; 4]) -> bool {
    let counts = |(role, place): (usize, usize)| counted.get(place).and_then(|item| item.counts.get(role));
    let has_all = places
        .into_iter()
        .enumerate()
        .all(|at| counts(at).is_some_and(|count| *count > 0));
    if has_all {
        change_counts(counted, places, |count| count - 1);
    }
    has_all
}

fn put_back(counted: &mut [Counted], places: [usize; 4]) {
    change_counts(counted, places, |count| count + 1);
}

fn change_counts(counted: &mut [Counted], places: [usize; 4], change: impl Fn(usize) -> usize) {
    for (role, place) in places.into_iter().enumerate() {
        if let Some(count) = counted.get_mut(place).and_then(|item| item.counts.get_mut(role)) {
            *count = change(*count);
        }
    }
}

/// True if the lines are as the rule wants them, whatever their aliases lead to.
fn follows(versions: Versions) -> bool {
    let [b, o, t, r] = versions.map(|one| one.written);
    rule(b, o, t) == Some(r)
}

/// Between two words.
fn is_gap(letter: char) -> bool {
    letter.is_whitespace() || letter == ','
}

/// True if a longer text has the words of both sides.
fn is_joined(texts: [&str; 4]) -> bool {
    let counts = count_each(texts.map(|text| text.split('\n').flat_map(words_with_indentation)));
    counts.values().all(|[b, o, t, r]| allowed([*b, *o, *t]).contains(r))
}

/// The first word keeps the blanks in front of it, because they are a part of the text.
fn words_with_indentation(line: &str) -> impl Iterator<Item = &str> {
    let indentation = line.len() - line.trim_start().len();
    let mut words = line.split(is_gap).filter(|word| !word.is_empty());
    let first = words.next().and_then(|word| line.get(..indentation + word.len()));
    first.into_iter().chain(words)
}

/// The name of an item, which can stand one level deeper as in `- job: {name: web}`.
fn name_of<'data>(data: &'data Data, field: &str) -> Option<&'data str> {
    data.field(field).or_else(|| data.only_value()?.field(field))
}

/// All names of an item, and those one level deeper if it has only one entry.
#[derive(PartialEq, Debug)]
struct NamesOf<'data> {
    own: Vec<Option<&'data str>>,
    deeper: Option<Vec<Option<&'data str>>>,
}

impl<'data> NamesOf<'data> {
    fn item(data: Option<&'data Data>) -> NamesOf<'data> {
        let names = |data: &'data Data| NAMING_FIELDS.iter().map(|field| data.field(field)).collect();
        NamesOf {
            own: data.map(names).unwrap_or_default(),
            deeper: data.and_then(Data::only_value).map(names),
        }
    }

    /// False if they show that these are two items. One of them can have a name that the other one did not get.
    fn fit(&self, other: &NamesOf) -> bool {
        let is_same = |one: &[Option<&str>], two: &[Option<&str>]| {
            let mut names = one.iter().zip(two);
            names.all(|(one, two)| one.is_none() || two.is_none() || one == two)
        };
        let deeper = self.deeper.as_deref().zip(other.deeper.as_deref());
        is_same(&self.own, &other.own) && deeper.is_none_or(|(one, two)| is_same(one, two))
    }
}

fn title(data: Option<&Data>) -> Option<Title> {
    data.and_then(Data::title)
}

/// What tells the items of a list or the documents of a file apart.
#[derive(Clone, Copy, Debug)]
enum By {
    Field(&'static str),
    FirstEntry,
    Title,
}

fn name_by(one: &One, by: By) -> Option<String> {
    one.data.and_then(|data| match by {
        By::Field(field) => name_of(data, field).map(String::from),
        By::FirstEntry => data.known_by().map(|(key, value)| format!("{key}: {value}")),
        By::Title => data.title().map(|title| title.show()),
    })
}

/// True if one more entry, such as the `mountPath`, tells all items of the result with this name apart.
fn has_second_names(lists: &[List; 4], by: By, name: &String) -> bool {
    let [.., r] = lists;
    let same = r.items.iter().filter(|one| name_by(one, by).as_ref() == Some(name));
    let same: Vec<_> = same.filter_map(|one| one.data).collect();
    SECOND_NAMES.iter().any(|field| {
        let seconds: Option<HashSet<_>> = same.iter().map(|data| name_of(data, field)).collect();
        seconds.is_some_and(|seconds| seconds.len() == same.len())
    })
}

impl NextStep {
    fn nth(number: usize, group: Group) -> NextStep {
        match group {
            Group::Items => NextStep::Entry(Typed::Step(Step::Index(number))),
            Group::Documents => NextStep::Document(format!("document {}", number + 1)),
        }
    }

    /// Only names and ids are shown, because another value could be a password.
    fn to(name: &str, by: By, numbers: [Option<usize>; 4]) -> NextStep {
        let (key, value, field) = match by {
            By::Title => return NextStep::Document(name.into()),
            By::Field(field) => (field, name, field),
            By::FirstEntry => {
                let (key, value) = name.split_once(": ").unwrap_or(("", name));
                (key, value, "first entry")
            }
        };
        if ["name", "id"].contains(&key) {
            return NextStep::Entry(Typed::Item {
                key: key.into(),
                value: value.into(),
            });
        }
        let [b, o, t, r] = numbers;
        let versions = [(r, None), (b, Some("the base")), (o, Some("ours")), (t, Some("theirs"))];
        let mut found = versions
            .into_iter()
            .filter_map(|(number, version)| Some((number?, version)));
        let (number, version) = found.next().unwrap_or_default();
        NextStep::Number(number, field, version)
    }
}

/// The items by one of their fields, or documents by their titles.
struct Named<'data> {
    order: Vec<String>,
    numbers: HashMap<String, usize>,
    items: HashMap<String, One<'data>>,
    missing: One<'data>,
}

impl<'data> Named<'data> {
    /// An error if this does not tell them apart, with the name that is there twice.
    fn of(list: &List<'data>, by: By) -> Result<Named<'data>, Option<String>> {
        let mut named = Named {
            order: Vec::new(),
            numbers: HashMap::new(),
            items: HashMap::new(),
            missing: list.missing,
        };
        for one in &list.items {
            let name = name_by(one, by).ok_or(None)?;
            named.numbers.insert(name.clone(), named.order.len());
            named.order.push(name.clone());
            if named.items.insert(name.clone(), *one).is_some() {
                return Err(Some(name));
            }
        }
        Ok(named)
    }

    fn item(&self, name: &str) -> One<'data> {
        self.items.get(name).copied().unwrap_or(self.missing)
    }
}

/// Both sides took a block out, and it is at a place now that they do not agree on.
fn returned_block([b, o, t, _]: [&Tables; 4], names: &Names) -> Option<String> {
    let is_block = |data: &Data| data.is_open() || !data.items().is_empty();
    let has_lost = |side: &Tables, gone: Place| {
        let around = names.parent(gone);
        !side.values.contains_key(&gone) && around.is_some_and(|around| side.values.contains_key(&around))
    };
    let is_gone = |(place, data): &(&Place, &&Data)| is_block(data) && has_lost(o, **place) && has_lost(t, **place);
    let mut gone = b.whole.iter().filter(is_gone).peekable();
    gone.peek()?;
    // a block inside of a new entry was not moved there
    let is_new = |place: &Place| {
        let around = names.parent(*place);
        !b.values.contains_key(place) && around.is_none_or(|around| b.values.contains_key(&around))
    };
    let new = [o, t].map(|side| {
        let mut new: HashMap<_, HashSet<&Place>> = HashMap::new();
        for (place, data) in side
            .whole
            .iter()
            .filter(|(place, data)| is_block(data) && is_new(place))
        {
            new.entry((names.name(*place), *data)).or_default().insert(place);
        }
        new
    });
    for (place, data) in gone {
        let found = new.each_ref().map(|new| new.get(&(names.name(*place), *data)));
        let is_same = match found {
            [None, None] => true,
            [Some(ours), Some(theirs)] => !ours.is_disjoint(theirs),
            _ => false,
        };
        if !is_same {
            let place = names.show(*place);
            return Some(format!("both sides took {place} out, and it is at another place again"));
        }
    }
    None
}

/// Both sides wrote the same new comment, or moved the same old one, and git kept both.
fn double_comment(texts: [&Text; 4]) -> Option<String> {
    let [base, .., result] = texts;
    let mut counts: HashMap<String, [usize; 4]> = HashMap::new();
    // between two lines of data
    let mut most: HashMap<String, [usize; 4]> = HashMap::new();
    let old: HashSet<&str> = base.source.lines.iter().copied().collect();
    for (number, text) in texts.iter().enumerate() {
        for (group, below) in comments_between(text) {
            // a comment above something new was not moved there
            if number == RESULT && below.is_some_and(|line| !old.contains(line)) {
                continue;
            }
            for (line, lines) in group {
                let most = most.entry(line.clone()).or_default().get_mut(number);
                most.into_iter().for_each(|most| *most = lines.len().max(*most));
                let count = counts.entry(line).or_default().get_mut(number);
                count.into_iter().for_each(|count| *count += lines.len());
            }
        }
    }
    let count = |line: &String| counts.get(line).copied().unwrap_or_default();
    let is_moved = |line: &String| {
        let [b, o, t, r] = count(line);
        o <= b && t <= b && r > b
    };
    comments_between(result).iter().find_map(|(group, _)| {
        let is_double = |side: usize| {
            let is_new = |line: &&String| count(line).get(side) > count(line).first();
            let mut new = group.keys().filter(is_new).peekable();
            new.peek().is_some()
                && new.all(|line| {
                    let [_, o, t, _] = most.get(line).copied().unwrap_or_default();
                    group.get(line).is_some_and(|lines| lines.len() > o.max(t))
                })
        };
        let mut lines: Vec<_> = group.iter().collect();
        lines.sort_by_key(|(_, lines)| *lines);
        let is_found = is_double(1) || is_double(2);
        let (line, _) = lines
            .into_iter()
            .find(|(line, lines)| is_moved(line) || is_found && lines.len() > 1)?;
        let same = lines_of(result, |other| other.trim() == line);
        Some(format!("the same comment is in {}", show_lines(&same)))
    })
}

/// The numbers of these lines, without the text because it could have a password.
fn lines_of(text: &Text, is_wanted: impl Fn(&str) -> bool) -> Vec<usize> {
    let lines = (1..).zip(&text.source.lines);
    lines
        .filter(|(_, line)| is_wanted(line))
        .map(|(number, _)| number)
        .collect()
}

/// Such as `line 5` or `lines 5, 7 and 9`.
fn show_lines(numbers: &[usize]) -> String {
    const MOST: usize = 5;
    let shown: Vec<_> = numbers.iter().take(MOST).map(ToString::to_string).collect();
    match shown.split_last() {
        Some((last, [])) => format!("line {last}"),
        Some((last, others)) => format!("lines {} and {last}", others.join(", ")),
        None => "no line".into(),
    }
}

/// The comments between two lines of data with the numbers of their lines, and the line of data below them.
type Comments<'text> = (HashMap<String, Vec<usize>>, Option<&'text str>);

fn comments_between<'text>(text: &Text<'text>) -> Vec<Comments<'text>> {
    let mut found: Vec<Comments> = vec![(HashMap::new(), None)];
    for (number, (line, kind)) in text.source.lines.iter().zip(&text.source.kinds).enumerate() {
        let Some((group, below)) = found.last_mut() else {
            continue;
        };
        match kind {
            LineKind::Comment if line.contains(char::is_alphanumeric) => {
                group.entry(line.trim().to_string()).or_default().push(number);
            }
            LineKind::Comment | LineKind::Blank => {}
            _ => {
                *below = Some(line);
                found.push((HashMap::new(), None));
            }
        }
    }
    found.retain(|(group, _)| !group.is_empty());
    found
}

/// The lines that all texts start with. Nothing has moved them, whatever entry comes first below them.
fn lines_at_the_top<'text>(texts: [&Text<'text>; 4]) -> HashSet<&'text str> {
    let [b, o, t, r] = texts.map(|text| text.source.lines.iter().copied());
    let is_same = |line: &(((&str, &str), &str), &str)| {
        let (((b, o), t), r) = *line;
        b == r && o == r && t == r
    };
    let same = b.zip(o).zip(t).zip(r).take_while(is_same).map(|(_, line)| line);
    let is_alone = |line: &&str| {
        texts
            .iter()
            .all(|text| lines_of(text, |other| other == *line).len() == 1)
    };
    same.filter(is_alone).collect()
}

/// Only one side changed the lines of an entry or an item, and git changed another one that looks alike.
fn moved_line(tables: [&Tables; 4], names: &Names, texts: [&Text; 4]) -> Option<String> {
    let [.., r] = texts;
    let top = lines_at_the_top(texts);
    let counts = count_each(tables.map(|table| table.lines.values().chain(table.above.values()).copied().flatten()));
    let is_changed = |line: &str, by: [bool; 2]| {
        let [b, o, t, _] = counts.get(&line).copied().unwrap_or_default();
        line.contains(char::is_alphanumeric) && (by[0] && b != o || by[1] && b != t)
    };
    let is_elsewhere = |place: Place, line: &str| {
        let place = names.show(place);
        match lines_of(r, |other| other == line).as_slice() {
            [] => format!("a change at {place} is lost"),
            found => format!("a change at {place} is at another place, see {}", show_lines(found)),
        }
    };
    let find = |place: Place, versions: [&[&str]; 4]| {
        let [old, ours, theirs, found] = versions.map(without_marks);
        let wanted = rule(old, ours, theirs).filter(|wanted| *wanted != found)?;
        // a side that only took something out beside it did not write its comments
        let by = [ours != old || wanted == old, theirs != old || wanted == old];
        let mut missing: HashMap<&str, isize> = HashMap::new();
        wanted.iter().for_each(|line| *missing.entry(line).or_default() += 1);
        found.iter().for_each(|line| *missing.entry(line).or_default() -= 1);
        let mut lines = wanted.iter().chain(found);
        let odd =
            lines.find(|line| missing.get(**line) != Some(&0) && is_changed(line, by) && !top.contains(**line))?;
        Some(is_elsewhere(place, odd))
    };
    let find_own = |place: Place, versions: [&[&str]; 4]| {
        find(place, versions).or_else(|| Some(is_elsewhere(place, lost_comment(versions, &top)?)))
    };
    // the lines of an entry in one piece hold everything inside of it
    let is_divided = |table: &Tables, place: Place| {
        let below = table.below.get(&place);
        below.is_some_and(|below| below.iter().any(|place| table.lines.contains_key(place)))
    };
    let is_same_kind = |place: Place| {
        let [b, others @ ..] = tables.map(|table| is_divided(table, place));
        others == [b; 3]
    };
    let [b, .., result] = tables;
    let entry = result.order.iter().copied().find_map(|place| {
        let lines = tables.map(|table| table.lines.get(&place).copied().zip(table.above.get(&place).copied()));
        let [Some(b), Some(o), Some(t), Some(r)] = lines else {
            return None;
        };
        let own = find_own(place, [b.0, o.0, t.0, r.0]).filter(|_| is_same_kind(place));
        own.or_else(|| find(place, [b.1, o.1, t.1, r.1]))
    });
    let items = tables.map(items_with_lines);
    let mut order = result.items.iter().filter(|((place, _), _)| is_same_kind(*place));
    entry
        .or_else(|| {
            order.find_map(|(item, _)| {
                let [b, o, t, r] = items.each_ref().map(|items| items.get(item).copied().flatten());
                find_own(item.0, [b?, o?, t?, r?])
            })
        })
        .or_else(|| {
            // where a text has the entry around it in one piece, a new place says nothing
            let around = |place: Place| std::iter::successors(names.parent(place), |place| names.parent(*place));
            let is_clear = |place: &Place| {
                let known = around(*place).find(|place| b.values.contains_key(place));
                known.is_none_or(is_same_kind)
            };
            let places = result.order.iter().copied().filter(is_clear);
            let copy = places
                .into_iter()
                .find_map(|place| comment_in_copy(tables, names, place))?;
            Some(is_elsewhere(copy.0, copy.1))
        })
}

/// A comment that git changed in a new block of one side, although the old block is still there.
fn comment_in_copy<'text>(tables: [&Tables<'text>; 4], names: &Names, place: Place) -> Option<(Place, &'text str)> {
    let [b, o, t, r] = tables;
    let has = |table: &Tables, place: Place| table.lines.contains_key(&place);
    if has(b, place) || has(o, place) == has(t, place) {
        return None;
    }
    let (one, other) = if has(o, place) { (o, t) } else { (t, o) };
    let count = |table: &Tables<'text>, place: Place, line: &str| {
        let lines = table.lines.get(&place).copied().unwrap_or_default();
        lines.iter().filter(|other| **other == line).count()
    };
    let lines = [one, r].map(|table| {
        let lines = table.lines.get(&place).copied().unwrap_or_default().iter().copied();
        lines.filter(|line| line.contains('#'))
    });
    let counts = count_each(lines.clone());
    let odd = lines
        .into_iter()
        .flatten()
        .find(|line| counts.get(line).is_some_and(|[one, two]| one != two))?;
    // where the other side changed this comment
    let is_origin = |place: &Place| count(b, *place, odd) != count(other, *place, odd);
    let mut origins = b.order.iter().copied().filter(is_origin).peekable();
    let first = *origins.peek()?;
    let new_in = |place: Place, table: &Tables| {
        let above = std::iter::successors(Some(place), |place| names.parent(*place));
        above.take_while(|place| !table.values.contains_key(place)).last()
    };
    let around = names.parent(new_in(place, b)?);
    let is_renamed = origins.any(|origin| new_in(origin, one).is_some_and(|old| names.parent(old) == around));
    (!is_renamed).then_some((first, odd))
}

/// The first line with a comment that is not there as often as both sides together want it, if both changed these lines.
fn lost_comment<'text>(versions: [&[&'text str]; 4], top: &HashSet<&str>) -> Option<&'text str> {
    let [old, ours, theirs, _] = versions;
    if rule(old, ours, theirs).is_some() {
        return None;
    }
    let has_comment = |line: &&str| line.contains('#') && line.contains(char::is_alphanumeric);
    let lines = versions.map(|lines| lines.iter().copied().filter(has_comment));
    let counts = count_each(lines.clone());
    lines.into_iter().flatten().find(|line| {
        let [b, o, t, r] = counts.get(line).copied().unwrap_or_default();
        !allowed([b, o, t]).contains(&r) && !top.contains(line)
    })
}

/// The lines of the first entry of a document, without `---` and the comments that belong to the whole document.
fn without_marks<'a, 'text>(lines: &'a [&'text str]) -> &'a [&'text str] {
    let is_mark = |line: &&str| line.starts_with(['%', '-', '.']) && !line.starts_with("- ");
    if !lines.first().is_some_and(is_mark) {
        return lines;
    }
    let is_free = |line: &&&str| is_mark(line) || line.trim().is_empty() || is_comment(line);
    let start = lines.iter().take_while(is_free).count();
    let column = |line: &str| line.len() - line.trim_start().len();
    let above = lines.get(..start).unwrap_or_default().iter().rev();
    let own =
        above.take_while(|line| is_comment(line) && Some(column(line)) == lines.get(start).map(|line| column(line)));
    lines.get(start - own.count()..).unwrap_or_default()
}

/// The lines of each item, `None` if the same one is there twice.
fn items_with_lines<'a>(tables: &Tables<'a>) -> HashMap<Item<'a>, Option<&'a [&'a str]>> {
    let mut found = HashMap::new();
    for (item, lines) in &tables.items {
        found
            .entry(*item)
            .and_modify(|lines| *lines = None)
            .or_insert(Some(*lines));
    }
    found
}
