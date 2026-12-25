//! A merge has exactly the changes of both sides, or there is none.
#![allow(
    dead_code,
    unreachable_pub,
    reason = "each target uses only a part of it, some of them from another crate"
)]
#![allow(
    clippy::indexing_slicing,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a broken promise has to stop the test"
)]

use crate::held::{Judge, Value, documents, parts};
use confq_core::three_way::{Finding, judge, merge, prove};
use confq_core::{Kind, Style};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Merges three texts, and lets the proof judge a fourth one.
pub fn merging(judges: &[Judge], input: &[u8]) {
    let Some(([], [base, ours, theirs, other])) = parts::<0, 4>(input) else {
        return;
    };
    let there = merge(base, ours, theirs).ok().map(|merged| merged.text);
    let back = merge(base, theirs, ours).ok().map(|merged| merged.text);
    assert_eq!(
        there.is_some(),
        back.is_some(),
        "it depends on the side: {base:?} {ours:?} {theirs:?}"
    );
    for text in there.iter().chain(&back) {
        is_kept(judges, [base, ours, theirs, text]);
    }
    if prove(base, ours, theirs, other).is_ok() {
        is_kept(judges, [base, ours, theirs, other]);
    }
    let _ = judge(base, ours, theirs, other);
}

/// The value after a merge, `None` if both sides changed it in different ways.
fn rule<T: PartialEq>(base: T, ours: T, theirs: T) -> Option<T> {
    match (ours == base || ours == theirs, theirs == base) {
        (true, _) => Some(theirs),
        (_, true) => Some(ours),
        _ => None,
    }
}

/// Checks a proved text with other parsers: each value follows the rule, and each line comes from a side.
fn is_kept(judges: &[Judge], texts: [&str; 4]) {
    let what = format!("{texts:?}");
    let result = texts[3];
    let mut counts: HashMap<&str, [i64; 4]> = HashMap::new();
    for (number, text) in texts.iter().enumerate() {
        let lines = text.trim_start_matches('\u{FEFF}').lines();
        lines.for_each(|line| counts.entry(line).or_default()[number] += 1);
    }
    for (line, [b, o, t, r]) in counts {
        let sum = o + t - b;
        let once = match (o > b && t > b, o < b && t < b) {
            (true, _) => o.max(t),
            (_, true) => o.min(t),
            _ => sum,
        };
        assert!(
            sum.min(once) <= r && r <= sum.max(once),
            "{line:?} is there {r} times in {what}"
        );
    }
    for judge in judges {
        if texts.iter().any(|text| (judge.has_other_rules)(text)) {
            continue;
        }
        let read = texts.map(|text| documents(*judge, text));
        let [Some(b), Some(o), Some(t), r] = read else { continue };
        let r = r.unwrap_or_else(|| panic!("a judge cannot read {result:?}"));
        if [&o, &t, &r].iter().any(|documents| documents.len() != b.len()) {
            continue;
        }
        for (((b, o), t), r) in b.iter().zip(&o).zip(&t).zip(&r) {
            if let [Some(b), Some(o), Some(t), Some(r)] = [b, o, t, r].map(whole) {
                follows([Some(&b), Some(&o), Some(&t), Some(&r)], &what);
            }
        }
    }
}

/// Data with aliases and merge keys put in.
#[derive(Clone, PartialEq, Debug)]
enum Whole {
    Map(BTreeMap<String, Whole>),
    List(Vec<Whole>),
    One(String),
}

/// `None` if a key is there twice, or if it gets too large.
fn whole(document: &Value) -> Option<Whole> {
    fn read(value: &Value, anchors: &mut HashMap<String, Whole>, left: &mut usize) -> Option<Whole> {
        *left = left.checked_sub(1)?;
        let is_plain = |value: &Value| value.style == Style::Plain && value.tag.is_none();
        let mut found = match value.kind {
            Kind::Alias => anchors.get(&value.text)?.clone(),
            Kind::Scalar => Whole::One(value.data()),
            Kind::List => {
                let items = value.below.iter().map(|item| read(item, anchors, left));
                Whole::List(items.collect::<Option<_>>()?)
            }
            Kind::Map => {
                let (mut own, mut merged) = (BTreeMap::new(), Vec::new());
                for pair in value.below.chunks(2) {
                    let below = read(&pair[1], anchors, left)?;
                    if pair[0].text != "<<" || !is_plain(&pair[0]) {
                        let key = format!("{:?}", read(&pair[0], anchors, left)?);
                        own.insert(key, below).is_none().then_some(())?;
                        continue;
                    }
                    let maps = if let Whole::List(maps) = below {
                        maps
                    } else {
                        vec![below]
                    };
                    for map in maps {
                        let Whole::Map(map) = map else { return None };
                        merged.extend(map);
                    }
                }
                for (key, below) in merged {
                    own.entry(key).or_insert(below);
                }
                Whole::Map(own)
            }
        };
        if value.kind != Kind::Scalar
            && let Some(tag) = &value.tag
        {
            found = Whole::List(vec![Whole::One(tag.clone()), found]);
        }
        if let Some(anchor) = &value.anchor {
            anchors.insert(anchor.clone(), found.clone());
        }
        Some(found)
    }
    read(document, &mut HashMap::new(), &mut 5_000)
}

fn follows(versions: [Option<&Whole>; 4], what: &str) {
    let [b, o, t, r] = versions;
    let is_out = |one: Option<&Whole>, other| {
        r == one && !matches!(one, Some(Whole::Map(_) | Whole::List(_))) && is_less(b, other)
    };
    if rule(b, o, t) == Some(r) || is_out(o, t) || is_out(t, o) {
        return;
    }
    let maps = versions.map(|version| match version {
        Some(Whole::Map(map)) => Some(map),
        _ => None,
    });
    let named = versions.map(|version| match version {
        Some(Whole::List(items)) => by_name(items),
        _ => None,
    });
    let none = BTreeMap::new();
    let [b, o, t, r] = match (&maps, &named) {
        ([b, Some(o), Some(t), Some(r)], _) => [b.unwrap_or(&none), o, t, r],
        (_, [b, Some(o), Some(t), Some(r)]) => [b.as_ref().unwrap_or(&none), o, t, r],
        _ => panic!("a value is not as the sides wrote it: {versions:?} in {what}"),
    };
    let keys: BTreeSet<&String> = [b, o, t, r].into_iter().flat_map(BTreeMap::keys).collect();
    for key in keys {
        follows([b, o, t, r].map(|map| map.get(key)), what);
    }
}

/// The base without some of its entries.
fn is_less(base: Option<&Whole>, side: Option<&Whole>) -> bool {
    let (Some(base), Some(side)) = (base, side) else {
        return side.is_none();
    };
    let inside = |base: &BTreeMap<String, Whole>, side: &BTreeMap<String, Whole>| {
        side.iter().all(|(key, value)| is_less(base.get(key), Some(value)))
    };
    base == side
        || match (base, side) {
            (Whole::Map(base), Whole::Map(side)) => inside(base, side),
            (Whole::List(base), Whole::List(side)) => {
                matches!((by_name(base), by_name(side)), (Some(base), Some(side)) if inside(&base, &side))
            }
            _ => false,
        }
}

fn by_name(items: &[Whole]) -> Option<BTreeMap<String, Whole>> {
    let mut named = BTreeMap::new();
    for item in items {
        let Whole::Map(map) = item else { return None };
        let (_, name) = map.iter().find(|(key, _)| key.contains("\"name\\\"\""))?;
        named
            .insert(format!("{name:?}"), item.clone())
            .is_none()
            .then_some(())?;
    }
    Some(named)
}

/// Takes decisions from the bytes of an input, and always the first choice behind its end.
struct Choices<'input>(std::slice::Iter<'input, u8>);

impl Choices<'_> {
    fn below(&mut self, limit: usize) -> usize {
        self.0.next().map_or(0, |byte| usize::from(*byte)) % limit
    }

    fn one<'one, T>(&mut self, from: &'one [T]) -> &'one T {
        &from[self.below(from.len())]
    }
}

/// An entry of a map or a list, with the lines above it and the comment behind it.
#[derive(Clone, PartialEq, Debug)]
struct Entry {
    name: String,
    above: Vec<String>,
    behind: String,
    value: Model,
}

#[derive(Clone, PartialEq, Debug)]
enum Model {
    One(String),
    /// Block text or a list of plain values.
    Lines(&'static str, Vec<String>),
    Map(Vec<Entry>),
    /// Each item has a name.
    Items(Vec<Entry>),
}

const NAMES: &[&str] = &["a", "b", "c", "image", "port", "env", "on", "'x y'"];
const VALUES: &[&str] = &[
    "1", "2", "x", "\"1\"", "[1, 2]", "{a: 1}", "", "'it''s'", "a: b\"", "3.10",
];
const ABOVE: &[&[&str]] = &[
    &[],
    &[],
    &[],
    &["# note"],
    &["", "# note"],
    &[""],
    &["# one", "", "# two"],
    &["# far", ""],
    &[" # deeper"],
];
const BEHIND: &[&str] = &["", "", "", " # why"];

fn new_value(choices: &mut Choices, depth: usize) -> Model {
    match choices.below(if depth < 3 { 9 } else { 5 }) {
        0..=2 => Model::One(choices.one(&VALUES[..8]).to_string()),
        3 => Model::Lines(
            "|",
            vec!["text".into(), "# text".into(), choices.one(VALUES).to_string() + "."],
        ),
        4 => Model::Lines("", vec!["- x".into(), "- ".to_string() + choices.one(&["x", "y", "z"])]),
        5 | 6 => Model::Map(new_entries(choices, depth + 1, NAMES)),
        _ => Model::Items(
            new_entries(choices, depth + 1, &["p", "q", "r", "s"])
                .into_iter()
                .map(|item| Entry {
                    value: Model::Map(new_entries(choices, depth + 2, NAMES)),
                    behind: String::new(),
                    ..item
                })
                .collect(),
        ),
    }
}

fn new_entry(choices: &mut Choices, depth: usize, names: &[&str]) -> Entry {
    Entry {
        name: choices.one(names).to_string(),
        above: choices.one(ABOVE).iter().map(ToString::to_string).collect(),
        behind: choices.one(BEHIND).to_string(),
        value: new_value(choices, depth),
    }
}

fn new_entries(choices: &mut Choices, depth: usize, names: &[&str]) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    for _ in 0..=choices.below(4) {
        let new = new_entry(choices, depth, names);
        if entries.iter().all(|entry| entry.name != new.name) {
            entries.push(new);
        }
    }
    entries
}

/// One change at a random place.
fn change(choices: &mut Choices, entries: &mut Vec<Entry>, depth: usize, is_list: bool) {
    let place = choices.below(entries.len());
    let below = match &mut entries[place].value {
        Model::Map(below) => Some((below, false)),
        Model::Items(below) => Some((below, true)),
        _ => None,
    };
    if let Some((below, is_list)) = below.filter(|_| choices.below(4) > 0) {
        return change(choices, below, depth + 1, is_list);
    }
    let names = if is_list { &["p", "q", "r", "s"][..] } else { NAMES };
    match choices.below(8) {
        0..=2 if !is_list => entries[place].value = new_value(choices, depth),
        0..=4 => {
            let mut new = new_entry(choices, depth, names);
            if is_list {
                new.value = Model::Map(new_entries(choices, depth + 1, NAMES));
                new.behind = String::new();
            }
            if entries.iter().all(|entry| entry.name != new.name) {
                entries.insert(place + choices.below(2), new);
            }
        }
        5 if entries.len() > 1 => drop(entries.remove(place)),
        6 => entries[place].above = choices.one(ABOVE).iter().map(ToString::to_string).collect(),
        7 if !is_list => entries[place].behind = choices.one(BEHIND).to_string(),
        _ if entries.len() > 1 => {
            let entry = entries.remove(place);
            entries.insert(choices.below(entries.len() + 1), entry);
        }
        _ => {}
    }
}

fn write(entries: &[Entry], indent: usize, is_list: bool, text: &mut String) {
    let space = " ".repeat(indent);
    for entry in entries {
        for line in &entry.above {
            text.push_str(&if line.is_empty() {
                "\n".into()
            } else {
                format!("{space}{line}\n")
            });
        }
        let Entry { name, behind, .. } = entry;
        if is_list {
            text.push_str(&format!("{space}- name: {name}\n"));
            if let Model::Map(below) = &entry.value {
                write(below, indent + 2, false, text);
            }
            continue;
        }
        match &entry.value {
            Model::One(value) => text.push_str(&format!("{space}{name}: {value}{behind}\n").replace(": \n", ":\n")),
            Model::Lines(mark, lines) => {
                text.push_str(&format!("{space}{name}: {mark}{behind}\n").replace(": \n", ":\n"));
                lines
                    .iter()
                    .for_each(|line| text.push_str(&format!("{space}  {line}\n")));
            }
            Model::Map(below) | Model::Items(below) => {
                text.push_str(&format!("{space}{name}:{behind}\n"));
                write(below, indent + 2, matches!(entry.value, Model::Items(_)), text);
            }
        }
    }
}

/// What belongs to one entry: the comment directly above it, what stands on its line, the lines of its value, and the comment
/// directly below it.
#[derive(Clone, PartialEq, Debug)]
struct Own {
    comment: Vec<String>,
    line: String,
    value: Vec<String>,
    below: Vec<String>,
}

/// Each path with the lines above it that belong to nobody, and with its own.
type Facts = BTreeMap<Vec<String>, (Vec<String>, Own)>;

fn fact(mut above: Vec<String>, line: String, value: Vec<String>) -> (Vec<String>, Own) {
    let is_other = |line: &String| line.is_empty() || line.starts_with(' ');
    let comment = above.split_off(above.iter().rposition(is_other).map_or(0, |last| last + 1));
    let below = Vec::new();
    (
        above,
        Own {
            comment,
            line,
            value,
            below,
        },
    )
}

/// Gives a comment that touches an entry to this one, if an empty line or its column divides it from the next entry.
fn give_to_the_entry_above(all: &mut Facts, order: &[Vec<String>]) {
    let column = |place: &[String]| (place.len() - 1) * 2;
    for pair in order.windows(2) {
        let (before, next) = (&pair[0], &pair[1]);
        let last_line = column(before) + if all[before].1.value.is_empty() { 0 } else { 2 };
        let above = &mut all.get_mut(next).unwrap().0;
        let column_of = |line: &String| column(next) + line.len() - line.trim_start().len();
        let is_own = |line: &&String| !line.is_empty() && column_of(line) >= last_line;
        let count = above.iter().take_while(is_own).count();
        let is_apart = above
            .get(count)
            .map_or_else(|| above.iter().all(|line| line.starts_with(' ')), String::is_empty);
        if is_apart {
            let below: Vec<_> = above.drain(..count).collect();
            let space = " ".repeat(column(next));
            all.get_mut(before).unwrap().1.below = below.iter().map(|line| format!("{space}{line}")).collect();
        }
    }
}

fn facts(entries: &[Entry], path: &[String], is_list: bool, all: &mut Facts, order: &mut Vec<Vec<String>>) {
    for entry in entries {
        let place: Vec<String> = path
            .iter()
            .cloned()
            .chain([format!("{is_list} {}", entry.name)])
            .collect();
        let (own, lines) = match &entry.value {
            Model::One(value) => (value.clone(), Vec::new()),
            Model::Lines(mark, lines) => (mark.to_string(), lines.clone()),
            Model::Map(_) | Model::Items(_) => (String::new(), Vec::new()),
        };
        all.insert(place.clone(), fact(entry.above.clone(), own + &entry.behind, lines));
        order.push(place.clone());
        if let Model::Map(below) | Model::Items(below) = &entry.value {
            facts(below, &place, matches!(entry.value, Model::Items(_)), all, order);
        }
    }
}

/// Reads what [`write`] wrote, line by line and without any parser. `None` for anything else.
fn read_facts(text: &str) -> Option<(Facts, Vec<Vec<String>>)> {
    let (mut all, mut order) = (Facts::new(), Vec::new());
    let mut open: Vec<(usize, String)> = Vec::new();
    let mut above: Vec<String> = Vec::new();
    let mut text_from = None;
    for line in text.lines() {
        let indent = line.len() - line.trim_start().len();
        let rest = line.trim_start();
        let last: Option<&Vec<String>> = order.last();
        if text_from.is_some_and(|from| indent > from + 1) || rest.starts_with("- ") && !rest.starts_with("- name: ") {
            all.get_mut(last?)?.1.value.push(rest.to_string());
            continue;
        }
        text_from = None;
        if rest.is_empty() || rest.starts_with('#') {
            above.push(line.to_string());
            continue;
        }
        let (name, value) = match rest.strip_prefix("- name: ") {
            Some(name) => (format!("true {name}"), ""),
            None => {
                let (name, value) = rest.split_once(':')?;
                (format!("false {name}"), value.strip_prefix(' ').unwrap_or(value))
            }
        };
        // the entries of an item are two columns behind its dash
        while open.last().is_some_and(|(other, _)| *other >= indent) {
            open.pop();
        }
        open.push((indent, name));
        let place: Vec<String> = open.iter().map(|(_, name)| name.clone()).collect();
        let above = std::mem::take(&mut above);
        let above = above
            .iter()
            .map(|line| line.get(indent..).unwrap_or(line.trim_start()).to_string());
        let value = if value.starts_with('#') {
            format!(" {value}")
        } else {
            value.to_string()
        };
        if value.starts_with('|') {
            text_from = Some(indent);
        }
        let old = all.insert(place.clone(), fact(above.collect(), value, Vec::new()));
        old.is_none().then_some(())?;
        order.push(place);
    }
    give_to_the_entry_above(&mut all, &order);
    above.is_empty().then_some((all, order))
}

type Place = Vec<String>;

/// The new entries of one side have the same surroundings in the result.
fn stays_in_its_part(base: &Facts, side: &(Facts, Vec<Place>), result: &(Facts, Vec<Place>)) -> bool {
    let siblings = |order: &[Place], place: &Place| -> Vec<Place> {
        let around = place.split_last().map(|(_, around)| around);
        let order = order
            .iter()
            .filter(|other| other.split_last().map(|(_, around)| around) == around);
        order.cloned().collect()
    };
    let starts = |facts: &Facts, place: &Place| !facts[place].0.is_empty() || !facts[place].1.comment.is_empty();
    let has_heading = |facts: &Facts, place: &Place| {
        let (above, own) = &facts[place];
        above.iter().chain(&own.comment).any(|line| !line.is_empty())
    };
    // the last entry up to this one with something above it, and the last one with a comment
    let part = |(facts, order): &(Facts, Vec<Place>), place: &Place| {
        let siblings = siblings(order, place);
        let last = |is_start: fn(&Facts, &Place) -> bool| {
            let up_to = siblings.iter().take_while(|other| *other != place).chain([place]);
            up_to.filter(|other| is_start(facts, other)).last().cloned()
        };
        let above = |start: Place| (facts[&start].0.clone(), facts[&start].1.comment.clone(), start);
        (last(starts).map(above), last(has_heading))
    };
    let beside = |(_, order): &(Facts, Vec<Place>), place: &Place| -> [Option<Place>; 2] {
        let siblings = siblings(order, place);
        let at = siblings.iter().position(|other| other == place).unwrap();
        [at.checked_sub(1), at.checked_add(1)].map(|at| siblings.get(at?).cloned())
    };
    let above = |order: &[Place], place: &Place| {
        let at = order.iter().position(|other| other == place)?;
        at.checked_sub(1).map(|at| order[at].clone())
    };
    side.1.iter().filter(|place| !base.contains_key(*place)).all(|place| {
        let has_note = side.0[place].0.iter().any(|line| !line.is_empty());
        let note_stays = !has_note || {
            let before = above(&side.1, place);
            let own = |facts: &Facts, before: &Place| {
                let (_, own) = facts.get(before)?;
                Some((own.line.clone(), own.value.clone()))
            };
            let is_same = |before: &Place| own(&side.0, before) == own(&result.0, before);
            above(&result.1, place) == before && before.as_ref().is_none_or(is_same)
        };
        let around = &place[..place.len() - 1];
        if !around.is_empty() && !base.contains_key(around) {
            return note_stays;
        }
        let is_replaced = |(old, new): (&Option<Place>, &Option<Place>)| {
            old.as_ref().is_some_and(|old| !result.0.contains_key(old))
                && new.as_ref().is_some_and(|new| !side.0.contains_key(new))
        };
        let (here, there) = (beside(side, place), beside(result, place));
        let stays = has_heading(&side.0, place) || !here.iter().zip(&there).any(is_replaced);
        note_stays && stays && part(side, place) == part(result, place)
    })
}

/// If at most one version is new, every other data in the result is a mistake.
fn finds_other_data(judges: &[Judge], choices: &mut Choices, base: &str, side: &str) {
    const MISTAKES: usize = 4;
    for _ in 0..MISTAKES {
        let kind = choices.below(PLANTED);
        let wrong = plant(choices, kind, side, [base, side, side]);
        let is_other = judges.iter().any(|judge| {
            let data = |text: &str| documents(*judge, text).map(|all| all.iter().map(whole).collect::<Vec<_>>());
            match (data(side), data(&wrong)) {
                (Some(one), Some(two)) => one != two && !one.contains(&None) && !two.contains(&None),
                _ => false,
            }
        });
        if is_other {
            let (ours, theirs) = *choices.one(&[(side, side), (side, base), (base, side)]);
            let found = judge(base, ours, theirs, &wrong);
            assert!(
                matches!(found, Ok(Some(Finding::Mistake(_)))),
                "{found:?}\nbase\n{base}\nours\n{ours}\ntheirs\n{theirs}\nresult\n{wrong}"
            );
        }
    }
}

/// How a planted mistake changes a merged text.
const PLANTED: usize = 13;

fn plant(choices: &mut Choices, kind: usize, text: &str, sides: [&str; 3]) -> String {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let one = choices.below(lines.len());
    let two = choices.below(lines.len());
    let side: Vec<&str> = choices.one(&sides).lines().collect();
    let foreign = choices.one(&side).to_string();
    match kind {
        0 => drop(lines.remove(one)),
        1 => lines.insert(two, lines[one].clone()),
        2 => {
            let line = lines.remove(one);
            lines.insert(two.min(lines.len()), line);
        }
        3 => lines.swap(one, two),
        4 => lines[one] = foreign,
        5 => lines.insert(one, foreign),
        6 => lines[one] = format!("  {}", lines[one]),
        7 => lines[one] = lines[one].strip_prefix("  ").unwrap_or("").to_string(),
        8 => {
            let end = lines.len().min(one + 1 + choices.below(4));
            let block: Vec<_> = lines.drain(one..end).collect();
            let place = two.min(lines.len());
            lines.splice(place..place, block);
        }
        9 => lines.insert(one, String::new()),
        10 => lines[one].push(' '),
        11 => lines[one] = lines[one].split(" #").next().unwrap().to_string(),
        _ => return choices.one(&sides).to_string(),
    }
    lines.join("\n") + "\n"
}

/// What happened to a merge with known changes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Known {
    /// There was nothing to merge.
    Nothing,
    Merged,
    Refused,
}

/// Makes a file, changes both sides in known ways, and compares the merge and the proof with what has to come out.
pub fn known_changes(judges: &[Judge], input: &[u8]) -> Known {
    let mut choices = Choices(input.iter());
    let base = new_entries(&mut choices, 0, NAMES);
    let mut sides = [base.clone(), base.clone()];
    for side in &mut sides {
        for _ in 0..=choices.below(3) {
            change(&mut choices, side, 0, false);
        }
    }
    let [ours, theirs] = &sides;
    if *ours == base || *theirs == base || ours == theirs {
        return Known::Nothing;
    }
    let texts = [&base, ours, theirs].map(|entries| {
        let mut text = String::new();
        write(entries, 0, false, &mut text);
        text
    });
    let known = [&base, ours, theirs].map(|entries| {
        let (mut all, mut order) = (Facts::new(), Vec::new());
        facts(entries, &[], false, &mut all, &mut order);
        give_to_the_entry_above(&mut all, &order);
        (all, order)
    });
    for (text, known) in texts.iter().zip(&known) {
        assert_eq!(read_facts(text).as_ref(), Some(known), "the judge misreads {text}");
    }
    let [
        (b, base_order),
        our_facts @ (o, our_order),
        their_facts @ (t, their_order),
    ] = &known;
    let places: BTreeSet<_> = b.keys().chain(o.keys()).chain(t.keys()).collect();
    let mut wanted = Some(Facts::new());
    for place in places {
        let versions = [b, o, t].map(|all| all.get(place));
        let [b_above, o_above, t_above] = versions.map(|fact| fact.map(|(above, _)| above));
        let [b_own, o_own, t_own] = versions.map(|fact| fact.map(|(_, own)| own));
        // the comment above an item belongs to the item, and the one below its first line to its name
        let owns = [b_own, o_own, t_own];
        let own = if place.last().is_some_and(|name| name.starts_with("true ")) {
            let [b, o, t] = owns.map(|own| own.map(|own| &own.comment));
            let comment = rule(b, o, t);
            let [b, o, t] = owns.map(|own| own.map(|own| &own.below));
            match (comment, rule(b, o, t)) {
                (Some(Some(comment)), Some(Some(below))) => Some(Some(Own {
                    comment: comment.clone(),
                    line: String::new(),
                    value: Vec::new(),
                    below: below.clone(),
                })),
                (Some(None), Some(None)) => Some(None),
                _ => None,
            }
        } else {
            let [b, o, t] = owns;
            rule(b, o, t).map(Option::<&Own>::cloned)
        };
        match (rule(b_above, o_above, t_above), own) {
            (Some(Some(above)), Some(Some(own))) => {
                let fact = (above.clone(), own);
                wanted
                    .iter_mut()
                    .for_each(|all| drop(all.insert(place.clone(), fact.clone())));
            }
            (Some(None), Some(None)) => {}
            _ => wanted = None,
        }
    }
    let shared = |one: &[Vec<String>], other: &[Vec<String>]| -> Vec<Vec<String>> {
        one.iter().filter(|place| other.contains(place)).cloned().collect()
    };
    let is_right = |text: &str| {
        let Some(result) = read_facts(text) else {
            return false;
        };
        let (all, order) = &result;
        // if only one side has moved something, its order counts
        let has_moved = |side: &[Vec<String>]| shared(base_order, side) != shared(side, base_order);
        let keeps = |side: &[Vec<String>], other: &[Vec<String>]| {
            shared(order, side) == shared(side, order) || !has_moved(side) && has_moved(other)
        };
        wanted.as_ref() == Some(all)
            && keeps(our_order, their_order)
            && keeps(their_order, our_order)
            && stays_in_its_part(b, our_facts, &result)
            && stays_in_its_part(b, their_facts, &result)
    };
    let [base, ours, theirs] = &texts;
    let there = merge(base, ours, theirs);
    let back = merge(base, theirs, ours);
    let what = format!("base\n{base}\nours\n{ours}\ntheirs\n{theirs}");
    assert_eq!(there.is_ok(), back.is_ok(), "it depends on the side\n{what}");
    let result = there.as_ref().map_or(theirs, |merged| &merged.text);
    for merged in [&there, &back].into_iter().flatten() {
        assert!(is_right(&merged.text), "{what}\nresult\n{}", merged.text);
        is_kept(judges, [base, ours, theirs, &merged.text]);
    }
    for kind in 0..PLANTED {
        let wrong = plant(&mut choices, kind, result, [base, ours, theirs]);
        if prove(base, ours, theirs, &wrong).is_ok() {
            assert!(is_right(&wrong), "a planted mistake is proved\n{what}\nresult\n{wrong}");
        }
    }
    finds_other_data(judges, &mut choices, base, ours);
    if there.is_ok() { Known::Merged } else { Known::Refused }
}
