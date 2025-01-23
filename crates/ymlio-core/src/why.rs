//! Explains how programs read a value and where it comes from.

use crate::find::{Found, plural};
use crate::lint::{Rule, show_float, trap_in_word};
use crate::path::{Path, Step};
use crate::problem::Result;
use crate::reader::{Meaning, Reading, number_in_ruby};
use crate::text::{Lines, Place, Span, excerpt, visible};
use crate::tree::{Kind, NodeId, Style, Tree};
use std::collections::{HashMap, HashSet};
use std::fmt;

/// Programs that agree on a value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Reader {
    /// Their names, such as "YAML 1.1 (PyYAML, Ansible, Ruby)".
    pub programs: &'static str,
    /// What they read, such as "false" or "the text \"no\"".
    pub reads: String,
}

/// How a value gets to another place.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    /// An alias, `*name`.
    Alias,
    /// A merge key, `<<`.
    Merge,
}

/// A step from where a value is used to where it is written.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Hop {
    /// Alias or merge key.
    pub way: Way,
    /// The place of the alias or the merge key.
    pub place: Place,
    /// The anchor name, `None` if the map is written directly at the merge key.
    pub anchor: Option<String>,
    /// The place of the anchor or the map.
    pub target: Place,
}

/// An anchor that other places use too.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shared {
    /// Its name.
    pub anchor: String,
    /// The aliases that are not on the way to the value.
    pub places: Vec<Place>,
}

/// Everything about one value.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Why {
    /// The requested path.
    pub path: Path,
    /// Where the value is written.
    pub place: Place,
    /// The source of the value on one short line.
    pub written: String,
    /// How programs read it. One entry if they all agree.
    pub readers: Vec<Reader>,
    /// The way from the path to where the value is written. Empty if it is written there.
    pub way: Vec<Hop>,
    /// Values of the same key from merge keys that lose against this one.
    pub hidden: Vec<Place>,
    /// Anchors around the value. Changing it changes the places that use them too.
    pub shared: Vec<Shared>,
    /// The finding of lint for this value, with its advice.
    pub advice: Option<(Rule, String)>,
}

const EVERY_PROGRAM: &str = "every program";
const YAML_11: &str = "YAML 1.1 (PyYAML, Ansible, Ruby)";
const YAML_11_WITHOUT_RUBY: &str = "YAML 1.1 (PyYAML, Ansible)";
const RUBY: &str = "Ruby";
const YAML_12: &str = "YAML 1.2 (npm yaml)";
const SOME_YAML_11: &str = "some programs with YAML 1.1";
const OTHERS: &str = "all others";
const MOST_PROGRAMS: &str = "most programs";
const MOST_OTHERS: &str = "most others";
const SOME_PROGRAMS: &str = "some programs";
const WITHOUT_MERGE: &str = "js-yaml 5 and npm yaml without an option";
const YAML_12_WITH_MERGE: &str = "YAML 1.2 (npm yaml with merge: true)";
const JS_YAML_5: &str = "js-yaml 5";

/// Explains the value at a path in a document, counted from 0.
pub fn why(tree: &Tree, document: usize, path: &Path) -> Result<Why> {
    // gives the usual errors for a wrong path
    let found = tree.find(document, path)?;
    let (mut way, mut hidden) = (Vec::new(), Vec::new());
    let (mut taken, mut merge_keys) = (HashSet::new(), Vec::new());
    let mut at = tree.find(document, &Path::default())?.value;
    let last = path.steps().len().saturating_sub(1);
    for (depth, step) in path.steps().iter().enumerate() {
        let collection = follow_alias(tree, at, &mut way, &mut taken)?;
        at = if tree.node(collection).kind == Kind::Map {
            let entry = Entry::find(tree, collection, step.as_key().unwrap_or_default());
            if let (Some(entry), true) = (&entry, depth == last) {
                hidden = entry.hidden.iter().map(|key| place(tree, *key)).collect();
            }
            let entry = entry.map(|entry| {
                taken.extend(entry.aliases);
                way.extend(entry.way);
                merge_keys.extend(entry.merge_keys);
                entry.value
            });
            entry.unwrap_or(found.value)
        } else {
            tree.child(collection, step)?.value
        };
    }
    let value = follow_alias(tree, at, &mut way, &mut taken)?;
    Ok(Why {
        path: path.clone(),
        place: place(tree, value),
        written: written(tree, value),
        readers: with_merge_keys(tree, value, &merge_keys),
        way,
        hidden,
        shared: shared(tree, document, value, &taken),
        advice: advice(tree, value, path, &found),
    })
}

/// Some programs do not know `<<`, and they disagree if a map has more than one.
fn with_merge_keys(tree: &Tree, value: NodeId, on_the_way: &[NodeId]) -> Vec<Reader> {
    let mut readers = readers(tree, value);
    let own = merge_keys(tree, value);
    if on_the_way.is_empty() && own.is_empty() {
        return readers;
    }
    let mut maps: Vec<_> = on_the_way.iter().filter_map(|key| tree.parent(*key)).collect();
    maps.extend([value].into_iter().chain(merged_maps(tree, value)));
    let mut keys_of_each = maps.into_iter().map(|map| merge_keys(tree, map));
    // a template can have one for each case
    if let Some(keys) = keys_of_each.find(|keys| keys.len() > 1 && !tree.is_template()) {
        let places: Vec<_> = keys.into_iter().map(|key| place(tree, key)).collect();
        let lines = show_lines(&places);
        let error = format!("another value or an error, because << is there more than once, on {lines}");
        let any: Vec<_> = readers.into_iter().rev().map(|reader| reader.reads).collect();
        return [(SOME_PROGRAMS, any.join(" or ")), (OTHERS, error)]
            .map(|(programs, reads)| Reader { programs, reads })
            .into();
    }
    let has_tag = on_the_way.iter().chain(&own).any(|key| tree.node(*key).tag.is_some());
    let (programs, reads) = if has_tag {
        (JS_YAML_5, "an error, because it does not know the tag !!merge".into())
    } else {
        let reads = if on_the_way.is_empty() {
            format!("a map with {}", plural(tree.entries(value).count(), "key"))
        } else {
            "no such key".into()
        };
        (WITHOUT_MERGE, format!("{reads}, because << is a normal key there"))
    };
    for reader in &mut readers {
        reader.programs = match reader.programs {
            EVERY_PROGRAM => MOST_PROGRAMS,
            YAML_12 if !has_tag => YAML_12_WITH_MERGE,
            OTHERS => MOST_OTHERS,
            programs => programs,
        };
    }
    readers.push(Reader { programs, reads });
    readers
}

fn merge_keys(tree: &Tree, map: NodeId) -> Vec<NodeId> {
    let keys = tree.entries(map).map(|(key, _)| key);
    keys.filter(|key| tree.is_merge_key(*key)).collect()
}

/// The maps that `<<` brings, also through other maps.
fn merged_maps(tree: &Tree, map: NodeId) -> Vec<NodeId> {
    let sources = |map| tree.entries(map).filter(|(key, _)| tree.is_merge_key(*key));
    let mut open: Vec<NodeId> = sources(map).map(|(_, value)| value).collect();
    let (mut visited, mut maps) = (HashSet::new(), Vec::new());
    while let Some(value) = open.pop() {
        let Some(source) = tree.resolve(value).ok().filter(|source| visited.insert(*source)) else {
            continue;
        };
        if tree.node(source).kind == Kind::List {
            open.extend(tree.children(source));
        } else {
            open.extend(sources(source).map(|(_, value)| value));
            maps.push(source);
        }
    }
    maps
}

fn place(tree: &Tree, id: NodeId) -> Place {
    tree.place_of(id)
}

fn follow_alias(tree: &Tree, id: NodeId, way: &mut Vec<Hop>, taken: &mut HashSet<NodeId>) -> Result<NodeId> {
    let target = tree.resolve(id)?;
    if target != id {
        taken.insert(id);
        way.push(hop(tree, Way::Alias, id, Some(id), target));
    }
    Ok(target)
}

fn hop(tree: &Tree, way: Way, at: NodeId, alias: Option<NodeId>, target: NodeId) -> Hop {
    Hop {
        way,
        place: place(tree, at),
        anchor: alias.map(|alias| tree.alias(alias).to_string()),
        target: tree.place(tree.node(target).outer_start),
    }
}

struct Entry {
    value: NodeId,
    way: Vec<Hop>,
    aliases: Vec<NodeId>,
    merge_keys: Vec<NodeId>,
    /// The same key in maps with lower priority.
    hidden: Vec<NodeId>,
}

struct Merge {
    before: Option<usize>,
    key: NodeId,
    /// `None` if the map is written directly at the merge key.
    alias: Option<NodeId>,
    map: NodeId,
}

impl Entry {
    /// Uses the same order as [`Tree::find`].
    fn find(tree: &Tree, map: NodeId, wanted: &str) -> Option<Entry> {
        let mut found: Option<Entry> = None;
        let mut merges: Vec<Merge> = Vec::new();
        let mut visited = HashSet::new();
        // a stack of maps to search, each with its last merge key
        let mut open = vec![(map, None)];
        while let Some((map, merge)) = open.pop() {
            if !visited.insert(map) {
                continue;
            }
            let is_wanted = |key: NodeId| tree.node(key).kind == Kind::Scalar && tree.value(key) == wanted;
            if let Some((key, value)) = tree.entries(map).find(|(key, _)| is_wanted(*key)) {
                match &mut found {
                    Some(entry) => entry.hidden.push(key),
                    None => found = Some(Entry::new(tree, value, &merges, merge)),
                }
            }
            let start = open.len();
            for (key, value) in tree.entries(map).filter(|(key, _)| tree.is_merge_key(*key)) {
                let list = tree
                    .resolve(value)
                    .ok()
                    .filter(|list| tree.node(*list).kind == Kind::List);
                let sources = match list {
                    Some(list) => tree.children(list).collect(),
                    None => vec![value],
                };
                for source in sources {
                    let Ok(target) = tree.resolve(source) else { continue };
                    if tree.node(target).kind == Kind::Map {
                        merges.push(Merge {
                            before: merge,
                            key,
                            alias: [source, value]
                                .into_iter()
                                .find(|id| tree.node(*id).kind == Kind::Alias),
                            map: target,
                        });
                        open.push((target, Some(merges.len() - 1)));
                    }
                }
            }
            if let Some(added) = open.get_mut(start..) {
                added.reverse();
            }
        }
        found
    }

    fn new(tree: &Tree, value: NodeId, merges: &[Merge], mut last: Option<usize>) -> Entry {
        let (mut way, mut aliases, mut merge_keys) = (Vec::new(), Vec::new(), Vec::new());
        while let Some(merge) = last.and_then(|last| merges.get(last)) {
            way.push(hop(tree, Way::Merge, merge.key, merge.alias, merge.map));
            aliases.extend(merge.alias);
            merge_keys.push(merge.key);
            last = merge.before;
        }
        way.reverse();
        Entry {
            value,
            way,
            aliases,
            merge_keys,
            hidden: Vec::new(),
        }
    }
}

/// The source on one short line.
fn written(tree: &Tree, id: NodeId) -> String {
    const LONGEST: usize = 60;
    let node = tree.node(id);
    if node.is_collection() || node.style == Style::Empty {
        return String::new();
    }
    let raw = tree.raw(Span {
        start: node.tag.map_or(node.span.start, |tag| tag.start.min(node.span.start)),
        ..node.span
    });
    let line = raw.lines().next().unwrap_or_default();
    let is_cut = line.len() < raw.trim_end().len() || line.chars().count() > LONGEST;
    let shown: String = line.chars().take(LONGEST).collect();
    format!("{shown}{}", if is_cut { "…" } else { "" })
}

fn reads(meaning: Meaning, text: &str) -> String {
    match meaning {
        Meaning::Text => format!("the text {}", excerpt(text)),
        Meaning::Null => "nothing (null)".into(),
        Meaning::Boolean(value) => value.to_string(),
        Meaning::Integer(Some(number)) => format!("the number {number}"),
        Meaning::Integer(None) => "a very large number".into(),
        Meaning::Float(number) if number.is_nan() => "not a number (.nan)".into(),
        Meaning::Float(number) if number.is_infinite() => "an infinite number".into(),
        Meaning::Float(number) => format!("the number {}", show_float(number)),
        Meaning::Date => "a date".into(),
        Meaning::Merge => "the mark that takes over the keys of another map".into(),
        Meaning::Default => "a special mark".into(),
    }
}

fn readers(tree: &Tree, id: NodeId) -> Vec<Reader> {
    let node = tree.node(id);
    let same = |reads: String| {
        vec![Reader {
            programs: EVERY_PROGRAM,
            reads,
        }]
    };
    if tree.bare_action(id).is_some() {
        let reader = |programs, reads: &str| Reader {
            programs,
            reads: reads.into(),
        };
        return vec![
            reader(YAML_11, "an error, because the key of this map is a map"),
            reader(YAML_12, "a map in a map"),
        ];
    }
    match node.kind {
        Kind::Map => return same(keys(tree, id)),
        Kind::List => return same(format!("a list with {}", plural(tree.children(id).count(), "item"))),
        _ => {}
    }
    if node.has_action {
        return same("what the template makes of it".into());
    }
    let text = tree.value(id);
    if let Some(tag) = tree.explicit_tag(id).filter(|tag| tag != "!") {
        return match tag.strip_prefix("tag:yaml.org,2002:") {
            Some("str") => same(reads(Meaning::Text, &text)),
            Some(name) => same(format!("{} as {name}, because of its tag", excerpt(&text))),
            None => vec![Reader {
                programs: "only programs that know its tag",
                reads: excerpt(&text),
            }],
        };
    }
    let reading: Reading = tree.reading(id);
    if !reading.is_ambiguous() {
        return same(reads(reading.yaml12, &text));
    }
    let (one, two) = if reading.is_rare {
        (SOME_YAML_11, OTHERS)
    } else {
        (YAML_11, YAML_12)
    };
    let reader = |programs, meaning| Reader {
        programs,
        reads: reads(meaning, &text),
    };
    let ruby = number_in_ruby(&text).filter(|ruby| !ruby.is_same(reading.yaml11));
    let Some(ruby) = ruby else {
        return vec![reader(one, reading.yaml11), reader(two, reading.yaml12)];
    };
    let one = if reading.is_rare { one } else { YAML_11_WITHOUT_RUBY };
    vec![
        reader(one, reading.yaml11),
        reader(RUBY, ruby),
        reader(two, reading.yaml12),
    ]
}

/// With `<<` the number of keys depends on the program.
fn keys(tree: &Tree, map: NodeId) -> String {
    let merges = merge_keys(tree, map);
    let own = tree.entries(map).count() - merges.len();
    let Some(first) = merges.first() else {
        return format!("a map with {}", plural(own, "key"));
    };
    let maps = [map].into_iter().chain(merged_maps(tree, map));
    let keys = maps.flat_map(|map| tree.entries(map)).map(|(key, _)| key);
    let names: HashSet<_> = keys
        .filter(|key| !tree.is_merge_key(*key))
        .map(|key| tree.value(key))
        .collect();
    let line = place(tree, *first).line;
    let more = names.len().saturating_sub(own);
    format!(
        "a map with {}, {more} of them through << on line {line}",
        plural(names.len(), "key")
    )
}

/// The anchors around the value that other aliases use too.
fn shared(tree: &Tree, document: usize, value: NodeId, taken: &HashSet<NodeId>) -> Vec<Shared> {
    let mut anchored: Vec<Anchored> = Vec::new();
    let mut below = None;
    for id in std::iter::successors(Some(value), |id| tree.parent(*id)) {
        if tree.node(id).anchor.is_some() {
            let entry = tree.entries(id).find(|(_, value)| Some(*value) == below);
            anchored.push(Anchored {
                node: id,
                entry: entry.map(|(key, value)| (Step::Key(tree.value(key).into_owned()), value)),
                places: Vec::new(),
            });
        }
        below = Some(id);
    }
    let root = tree.documents().get(document).and_then(|document| document.root);
    let Some(root) = root.filter(|_| !anchored.is_empty()) else {
        return Vec::new();
    };
    let lines = Lines::new(tree.text());
    let mut last = lines.place(tree.text(), 0);
    let mut brings = HashMap::new();
    // the last merge key with the map around it
    let mut merge: Option<(NodeId, NodeId)> = None;
    let mut before = None;
    for id in tree.below(root) {
        let parent = tree.parent(id);
        if let (Some(key), Some(map)) = (before.replace(id), parent)
            && tree.parent(key) == parent
            && tree.node(map).kind == Kind::Map
            && tree.is_merge_key(key)
        {
            merge = Some((id, map));
        }
        let target = tree.anchors().target(id).filter(|_| !taken.contains(&id));
        let Some(anchor) = anchored.iter_mut().find(|anchor| Some(anchor.node) == target) else {
            continue;
        };
        let map = merge.filter(|(value, _)| *value == id || Some(*value) == parent);
        let is_there = match (map, &anchor.entry) {
            (Some((_, map)), Some((key, value))) => *brings
                .entry((map, anchor.node))
                .or_insert_with(|| tree.child(map, key).is_ok_and(|found| found.value == *value)),
            _ => true,
        };
        if is_there {
            last = lines.place_behind(tree.text(), last, tree.node(id).span.start as usize);
            anchor.places.push(last);
        }
    }
    let used = anchored.into_iter().filter(|anchor| !anchor.places.is_empty());
    used.map(|anchor| Shared {
        anchor: tree.anchor(anchor.node).unwrap_or_default().to_string(),
        places: anchor.places,
    })
    .collect()
}

struct Anchored {
    node: NodeId,
    /// The step from this map towards the value. A map with its own value at this key does not use the merged one.
    entry: Option<(Step, NodeId)>,
    places: Vec<Place>,
}

fn advice(tree: &Tree, value: NodeId, path: &Path, found: &Found) -> Option<(Rule, String)> {
    if let Some(action) = tree.bare_action(value) {
        return Some((Rule::TemplateBraces, format!("Write \"{action}\" in quotes.")));
    }
    if !tree.node(value).is_plain() || tree.node(value).has_action {
        return None;
    }
    let written = found.key.map(|key| tree.value(key));
    let above = path.steps().iter().rev().find_map(Step::as_key).unwrap_or_default();
    let key = written.as_deref().unwrap_or(above);
    let (rule, _, fix) = trap_in_word(&tree.value(value), &tree.reading(value), key, false)?;
    Some((rule, fix))
}

/// "line 2", or "lines 2, 5 and 7".
fn show_lines(places: &[Place]) -> String {
    const MOST_SHOWN: usize = 8;
    let mut lines: Vec<_> = places.iter().map(|place| place.line).collect();
    lines.dedup();
    let shown: Vec<_> = lines.iter().take(MOST_SHOWN).map(ToString::to_string).collect();
    match shown.split_last() {
        None => String::new(),
        Some((only, [])) => format!("line {only}"),
        Some(_) if lines.len() > MOST_SHOWN => {
            format!("lines {} and {} more", shown.join(", "), lines.len() - MOST_SHOWN)
        }
        Some((last, before)) => format!("lines {} and {last}", before.join(", ")),
    }
}

impl fmt::Display for Why {
    /// Safe to print, control characters are escaped.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path.to_string();
        let name = if path.is_empty() { "the whole document" } else { &path };
        let mut lines = vec![
            format!("{name}: {}", self.written)
                .trim_end_matches([' ', ':'])
                .to_string(),
        ];
        lines.push(format!("  {}", self.place));
        lines.extend(
            self.readers
                .iter()
                .map(|reader| format!("  {}: {}", reader.programs, reader.reads)),
        );
        for hop in self.way.iter().rev() {
            let (way, line) = (if hop.way == Way::Merge { "<<" } else { "the alias" }, hop.place.line);
            let target = hop.target.line;
            lines.push(match &hop.anchor {
                Some(anchor) => format!("  comes from &{anchor} on line {target}, through {way} on line {line}"),
                None => format!("  comes from the map on line {target}, through {way} on line {line}"),
            });
        }
        if !self.hidden.is_empty() {
            lines.push(format!(
                "  counts in place of the same key on {}",
                show_lines(&self.hidden)
            ));
        }
        for shared in &self.shared {
            let (anchor, places) = (&shared.anchor, show_lines(&shared.places));
            lines.push(format!(
                "  &{anchor} is used on {places} too, so a change here changes it there"
            ));
        }
        lines.extend(self.advice.iter().map(|(_, fix)| format!("  {fix}")));
        lines
            .iter()
            .try_for_each(|line| writeln!(formatter, "{}", visible(line).replace('\n', "\\n")))
    }
}
