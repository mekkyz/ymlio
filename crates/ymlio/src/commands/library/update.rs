//! Gives keys of a map their values, as `update` of a dict does. All of them are one change with one proof.

use super::request::{Request, Value, Way, parse_json};
use super::value::is_same;
use super::words::is_key_with_dot;
use super::{because, check_kind, note_about_tag, refuse_whole_table};
use crate::command_line::Call;
use crate::commands::changes::{After, already_there, check_value};
use crate::failure::{Failure, Result};
use crate::input::Source;
use crate::places::{Choice, Wanted};
use std::cmp::Reverse;
use std::collections::HashSet;
use ymlio_core::{Address, Editor, Kind, NodeId, Path, Position, Problem, ReadAs, SetOptions, Step, Tree};

/// A document and the path of a map in it.
type Place = (usize, Path);

/// A key with its place and the value that it should have.
struct Part<'v> {
    place: Place,
    value: &'v Value,
    /// Where the old value starts, `None` for a new key.
    start: Option<u32>,
}

impl Request {
    /// `None` if nothing changes.
    pub(super) fn update(
        &self,
        call: &Call,
        source: &Source,
        path: &str,
        values: &[(String, Value)],
        way: Way,
    ) -> Result<Option<After>> {
        let tree = source.any_tree()?;
        let (wanted, choice) = (self.wanted(call, path)?, self.choice());
        let explain = |problem: Problem| choice.explain(call, source, &tree, &wanted, problem);
        let mut open: Vec<Part> = Vec::new();
        for (document, map) in self.maps(call, source, &tree, &wanted, values, way)? {
            open.extend(values.iter().map(|(key, value)| Part {
                place: (document, map.join(Step::Key(key.clone()))),
                value,
                start: None,
            }));
        }
        let mut editor = Editor::new(&tree).map_err(explain)?;
        let mut notes = Vec::new();
        let mut is_first = true;
        loop {
            let text = editor.text().to_string();
            let now = tree.read_again(&text);
            let (new, same) = self.differing(&now, open, is_first).map_err(explain)?;
            if new.is_empty() {
                break;
            }
            if is_first {
                new.iter()
                    .try_for_each(|part| refuse_whole_table(&tree, &part.place.1))?;
                check_keys(call, source, &tree, &new, &same, way)?;
            }
            write(&mut editor, &now, &new, &same, way).map_err(explain)?;
            for part in new.iter().filter(|_| is_first) {
                let place = (part.place.0, &part.place.1);
                if !way.changes_type {
                    check_kind(&tree, place, part.value, self.language)?;
                }
                if matches!(part.value, Value::Text(_)) {
                    notes.extend(note_about_tag(&tree, place, self.language));
                }
            }
            // a new value of an anchor can have changed what was the same
            (open, is_first) = (same, false);
        }
        if editor.text() == tree.text() {
            return Ok(None);
        }
        editor.keep_aliases();
        let mut changed = editor.finish().map_err(explain)?;
        let elsewhere = changed.changes.iter();
        let elsewhere = elsewhere.filter_map(|change| already_there(&tree, change, way.creates_path));
        notes.extend(elsewhere);
        changed.notes.extend(notes);
        After::new(source, &tree, changed).map(Some)
    }

    /// The parts that need a new value, and the ones that have it.
    fn differing<'v>(
        &self,
        now: &Tree,
        parts: Vec<Part<'v>>,
        is_first: bool,
    ) -> ymlio_core::Result<(Vec<Part<'v>>, Vec<Part<'v>>)> {
        let (mut new, mut same, mut shared) = (Vec::new(), Vec::new(), Vec::new());
        let mut own = HashSet::new();
        for mut part in parts {
            let (document, path) = &part.place;
            match now.find(*document, path) {
                Ok(found) => {
                    let old = now.resolve(found.value).unwrap_or(found.value);
                    part.start = Some(now.node(found.value).span.start);
                    if is_same(now, old, &part.value.json(), self.language) {
                        same.push(part);
                    } else if found.alias.is_some() {
                        shared.push((found.value, part));
                    } else {
                        own.insert(found.value);
                        new.push(part);
                    }
                }
                Err(problem) if is_first && !problem.is_missing() => return Err(problem),
                Err(_) => {
                    let around = path.split_last().map(|(around, _)| around);
                    // the map can be gone with the value around it
                    if is_first || around.is_some_and(|around| now.find(*document, &around).is_ok()) {
                        part.start = None;
                        new.push(part);
                    }
                }
            }
        }
        for (value, part) in shared {
            // the map that << takes it from gets it too
            let parts = if own.contains(&value) { &mut same } else { &mut new };
            parts.push(part);
        }
        Ok((new, same))
    }

    /// The maps that get the keys.
    fn maps(
        &self,
        call: &Call,
        source: &Source,
        tree: &Tree,
        wanted: &Wanted,
        values: &[(String, Value)],
        way: Way,
    ) -> Result<Vec<Place>> {
        let choice = self.choice();
        let address = wanted.address().cloned().unwrap_or_default();
        if address.count_stars() > 0 {
            let explain = |problem| choice.explain(call, source, tree, wanted, problem);
            let maps = self.all_maps(tree, &address, way.creates_path);
            let maps = maps.map_err(|problem| with_create(explain(problem), tree, &choice))?;
            return check_nested(&maps, values).map(|()| maps);
        }
        if address == Address::default() && tree.documents().is_empty() {
            return Ok(vec![(0, Path::default())]);
        }
        let found = choice.one(call, source, tree, wanted).and_then(|(document, path)| {
            let found = tree.find(document, &path);
            let found = found.map_err(|problem| choice.explain(call, source, tree, wanted, problem))?;
            Ok((document, path, found.value))
        });
        let maps = match (found, values.first()) {
            (Ok((document, path, value)), _) => {
                check_map(tree, &path, value)?;
                return Ok(vec![(document, path)]);
            }
            (Err(failure), Some((key, _))) if is_missing(&failure) => {
                if !way.creates_path {
                    return Err(with_create(failure, tree, &choice));
                }
                self.check_dots(call, source, tree, wanted)?;
                let first = Wanted::Path {
                    typed: address.to_string(),
                    address: address.join(&Address::from(Path::from_iter([Step::Key(key.clone())]))),
                };
                let found = choice.several(call, source, (tree, tree), &first, true)?;
                let around = |(document, path): Place| Some((document, path.split_last()?.0));
                found.into_iter().filter_map(around).collect::<Vec<Place>>()
            }
            (Err(failure), _) => return Err(failure),
        };
        let is_new_item = |step: &Step| step.as_position() == Some(Position::End);
        if maps.iter().any(|(_, path)| path.steps().iter().any(is_new_item)) {
            let message = format!("{address} is in a new item, and set adds it with all its keys at once");
            return Err(because(message, "wrong-path"));
        }
        Ok(maps)
    }

    /// The maps that a path with a star means, each one once.
    fn all_maps(&self, tree: &Tree, address: &Address, creates: bool) -> ymlio_core::Result<Vec<Place>> {
        let documents = match &self.document {
            None => (0..tree.documents().len()).collect(),
            Some(document) => vec![tree.choose_document(&Path::default(), Some(document))?],
        };
        let star = address.count_stars();
        let (_, rest) = address.split_at_star(star);
        let (mut maps, mut lacking) = (Vec::new(), Vec::new());
        let mut nothing = None;
        for document in documents {
            let places = match tree.matches(document, address) {
                Ok(places) => places,
                // another document can have it
                Err(problem) if problem.is_missing() => {
                    nothing = nothing.or(Some(problem));
                    continue;
                }
                Err(problem) => return Err(problem),
            };
            for place in places {
                if let Some(found) = place.found {
                    maps.push((document, place.path, found));
                } else if !place.is_shared_entry(star) {
                    let entry = Address::from(place.path).join(&rest);
                    lacking.push((document, tree.locate(document, &entry)?));
                }
            }
        }
        if let (Some((document, path)), false) = (lacking.first(), creates) {
            tree.find(*document, path)?;
        }
        if maps.is_empty() && lacking.is_empty() {
            let message = format!("nothing here has {address}");
            return Err(nothing.unwrap_or_else(|| Problem::new("no-such-item", message, "")));
        }
        // an alias has the keys of its anchor
        maps.sort_by_key(|(_, _, found)| found.alias.is_some());
        let mut known = HashSet::new();
        let mut places = Vec::new();
        for (document, path, found) in maps {
            check_map(tree, &path, found.value)?;
            if known.insert(tree.resolve(found.value).unwrap_or(found.value)) {
                places.push((document, path));
            }
        }
        places.extend(lacking);
        Ok(places)
    }
}

/// `[**].spec` can find a map inside of another one. With a new value for the key between them, both would be meant.
fn check_nested(maps: &[Place], values: &[(String, Value)]) -> Result<()> {
    let known: HashSet<&Place> = maps.iter().collect();
    for (document, map) in maps {
        let mut inner = map.clone();
        while let Some((around, key)) = inner.split_last().map(|(around, key)| (around, key.clone())) {
            let has_key = values.iter().any(|(name, _)| key.as_key() == Some(name));
            if has_key && known.contains(&(*document, around.clone())) {
                let message = format!("{map} is inside of {around}, so both cannot get new values");
                return Err(because(message, "other-type"));
            }
            inner = around;
        }
    }
    Ok(())
}

/// Refuses a new key that is probably a typo. One that another map of the same path has is right.
fn check_keys(call: &Call, source: &Source, tree: &Tree, new: &[Part], same: &[Part], way: Way) -> Result<()> {
    let last = |part: &Part| part.place.1.steps().last().and_then(Step::as_key).map(str::to_string);
    let known = new.iter().chain(same).filter(|part| part.start.is_some());
    let known: HashSet<String> = known.filter_map(last).collect();
    let options = SetOptions {
        read_as: ReadAs::Text,
        creates_path: way.creates_path,
    };
    for part in new {
        if part.start.is_none() && last(part).is_some_and(|key| known.contains(&key)) {
            continue;
        }
        let (document, path) = &part.place;
        let entry = Wanted::Path {
            typed: path.to_string(),
            address: Address::from(path.clone()),
        };
        check_value(call, source, tree, (*document, path), &entry, "", options)?;
    }
    Ok(())
}

/// If an anchor goes with an old value, its aliases have to get the values that they keep.
fn write(editor: &mut Editor, now: &Tree, new: &[Part], same: &[Part], way: Way) -> ymlio_core::Result<()> {
    let before = editor.clone();
    let Err(problem) = write_parts(editor, now, new.iter().collect(), way) else {
        return Ok(());
    };
    let has_alias = |part: &&Part| {
        let found = now.find(part.place.0, &part.place.1);
        found.is_ok_and(|found| now.raw(now.node(found.value).span).contains('*'))
    };
    let aliases: Vec<&Part> = same.iter().filter(has_alias).collect();
    if aliases.is_empty() {
        return Err(problem);
    }
    *editor = before;
    write_parts(editor, now, new.iter().chain(aliases).collect(), way).map_err(|_| problem)
}

/// An alias stands behind its anchor, so the last value goes first. New keys come in their order.
fn write_parts(editor: &mut Editor, tree: &Tree, parts: Vec<&Part>, way: Way) -> ymlio_core::Result<()> {
    let (mut old, new): (Vec<&Part>, Vec<&Part>) = parts.into_iter().partition(|part| part.start.is_some());
    old.sort_by_key(|part| Reverse(part.start));
    if !tree.text().contains('&') {
        // values of one kind are written at once
        old.sort_by_key(|part| matches!(part.value, Value::Text(_)));
    }
    let mut written = Vec::new();
    for part in old.into_iter().chain(new) {
        let (text, read_as) = match part.value {
            Value::Text(text) => (text.clone(), ReadAs::Text),
            Value::Word(json) | Value::Several(json) => {
                let text = tree.write_json(&parse_json(json)).map_err(|problem| {
                    let message = format!("{}: {}", part.place.1, problem.message);
                    Problem { message, ..problem }
                })?;
                (text, ReadAs::Yaml)
            }
        };
        written.push((read_as, (part.place.clone(), text)));
    }
    for alike in written.chunk_by(|one, other| one.0 == other.0) {
        let options = SetOptions {
            read_as: alike.first().map(|(read_as, _)| *read_as).unwrap_or_default(),
            creates_path: way.creates_path,
        };
        let values = alike.iter().map(|(_, value)| value.clone()).collect();
        editor
            .set_each_in_documents(values, options)
            .map_err(|(_, problem)| problem)?;
    }
    Ok(())
}

/// Only a map has keys. In a list, a key such as `0` would be an item.
fn check_map(tree: &Tree, path: &Path, value: NodeId) -> ymlio_core::Result<()> {
    let value = tree.resolve(value).unwrap_or(value);
    let node = tree.node(value);
    let what = match node.kind {
        Kind::List => "a list",
        Kind::Scalar if !node.has_action && !tree.is_tagged(value, "null") => "a single value",
        _ => return Ok(()),
    };
    let path = path.to_string();
    let path = if path.is_empty() { "the document" } else { &path };
    let message = format!("{path} is {what}, and only a map has keys");
    Err(Problem::new("other-type", message, "").at(tree.place(node.outer_start)))
}

fn is_missing(failure: &Failure) -> bool {
    failure.messages.iter().all(|message| message.cause.is_missing)
}

/// Only for a key that a map can get. In one of several documents, that needs its number.
fn with_create(mut failure: Failure, tree: &Tree, choice: &Choice) -> Failure {
    let has_one = tree.documents().len() < 2 || choice.has_document();
    for message in &mut failure.messages {
        if has_one && message.cause.code == "no-such-key" && !is_key_with_dot(&message.text) {
            message.text.push_str(", --create adds all of it");
        }
    }
    failure
}
