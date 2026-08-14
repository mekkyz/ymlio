//! The five laws. The names of the texts are base (`b`), ours (`o`), theirs (`t`) and result (`r`).

use super::data::{Data, twice};
use super::read::Shape;
use super::tables::{Name, Names, Place, Tables, Text, Value, is_comment};
use super::{Change, Doubt, Side, allowed, count_each, each, rule};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Proves that the result has exactly the changes of both sides, each one at its place. Returns these changes.
///
/// `is_json` says that the order of the keys in a map means nothing. In YAML, people put them into groups.
pub(crate) fn prove(base: &str, ours: &str, theirs: &str, result: &str, is_json: bool) -> Result<Vec<Change>, Doubt> {
    let texts = each([base, ours, theirs, result].map(Text::with_data))?;
    let texts = texts.each_ref();
    let [sides @ .., last] = texts;
    if Shape::merged(sides.map(|text| text.source.shape)) != last.source.shape {
        return Err(Doubt::new(
            "the line breaks or the byte order mark would not be as either side wrote them",
        ));
    }
    if sides
        .iter()
        .any(|text| text.source.versions() != last.source.versions())
    {
        return Err(Doubt::other_version());
    }
    let doubles = texts.map(Text::double);
    if let [None, None, None, Some((what, name, _))] = doubles {
        return Err(Doubt::new(format!(
            "both sides added the {what} {name}, so it would be there twice"
        )));
    }
    let as_doubt = |(what, name, lines)| Err(Doubt::new(twice(what, name, lines)));
    each(doubles.map(|double| double.map_or(Ok(()), as_doubt)))?;
    check_documents(texts, base, ours, theirs)?;
    let has_several = texts.iter().any(|text| text.documents.len() > 1);
    let by_title = has_several && texts.iter().all(|text| text.titles().is_some());
    let mut names = Names::default();
    let tables = each(texts.map(|text| Tables::of(text, by_title, true, &mut names)))?;
    let [b, o, t, r] = tables.each_ref();
    check_kinds([b, o, t], &names)?;
    one_rule([b, o, t, r].map(|tables| &tables.values), &names)?;
    one_rule([b, o, t, r].map(|tables| &tables.lines), &names)?;
    one_rule([b, o, t, r].map(|tables| &tables.above), &names)?;
    check_order([b, o, t, r], &names)?;
    for (side, other) in [(o, t), (t, o)] {
        check_comments(b, side, other, r, &names)?;
        check_parts([b, side, r], &names, is_json)?;
        check_new_places(b, side, other, &names)?;
    }
    check_moves([b, o, t], &names)?;
    check_new_comments([b, o, t, r], &names)?;
    count_lines(texts)?;
    Ok(changes(b, o, t, r, &names))
}

/// The first law: a value or a line that one side changed is taken, and what both changed in different ways is refused.
fn one_rule<T: PartialEq>(tables: [&BTreeMap<Place, T>; 4], names: &Names) -> Result<(), Doubt> {
    for place in names.all() {
        let [b, o, t, r] = tables.map(|table| table.get(&place));
        let Some(wanted) = rule(b, o, t) else {
            return Err(Doubt::new(format!("both sides changed {}", names.show(place))));
        };
        if wanted != r {
            return Err(Doubt::new(format!(
                "{} would not be as either side wrote it",
                names.show(place)
            )));
        }
    }
    Ok(())
}

/// What is inside of a value is only compared if every text shows it.
fn check_kinds(tables: [&Tables; 3], names: &Names) -> Result<(), Doubt> {
    let [b, o, t] = tables;
    for place in names.all() {
        let kinds: [fn(&Value) -> bool; 3] = [
            |value| matches!(value, Value::Map),
            |value| matches!(value, Value::List(_)),
            |value| matches!(value, Value::Whole(data) if !data.is_nothing()),
        ];
        let values = tables.map(|tables| tables.values.get(&place));
        let has = |is_kind: &&fn(&Value) -> bool| values.iter().flatten().any(|value| is_kind(value));
        let is_mixed = kinds.iter().filter(has).count() > 1;
        let [b, o, t] = [b, o, t].map(|tables| tables.whole.get(&place));
        if is_mixed && rule(b, o, t).is_none() {
            return Err(Doubt::new(format!("both sides changed {}", names.show(place))));
        }
    }
    Ok(())
}

/// The entries of each block in their order.
type Orders = BTreeMap<Option<Place>, Vec<Place>>;

fn orders(tables: &Tables, names: &Names) -> Orders {
    let mut found = Orders::new();
    for place in &tables.order {
        found.entry(names.parent(*place)).or_default().push(*place);
    }
    found
}

/// True if the entries of this block that all of these texts have stand in the same order in the first two.
fn is_same_order<const N: usize>(around: Option<Place>, texts: [&Orders; N]) -> bool {
    let entries = texts.map(|orders| orders.get(&around).map(Vec::as_slice).unwrap_or_default());
    let known = entries.map(|entries| entries.iter().collect::<HashSet<_>>());
    let in_all = |place: &&Place| known.iter().all(|known| known.contains(place));
    let mut orders = entries.iter().map(|entries| entries.iter().filter(in_all));
    let (Some(one), Some(two)) = (orders.next(), orders.next()) else {
        return true;
    };
    one.eq(two)
}

/// The second law: what the result shares with a side has the order of that side. In a map, the order follows the first law:
/// if only one side changed it, the result has the order of this side.
fn check_order(tables: [&Tables; 4], names: &Names) -> Result<(), Doubt> {
    let [b, o, t, r] = tables.map(|tables| orders(tables, names));
    for around in r.keys().copied() {
        let is_same = |one, two| is_same_order(around, [one, two]);
        let is_map = around.is_some_and(|around| {
            let mut values = tables.iter().filter_map(|tables| tables.values.get(&around));
            values.all(|value| matches!(value, Value::Map))
        });
        // a new place of an entry that the other side took out or renamed
        let is_lost = |side| !is_same(side, &b) && is_same_order(around, [side, &b, &r]);
        let fits = |side, other| is_same(side, &r) && (is_same(other, &r) || is_map && is_same(other, &b));
        let is_changed = !is_same(&o, &b) || !is_same(&t, &b);
        let is_right = if is_changed {
            !is_lost(&o) && !is_lost(&t) && (fits(&o, &t) || fits(&t, &o))
        } else {
            is_same(&o, &r) && is_same(&t, &r)
        };
        if !is_right {
            return Err(Doubt::new("one side has another order"));
        }
    }
    Ok(())
}

/// The third law: a comment that belongs to no entry alone stays beside both neighbours, and nothing new comes above it.
fn check_comments(b: &Tables, side: &Tables, other: &Tables, r: &Tables, names: &Names) -> Result<(), Doubt> {
    let loose = |tables: &Tables<'_>, place: Place| -> Vec<String> {
        let lines = tables.above.get(&place).copied().unwrap_or_default().iter();
        lines
            .filter(|line| !line.trim().is_empty())
            .map(ToString::to_string)
            .collect()
    };
    let every = |tables: &Tables<'_>, place: Place| -> Vec<String> {
        let above = tables.above.get(&place).copied().unwrap_or_default();
        let own = tables.lines.get(&place).copied().unwrap_or_default();
        above
            .iter()
            .chain(own)
            .filter(|line| is_comment(line))
            .map(ToString::to_string)
            .collect()
    };
    let has_changed = |place: Place| {
        let old = b.lines.get(&place);
        old.is_some() && other.lines.get(&place) != old
    };
    let above_it: HashMap<Place, Place> = r
        .order
        .windows(2)
        .filter_map(|two| Some((*two.last()?, *two.first()?)))
        .collect();
    let mut before = None;
    for place in side.order.iter().copied() {
        if loose(side, place) != loose(b, place) {
            if has_changed(place) || before.is_some_and(has_changed) {
                return Err(Doubt::new(format!(
                    "a comment beside {} can belong to a changed entry",
                    names.show(place)
                )));
            }
            if above_it.get(&place) != before.as_ref() {
                return Err(Doubt::new(format!(
                    "something new would be above the comment of {}",
                    names.show(place)
                )));
            }
        }
        before = Some(place);
    }
    let mut before = None;
    for place in r.order.iter().copied() {
        let is_new = |before: Place| {
            let has = |tables: &Tables| tables.lines.contains_key(&before);
            has(other) && !has(b) && !has(side)
        };
        if before.is_some_and(is_new) && b.lines.contains_key(&place) && every(r, place) != every(other, place) {
            return Err(Doubt::new(format!(
                "something new would be above the comment of {}",
                names.show(place)
            )));
        }
        before = Some(place);
    }
    Ok(())
}

/// The neighbours of an entry in its block.
#[derive(Clone, Copy, Debug)]
struct Beside {
    above: Option<Place>,
    below: Option<Place>,
    /// The last entry up to this one with a comment or an empty line above it.
    start: Option<Place>,
    /// The last one with a comment.
    heading: Option<Place>,
}

fn neighbours(tables: &Tables, names: &Names) -> HashMap<Place, Beside> {
    let mut found: HashMap<Place, Beside> = HashMap::new();
    let mut last = HashMap::new();
    for place in tables.order.iter().copied() {
        let above = last.insert(names.parent(place), place);
        let before = above.and_then(|above| found.get_mut(&above));
        let (start, heading) = before.map_or((None, None), |before| {
            before.below = Some(place);
            (before.start, before.heading)
        });
        let free = tables.above.get(&place).copied().unwrap_or_default();
        let has_comment = !tables.comments(place).is_empty() || free.iter().any(is_comment);
        found.insert(
            place,
            Beside {
                above,
                below: None,
                start: (has_comment || !free.is_empty()).then_some(place).or(start),
                heading: has_comment.then_some(place).or(heading),
            },
        );
    }
    found
}

/// A comment or an empty line starts a new part of a block. A new entry stays in its part, and its neighbours are not replaced.
fn check_parts([b, side, r]: [&Tables; 3], names: &Names, is_json: bool) -> Result<(), Doubt> {
    let (here, there) = (neighbours(side, names), neighbours(r, names));
    let has_old_block = |place: Place| names.parent(place).is_none_or(|around| b.values.contains_key(&around));
    let is_new = |place: &Place| !b.lines.contains_key(place) && has_old_block(*place);
    for place in side.order.iter().copied().filter(is_new) {
        let (Some(here), Some(there)) = (here.get(&place), there.get(&place)) else {
            continue;
        };
        let has_same_start = match (here.start, there.start) {
            (Some(one), Some(two)) => {
                one == two && side.above.get(&one) == r.above.get(&two) && side.comments(one) == r.comments(two)
            }
            (one, two) => one == two,
        };
        if !has_same_start || here.heading != there.heading {
            return Err(Doubt::new(format!(
                "{} would be in another part of its block",
                names.show(place)
            )));
        }
        let is_replaced = |old: Option<Place>, new: Option<Place>| {
            old.is_some_and(|old| !r.lines.contains_key(&old)) && new.is_some_and(|new| !side.lines.contains_key(&new))
        };
        let has_heading = here.heading == Some(place);
        let is_only_data = is_json && here.heading.is_none();
        let is_beside_other = is_replaced(here.above, there.above) || is_replaced(here.below, there.below);
        if !has_heading && !is_only_data && is_beside_other {
            return Err(Doubt::new(format!(
                "the entry beside {} is replaced",
                names.show(place)
            )));
        }
    }
    Ok(())
}

/// The fourth law: an entry that goes can have a new name or a new place.
fn check_new_places(b: &Tables, side: &Tables, other: &Tables, names: &Names) -> Result<(), Doubt> {
    // a single value is only known together with its name
    let known_by = |place: Place, data| (data, names.name(place).filter(|_| !Data::is_open(data)));
    let mut new = HashMap::new();
    for (place, data) in side.whole.iter().filter(|(place, _)| !b.whole.contains_key(place)) {
        new.entry(known_by(*place, *data)).or_insert(*place);
    }
    let none = Vec::new();
    for (around, below) in &b.below {
        if !side.values.contains_key(around) || below.iter().all(|place| side.values.contains_key(place)) {
            continue;
        }
        let entries = |tables: &Tables| -> BTreeSet<Place> {
            tables.below.get(around).unwrap_or(&none).iter().copied().collect()
        };
        let (old, own, others) = (entries(b), entries(side), entries(other));
        let is_same_news = own.difference(&old).eq(others.difference(&old));
        let has_news = others != old;
        for gone in below.iter().filter(|place| !side.values.contains_key(place)) {
            if !other.values.contains_key(gone) && !is_same_news {
                let place = names.show(*gone);
                return Err(Doubt::new(format!(
                    "both sides took {place} out, and something new is beside it"
                )));
            }
            let Some(data) = b.whole.get(gone).filter(|_| has_news) else {
                continue;
            };
            if let Some(place) = new.get(&known_by(*gone, *data)) {
                let (old, new) = (names.show(*gone), names.show(*place));
                return Err(Doubt::new(format!("one side moved {old} to {new}")));
            }
        }
    }
    Ok(())
}

/// What a new entry can have from an old one, also if something else in it is changed.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Trace<'a> {
    Name(Option<&'a Name>),
    Item(&'a Data),
    Line(&'a str),
}

fn traces<'a>(tables: &Tables<'a>, place: Place, names: &'a Names) -> Vec<Trace<'a>> {
    let data = match tables.values.get(&place) {
        Some(Value::Whole(data)) => Some(*data),
        _ => None,
    };
    let items = data.map(Data::items).unwrap_or_default().iter().map(Trace::Item);
    let text = data.and_then(Data::text).filter(|text| text.trim().contains('\n'));
    let lines = text.unwrap_or_default().lines().map(str::trim);
    let lines = lines
        .filter(|line| line.contains(char::is_alphanumeric))
        .map(Trace::Line);
    let name = Trace::Name(names.name(place));
    [name].into_iter().chain(items).chain(lines).collect()
}

/// What both sides took out can be a new entry now, also if something in it is another one. Only the same new places on both
/// sides are for sure.
fn check_moves([b, o, t]: [&Tables; 3], names: &Names) -> Result<(), Doubt> {
    let is_gone = |place: &Place| [o, t].iter().all(|side| !side.values.contains_key(place));
    let gone: Vec<Place> = b.values.keys().copied().filter(is_gone).collect();
    if gone.is_empty() {
        return Ok(());
    }
    // a single value with a usual name such as `image` says nothing in a new entry, except if its whole block is gone
    let is_single = |side: &Tables, place: Place| {
        let around = names.parent(place);
        let is_in_new = around.is_some_and(|around| !b.values.contains_key(&around));
        is_in_new && matches!(side.values.get(&place), Some(Value::Whole(_)))
    };
    let new = [o, t].map(|side| {
        let mut new: HashMap<_, BTreeSet<Place>> = HashMap::new();
        for place in side.values.keys().filter(|place| !b.values.contains_key(place)) {
            for trace in traces(side, *place, names) {
                new.entry((trace, false)).or_default().insert(*place);
                if !is_single(side, *place) {
                    new.entry((trace, true)).or_default().insert(*place);
                }
            }
        }
        new
    });
    let has_block = |side: &Tables, place: Place| {
        let around = names.parent(place);
        around.is_none_or(|around| side.values.contains_key(&around))
    };
    let mut known = HashSet::new();
    for mut place in gone {
        let is_alone = has_block(o, place) && has_block(t, place);
        let mut traces = traces(b, place, names).into_iter().map(|trace| (trace, is_alone));
        let [ours, theirs] = &new;
        if traces.any(|trace| known.insert(trace) && ours.get(&trace) != theirs.get(&trace)) {
            while let Some(around) = names.parent(place).filter(is_gone) {
                place = around;
            }
            return Err(Doubt::new(format!(
                "both sides took {} out, and it would be at another place again",
                names.show(place)
            )));
        }
    }
    Ok(())
}

/// A heading that both sides wrote above different new entries at one place was meant once.
fn check_new_comments([b, o, t, r]: [&Tables; 4], names: &Names) -> Result<(), Doubt> {
    let is_text = |line: &&&str| is_comment(line) && line.contains(char::is_alphanumeric);
    let mut known: HashMap<&str, bool> = HashMap::new();
    for place in r.order.iter().copied() {
        let [is_old, is_ours, is_theirs] = [b, o, t].map(|table| table.lines.contains_key(&place));
        if is_old {
            known.clear();
            continue;
        }
        if is_ours == is_theirs {
            continue;
        }
        let above = r.above.get(&place).copied().unwrap_or_default();
        for line in above.iter().chain(r.comments(place)).filter(is_text) {
            if *known.entry(line.trim()).or_insert(is_ours) != is_ours {
                return Err(Doubt::new(format!(
                    "both sides added the same comment above {}, so it would be there twice",
                    names.show(place)
                )));
            }
        }
    }
    Ok(())
}

/// The fifth law knows nothing about YAML: each line is there as often as both sides together want it.
fn count_lines(texts: [&Text<'_>; 4]) -> Result<(), Doubt> {
    let counts = count_each(texts.map(|text| text.source.lines.iter().copied()));
    for (text, name) in texts.into_iter().zip(["the base", "ours", "theirs", "the result"]) {
        for (number, line) in (1..).zip(&text.source.lines) {
            let [base, ours, theirs, result] = counts.get(line).copied().unwrap_or_default();
            if !allowed([base, ours, theirs]).contains(&result) {
                let times = match result {
                    0 => "be lost".into(),
                    1 => "be there once".into(),
                    times => format!("be there {times} times"),
                };
                return Err(Doubt::new(format!("line {number} of {name} would {times}")));
            }
        }
    }
    Ok(())
}

/// Several documents need titles, except if new ones only stand behind the old text.
fn check_documents(texts: [&Text<'_>; 4], base: &str, ours: &str, theirs: &str) -> Result<(), Doubt> {
    let [b, o, t] = [texts[0], texts[1], texts[2]];
    let is_single = |text: &Text| text.documents.len() == 1;
    let is_behind = |side: &str| side.starts_with(base);
    if is_single(b)
        && (is_single(o) || is_behind(ours))
        && (is_single(t) || is_behind(theirs))
        && (is_single(o) || is_single(t))
    {
        return Ok(());
    }
    let (Some(b), Some(o), Some(t)) = (b.titles(), o.titles(), t.titles()) else {
        return Err(Doubt::new(
            "it has several documents without a kind and a name of their own",
        ));
    };
    match rule(b, o, t) {
        Some(_) => Ok(()),
        None => Err(Doubt::new("both sides changed which documents there are")),
    }
}

fn in_one_piece<'a>(tables: &Tables<'a>, place: Place) -> Option<&'a Data> {
    match tables.values.get(&place) {
        Some(Value::Whole(data)) => Some(data),
        _ => None,
    }
}

/// Another order, then the changes of both sides in the order of the result, the removed entries at the end.
fn changes(b: &Tables, o: &Tables, t: &Tables, r: &Tables, names: &Names) -> Vec<Change> {
    let outermost = |mut place: Place, tables: &Tables| {
        while let Some(around) = names.parent(place).filter(|around| !tables.values.contains_key(around)) {
            place = around;
        }
        place
    };
    let is_changed = |side: &Tables, place: Place| {
        side.lines.get(&place) != b.lines.get(&place) || in_one_piece(side, place) != in_one_piece(b, place)
    };
    let mut found: Vec<(Place, Side)> = Vec::new();
    let mut known = HashSet::new();
    let removed = b.order.iter().filter(|place| !r.lines.contains_key(place));
    for place in r.order.iter().chain(removed).copied() {
        let by = match (is_changed(o, place), is_changed(t, place)) {
            (true, true) => Side::Both,
            (true, false) => Side::Ours,
            (false, true) => Side::Theirs,
            (false, false) => continue,
        };
        let place = outermost(outermost(place, b), r);
        if known.insert(place) {
            found.push((place, by));
        }
    }
    let change = |(place, by)| Change {
        place: names.show(place),
        by,
    };
    // comments that belong to no entry alone
    let comments = |tables: &Tables, place: Place| -> Vec<String> {
        let above = tables.above.get(&place).copied().unwrap_or_default().iter();
        above.filter(|line| is_comment(line)).map(ToString::to_string).collect()
    };
    let beside = r.order.iter().filter_map(|place| {
        let [old, ours, theirs] = [b, o, t].map(|tables| comments(tables, *place));
        let by = match (ours != old, theirs != old) {
            (true, true) => Side::Both,
            (true, false) => Side::Ours,
            (false, true) => Side::Theirs,
            (false, false) => return None,
        };
        Some(Change {
            place: format!("a comment above {}", names.show(*place)),
            by,
        })
    });
    let beside: Vec<_> = beside.collect();
    let [old, ours, theirs, new] = [b, o, t, r].map(|tables| orders(tables, names));
    let sorted = new.keys().filter_map(|around| {
        let by = match [&ours, &theirs].map(|side| is_same_order(*around, [side, &old])) {
            [false, false] => Side::Both,
            [false, true] => Side::Ours,
            [true, false] => Side::Theirs,
            [true, true] => return None,
        };
        let place = format!("the order in {}", names.show((*around)?));
        Some(Change { place, by })
    });
    let sorted: Vec<_> = sorted.collect();
    sorted
        .into_iter()
        .chain(found.into_iter().map(change))
        .chain(beside)
        .collect()
}
