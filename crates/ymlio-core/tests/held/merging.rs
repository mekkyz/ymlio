//! A merge is the base with the changes of both sides, or a conflict.

use super::*;
use std::collections::BTreeMap;
use ymlio_core::three_way::{Labels, Merged, Side, Way, merge};

/// The base and two changed texts.
pub fn merging(judges: &[Judge], input: &[u8]) {
    let Some(([], [base, ours, theirs])) = parts::<0, 3>(input) else {
        return;
    };
    let own = |merged: &Merged| merged.text(&Labels::default());
    assert_eq!(own(&merge(base, ours, base)), ours, "only ours changed {base:?}");
    assert_eq!(own(&merge(base, base, theirs)), theirs, "only theirs changed {base:?}");
    assert_eq!(
        own(&merge(base, ours, ours)),
        ours,
        "both changed {base:?} in the same way"
    );
    let there = merge(base, ours, theirs);
    let back = merge(base, theirs, ours);
    let what = format!(
        "\nbase   {base:?}\nours   {ours:?}\ntheirs {theirs:?}\nresult {:?}",
        own(&there)
    );
    assert_eq!(
        there.has_conflicts(),
        back.has_conflicts(),
        "the sides swapped give {:?}{what}",
        own(&back)
    );
    assert_eq!(there.has_conflicts(), there.conflicts() > 0, "{what}");
    for side in [Side::Ours, Side::Theirs] {
        no_line_is_lost(&there, side, base, [ours, theirs], &what);
    }
    let is_yaml = [base, ours, theirs].iter().all(|text| yaml(text).problems().is_empty());
    if there.has_conflicts() || !is_yaml || there.way == Way::LinesOnly {
        return;
    }
    let after = own(&there);
    let is_told = !there.notes.is_empty();
    for (judge, _) in fair(judges, base) {
        let read = |text: &str| {
            let is_fair = fair(&[judge], text).len() == 1;
            documents(judge, text).filter(|_| is_fair)
        };
        let (Some(ours), Some(theirs)) = (read(ours), read(theirs)) else {
            continue;
        };
        let base = documents(judge, base).unwrap();
        let new = documents(judge, &after).unwrap_or_else(|| panic!("a judge cannot read the result{what}"));
        if [&base, &ours, &theirs, &new].iter().any(|all| all.len() != 1) {
            continue;
        }
        let data = [&base, &ours, &theirs, &new].map(|all| whole(&all[0]));
        let [Some(base), Some(ours), Some(theirs), Some(new)] = data else {
            continue;
        };
        three_ways(
            Some(&base),
            Some(&ours),
            Some(&theirs),
            Some(&new),
            is_told,
            &mut Vec::new(),
            &what,
        );
    }
}

/// The data of a value with aliases and merge keys put in.
#[derive(Clone, PartialEq, Debug)]
enum Whole {
    /// The keys with their meaning, so that `1` and `"1"` are two of them.
    Map(BTreeMap<String, Whole>),
    List(Vec<Whole>),
    One(String),
}

fn whole(document: &Value) -> Option<Whole> {
    fn go(value: &Value, anchors: &mut HashMap<String, Whole>, left: &mut usize) -> Option<Whole> {
        *left = left.checked_sub(1)?;
        let found = match value.kind {
            Kind::Alias => anchors.get(&value.text)?.clone(),
            Kind::Scalar => Whole::One(value.data()),
            Kind::List => Whole::List(
                value
                    .below
                    .iter()
                    .map(|item| go(item, anchors, left))
                    .collect::<Option<_>>()?,
            ),
            Kind::Map => {
                let mut own = BTreeMap::new();
                let mut merged = Vec::new();
                for pair in value.below.chunks(2) {
                    let is_merge = pair[0].text == "<<" && pair[0].style == Style::Plain && pair[0].tag.is_none();
                    let (key, below) = (go(&pair[0], anchors, left)?, go(&pair[1], anchors, left)?);
                    match below {
                        Whole::Map(map) if is_merge => merged.push(map),
                        Whole::List(maps) if is_merge => {
                            for map in maps {
                                let Whole::Map(map) = map else { return None };
                                merged.push(map);
                            }
                        }
                        // a key that is there twice has no clear value
                        below => {
                            if own.insert(format!("{key:?}"), below).is_some() {
                                return None;
                            }
                        }
                    }
                }
                for (key, below) in merged.into_iter().flatten() {
                    own.entry(key).or_insert(below);
                }
                Whole::Map(own)
            }
        };
        if let Some(anchor) = &value.anchor {
            anchors.insert(anchor.clone(), found.clone());
        }
        Some(found)
    }
    go(document, &mut HashMap::new(), &mut 5_000)
}

/// The rule of a merge, value by value. What both sides changed in another way has to be a conflict, so it is none here.
fn three_ways(
    base: Option<&Whole>,
    ours: Option<&Whole>,
    theirs: Option<&Whole>,
    new: Option<&Whole>,
    is_told: bool,
    path: &mut Vec<String>,
    what: &str,
) {
    if base == ours && ours == theirs {
        assert_eq!(new, base, "nobody changed {path:?}{what}");
        return;
    }
    let maps = [base, ours, theirs, new].map(|value| match value {
        Some(Whole::Map(map)) => Some(map),
        _ => None,
    });
    if let [Some(base), Some(ours), Some(theirs), Some(new)] = maps {
        let mut keys: Vec<&String> = base
            .keys()
            .chain(ours.keys())
            .chain(theirs.keys())
            .chain(new.keys())
            .collect();
        keys.sort();
        keys.dedup();
        // a key that went while another one came can be the same entry with a new name, which is followed
        let has_new_name = |side: &BTreeMap<String, Whole>| {
            base.keys().any(|key| !side.contains_key(key)) && side.keys().any(|key| !base.contains_key(key))
        };
        if has_new_name(ours) || has_new_name(theirs) {
            let is_everywhere = |key: &&String| [base, ours, theirs].iter().all(|side| side.contains_key(*key));
            keys.retain(is_everywhere);
        }
        for key in keys {
            path.push(key.clone());
            three_ways(
                base.get(key),
                ours.get(key),
                theirs.get(key),
                new.get(key),
                is_told,
                path,
                what,
            );
            path.pop();
        }
        return;
    }
    if let (Some(Whole::List(ours)), Some(Whole::List(theirs)), Some(Whole::List(new))) = (ours, theirs, new) {
        // the order can be a matter of taste, but what both have is never lost and never doubled
        for item in ours.iter().filter(|item| theirs.contains(item)) {
            let count = |list: &[Whole]| list.iter().filter(|other| *other == item).count();
            let (least, most) = (count(ours).min(count(theirs)), count(ours).max(count(theirs)));
            let now = count(new);
            assert!(
                least <= now && now <= most,
                "{item:?} is there {now} times at {path:?}{what}"
            );
        }
        return;
    }
    if let (Some(Whole::One(ours)), Some(Whole::One(theirs))) = (ours, theirs)
        && ours.contains("\\n")
        && theirs.contains("\\n")
    {
        // blocks of text are merged line by line
        return;
    }
    let expected = if ours == theirs || theirs == base { ours } else { theirs };
    if is_told && new != expected {
        return;
    }
    let is_clear = ours == theirs || theirs == base || ours == base;
    assert!(
        is_clear,
        "both sides changed {path:?} in another way, and this is no conflict{what}"
    );
    assert_eq!(new, expected, "wrong value at {path:?}{what}");
}

/// A line that a side has and that the base does not have is in the result, if this side decides the conflicts.
fn no_line_is_lost(merged: &Merged, side: Side, base: &str, [ours, theirs]: [&str; 2], what: &str) {
    if !merged.notes.is_empty() {
        return;
    }
    let decided = merged.decided(side);
    let (own, other) = if side == Side::Ours {
        (ours, theirs)
    } else {
        (theirs, ours)
    };
    let lines = |text: &str| -> Vec<String> {
        let lines = text
            .split(['\n', '\r'])
            .map(|line| line.trim_matches(['\u{feff}', ' ', '\t']).to_string());
        lines.filter(|line| !line.is_empty()).collect()
    };
    let (base, found) = (lines(base), lines(&decided));
    let (own, other) = (lines(own), lines(other));
    for line in &found {
        let is_known = base.contains(line) || own.contains(line) || other.contains(line);
        let is_simple = !line.contains(['[', '{', ']', '}', '-']);
        assert!(is_known || !is_simple, "nobody has the line {line:?}{what}");
    }
    let new = own
        .iter()
        .filter(|line| !base.contains(line) && !line.contains(['[', '{', ']', '}', '-']));
    for line in new {
        let value = line.split_once(": ").map_or(line.as_str(), |(_, value)| value);
        if base.iter().any(|old| old.ends_with(value)) {
            // only the key is new, so the value can be the one of the other side
            continue;
        }
        assert!(
            found.iter().any(|other| other.contains(value)),
            "{line:?} is lost for {side:?}{what}"
        );
    }
}
