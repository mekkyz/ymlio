//! `[*]` and `[**]` lead to the right places and to no others. A small second search reads the whole document.

use super::*;
use confq_core::Address;
use std::collections::BTreeSet;

const KEYS: &[&str] = &["a", "b", "image", "name", "labels", "0", "x.y", "a b"];
const TEXTS: &[&str] = &["1", "web", "log", "''", "null", "\"q r\"", "~", "!t x", "name", ""];
const FLOW: &[&str] = &[
    "{a: 1, image: x}",
    "[a, {name: web, b: 2}, {name: log}]",
    "{a: {b: {a: 1}}, b: [[1], [{a: b}]]}",
    "[]",
    "{}",
    "[[a, b], c]",
    "{labels: {labels: {a: 1}}}",
];

/// The data of a document, with everything that aliases stand for.
#[derive(Clone, Debug)]
enum Data {
    Map(Vec<(String, Entry)>),
    List(Vec<Entry>),
    Text(String),
}

#[derive(Clone, Debug)]
struct Entry {
    data: Data,
    is_from_alias: bool,
    is_merged: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    Key(&'static str),
    Index(usize),
    Item(&'static str),
    Every,
    Anywhere,
}

type Steps = Vec<PathStep>;

fn block(decisions: &mut Decisions, depth: usize, anchors: &mut Vec<String>) -> String {
    let is_map = decisions.below(3) > 0;
    let mut lines = String::new();
    let mut keys = KEYS.to_vec();
    for _ in 0..1 + decisions.below(4) {
        let start = if is_map {
            let key = keys.remove(decisions.below(keys.len()));
            if key == "0" { "'0':".into() } else { format!("{key}:") }
        } else {
            "-".into()
        };
        let value = match decisions.below(9) {
            0..=3 if depth < 4 => {
                let below = block(decisions, depth + 1, anchors);
                let below = below.trim_end().replace('\n', "\n  ");
                let anchor = if decisions.below(3) == 0 {
                    anchors.push(format!("x{}", anchors.len()));
                    format!(" &{}", anchors[anchors.len() - 1])
                } else {
                    String::new()
                };
                format!("{anchor}\n  {below}")
            }
            4 => format!(" {}", decisions.pick(FLOW)),
            5 if !anchors.is_empty() => format!(" *{}", anchors[decisions.below(anchors.len())]),
            _ => format!(" {}", decisions.pick(TEXTS)),
        };
        lines += &format!("{start}{value}\n");
    }
    if is_map && !anchors.is_empty() && decisions.below(4) == 0 {
        lines += &format!("<<: *{}\n", anchors[decisions.below(anchors.len())]);
    }
    lines
}

fn address(decisions: &mut Decisions) -> Vec<Part> {
    let mut parts = Vec::new();
    for _ in 0..1 + decisions.below(4) {
        let is_behind_depth = parts.last() == Some(&Part::Anywhere);
        parts.push(match decisions.below(8) {
            0..=2 if !is_behind_depth => Part::Every,
            3 | 4 if !is_behind_depth => Part::Anywhere,
            5 if !is_behind_depth => Part::Index(decisions.below(3)),
            6 if !is_behind_depth => Part::Item(decisions.pick(&["web", "log", "2"])),
            _ => Part::Key(decisions.pick(KEYS)),
        });
    }
    if parts.last() == Some(&Part::Anywhere) {
        parts.push(Part::Key("a"));
    }
    parts
}

fn written(parts: &[Part]) -> String {
    let mut text = String::new();
    for part in parts {
        text += &match part {
            Part::Key(key) => {
                let dot = if text.is_empty() { "" } else { "." };
                let quote = if key.contains(['.', ' ']) { "\"" } else { "" };
                format!("{dot}{quote}{key}{quote}")
            }
            Part::Index(index) => format!("[{index}]"),
            Part::Item(name) => format!("[name={name}]"),
            Part::Every => "[*]".into(),
            Part::Anywhere => "[**]".into(),
        };
    }
    text
}

/// `None` if a map contains itself.
fn read(tree: &Tree, id: NodeId, depth: usize) -> Option<Data> {
    if depth > 40 {
        return None;
    }
    let entry = |id| {
        let is_from_alias = tree.node(id).kind == Kind::Alias;
        let data = read(tree, tree.resolve(id).ok()?, depth + 1)?;
        Some(Entry {
            data,
            is_from_alias,
            is_merged: false,
        })
    };
    Some(match tree.node(id).kind {
        Kind::Alias => read(tree, tree.resolve(id).ok()?, depth + 1)?,
        Kind::Scalar => Data::Text(tree.value(id).into_owned()),
        Kind::List => Data::List(tree.children(id).map(entry).collect::<Option<_>>()?),
        Kind::Map => {
            let children: Vec<NodeId> = tree.children(id).collect();
            let (mut entries, mut merged): (Vec<(String, Entry)>, Vec<_>) = (Vec::new(), Vec::new());
            for pair in children.chunks(2) {
                let name = tree.value(pair[0]).into_owned();
                let value = entry(pair[1])?;
                match value.data {
                    Data::Map(more) if name == "<<" => merged.extend(more),
                    Data::List(items) if name == "<<" => {
                        let maps = items.into_iter().filter_map(|item| match item.data {
                            Data::Map(more) => Some(more),
                            _ => None,
                        });
                        merged.extend(maps.flatten());
                    }
                    Data::Text(_) if name == "<<" => {}
                    _ => entries.push((name, value)),
                }
            }
            for (name, mut value) in merged {
                if entries.iter().all(|(known, _)| *known != name) {
                    value.is_merged = true;
                    entries.push((name, value));
                }
            }
            Data::Map(entries)
        }
    })
}

/// Where the parts lead to, and with `None` the entries of the last `[*]` that lack the rest. An error if several items fit.
fn search(data: &Data, parts: &[Part], here: &Steps, found: &mut BTreeSet<(Steps, bool)>) -> Result<bool, ()> {
    let Some((part, rest)) = parts.split_first() else {
        found.insert((here.clone(), true));
        return Ok(true);
    };
    let with = |step: PathStep| here.iter().cloned().chain([step]).collect::<Steps>();
    let below = |data: &Data| -> Vec<(PathStep, Entry)> {
        match data {
            Data::Map(entries) => {
                let step = |(name, value): &(String, Entry)| (PathStep::Key(name.clone()), value.clone());
                entries.iter().map(step).collect()
            }
            Data::List(items) => {
                let step = |(index, item): (usize, &Entry)| (PathStep::Index(index), item.clone());
                items.iter().enumerate().map(step).collect()
            }
            Data::Text(_) => Vec::new(),
        }
    };
    let steps = below(data);
    let next = |step: PathStep, found: &mut BTreeSet<_>| match steps.iter().find(|(known, _)| *known == step) {
        Some((_, entry)) => search(&entry.data, rest, &with(step), found),
        None => Ok(false),
    };
    match part {
        Part::Key(key) => {
            let is_list = matches!(data, Data::List(_));
            match key.parse() {
                Ok(index) if is_list => next(PathStep::Index(index), found),
                _ => next(PathStep::Key((*key).into()), found),
            }
        }
        Part::Index(index) => next(PathStep::Index(*index), found),
        Part::Item(wanted) => {
            let Data::List(items) = data else { return Ok(false) };
            let is_wanted = |item: &Entry| match &item.data {
                Data::Map(entries) => entries
                    .iter()
                    .any(|(name, value)| name == "name" && matches!(&value.data, Data::Text(text) if text == wanted)),
                _ => false,
            };
            let mut fits = items.iter().enumerate().filter(|(_, item)| is_wanted(item));
            match (fits.next(), fits.next()) {
                (Some((index, _)), None) => next(PathStep::Index(index), found),
                (Some(_), Some(_)) => Err(()),
                _ => Ok(false),
            }
        }
        Part::Every => {
            let is_last = !rest.iter().any(|part| matches!(part, Part::Every | Part::Anywhere));
            for (step, entry) in steps {
                let here = with(step);
                if !search(&entry.data, rest, &here, found)? && is_last {
                    found.insert((here, false));
                }
            }
            Ok(true)
        }
        Part::Anywhere => {
            let mut open = vec![(here.clone(), data.clone())];
            while let Some((here, data)) = open.pop() {
                for (step, entry) in below(&data) {
                    if entry.is_merged {
                        continue;
                    }
                    let here: Steps = here.iter().cloned().chain([step.clone()]).collect();
                    if matches!((&step, rest.first()), (PathStep::Key(name), Some(Part::Key(key))) if name == key) {
                        search(&entry.data, &rest[1..], &here, found)?;
                    }
                    if !entry.is_from_alias {
                        open.push((here, entry.data));
                    }
                }
            }
            Ok(true)
        }
    }
}

pub fn several(input: &[u8]) {
    let mut decisions = Decisions(input.iter());
    let parts = address(&mut decisions);
    let text = block(&mut decisions, 0, &mut Vec::new());
    let tree = yaml(&text);
    let root = tree.documents()[0].root.unwrap();
    let Some(data) = (tree.problems().is_empty()).then(|| read(&tree, root, 0)).flatten() else {
        return;
    };
    let typed = written(&parts);
    let address: Address = typed.parse().unwrap();
    assert_eq!(address.to_string(), typed);
    let what = format!("{typed} in\n{text}");

    let first_star = parts
        .iter()
        .position(|part| matches!(part, Part::Every | Part::Anywhere));
    let mut expected = BTreeSet::new();
    let Ok(is_there) = search(&data, &parts, &Steps::new(), &mut expected) else {
        assert!(tree.matches(0, &address).is_err(), "{what}");
        return;
    };
    let start = first_star.unwrap_or(parts.len());
    let mut starts = BTreeSet::new();
    let _ = search(&data, &parts[..start], &Steps::new(), &mut starts);
    let found = match tree.matches(0, &address) {
        Ok(found) => found,
        Err(problem) => {
            let is_single = problem.message.contains("has no entries");
            assert!(
                starts.is_empty() || is_single && expected.is_empty(),
                "{problem} for {what}"
            );
            return;
        }
    };
    assert!(is_there && !starts.is_empty(), "{what}");
    let steps: BTreeSet<_> = found
        .iter()
        .map(|place| (place.path.steps().to_vec(), place.found.is_some()))
        .collect();
    assert_eq!(steps.len(), found.len(), "the same place twice for {what}");
    assert_eq!(steps, expected, "{what}");

    // a place inside of another one comes behind all of the outer one
    let depth = parts.iter().position(|part| *part == Part::Anywhere);
    let is_in_order = depth.is_none_or(|depth| depth + 2 == parts.len());
    let mut last_place = 0;
    for place in &found {
        let path = &place.path;
        let same = tree
            .find(0, path)
            .unwrap_or_else(|problem| panic!("{problem} for {what}"));
        assert_eq!(
            tree.locate(0, &path.to_string().parse().unwrap()).as_ref(),
            Ok(path),
            "{what}"
        );
        if let Some(found) = place.found {
            assert_eq!(same, found, "{path} for {what}");
            if found.alias.is_none() && is_in_order {
                let start = tree.node(found.key.unwrap_or(found.value)).span.start;
                assert!(last_place <= start, "not in the order of the file: {what}");
                last_place = start;
            }
        }
        assert!(
            (1..=address.count_stars()).all(|star| place.entry(star).is_some()),
            "{what}"
        );
        assert_eq!(
            place.entry(0).or(place.entry(address.count_stars() + 1)),
            None,
            "{what}"
        );
    }
}
