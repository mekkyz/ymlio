//! Offers about whole keys: one that is missing, and one with too many or too few spaces in front.

use super::actions::{Offer, all_nodes, lines_that_change, shown_name};
use std::collections::HashMap;
use std::ops::Range;
use ymlio_core::compare::{Data, What, compare};
use ymlio_core::lint::{Cure, Finding, MissingKey};
use ymlio_core::schema::Rule;
use ymlio_core::text::line_start;
use ymlio_core::{Editor, Kind, NodeId, Path, ReadAs, SetOptions, Step, Style, Tree};

/// A key and its value.
type Entry = (NodeId, NodeId);

/// A title has to name all of them.
const MOST_KEYS: usize = 10;

/// The findings of the text, and how to get the ones of another text.
struct Before<'c> {
    findings: Vec<Finding<Rule>>,
    check: &'c dyn Fn(&str) -> Vec<Finding<Rule>>,
}

/// The offer for a finding about a whole key.
pub(super) fn offer(tree: &Tree, finding: &Finding<Rule>, check: &dyn Fn(&str) -> Vec<Finding<Rule>>) -> Option<Offer> {
    let before = || Before {
        findings: check(tree.text()),
        check,
    };
    match &finding.cure {
        Some(Cure::Keys(keys)) => {
            let before = before();
            with_keys(tree, finding, keys, &before)
                .or_else(|| with_keys(tree, finding, &without_defaults(keys)?, &before))
        }
        Some(Cure::Around(target)) => {
            let before = before();
            let around = further_left(tree, finding, target, &before);
            around
                .or_else(|| moved(tree, finding, target, &before))
                .or_else(|| further_right(tree, finding, &before))
        }
        Some(Cure::Inside) => further_right(tree, finding, &before()),
        None if finding.rule == Rule::UnknownKey => further_right(tree, finding, &before()),
        Some(Cure::Name(_) | Cure::Quotes) | None => None,
    }
}

/// The map that a finding is about. It stands at the key of the map, or where the map starts.
fn map_at(tree: &Tree, finding: &Finding<Rule>) -> Option<NodeId> {
    let at = finding.place.offset;
    let starts_there = |id: &NodeId| tree.node(*id).span.start as usize == at;
    let map = if finding.end.offset > at {
        entries(tree).find(|(key, _)| starts_there(key))?.1
    } else {
        all_nodes(tree).find(|id| starts_there(id) && tree.node(*id).kind == Kind::Map)?
    };
    (tree.node(map).kind == Kind::Map).then_some(map)
}

fn entries(tree: &Tree) -> impl Iterator<Item = Entry> {
    all_nodes(tree).flat_map(|id| tree.entries(id))
}

/// The same keys with an empty place for each default.
fn without_defaults(keys: &[MissingKey]) -> Option<Vec<MissingKey>> {
    let open = |key: &MissingKey| MissingKey {
        value: key.value.clone().filter(|_| !key.is_default),
        is_default: false,
        ..key.clone()
    };
    keys.iter()
        .any(|key| key.is_default)
        .then(|| keys.iter().map(open).collect())
}

/// A key gets the only value that the schema allows, or its default. Any other one stays empty, so there is still a finding.
fn with_keys(tree: &Tree, finding: &Finding<Rule>, keys: &[MissingKey], before: &Before) -> Option<Offer> {
    if keys.len() > MOST_KEYS {
        return None;
    }
    let (document, path) = tree.locate_value(map_at(tree, finding)?);
    let paths: Vec<Path> = keys.iter().map(|key| path.join(Step::Key(key.name.clone()))).collect();
    let mut editor = Editor::new(tree).ok()?;
    let mut words = Vec::new();
    for (key, path) in keys.iter().zip(&paths) {
        let word = mark(tree.text(), words.len());
        let options = SetOptions {
            read_as: if key.is_text { ReadAs::Text } else { ReadAs::Yaml },
            ..SetOptions::default()
        };
        let value = key.value.as_ref().unwrap_or(&word);
        editor.set(document, path, value, options).ok()?;
        if key.value.is_none() {
            words.push(word);
        }
    }
    let with_words = editor.finish().ok()?.text;
    let text = words
        .iter()
        .try_fold(with_words.clone(), |text, word| without_word(&text, word))?;
    let after = tree.read_again(&text);
    let is_empty = |path: &Path| {
        let found = after.find(document, path);
        found.is_ok_and(|found| after.node(found.value).style == Style::Empty)
    };
    let mut open = keys.iter().zip(&paths).filter(|(key, _)| key.value.is_none());
    if !open.all(|(_, path)| is_empty(path)) || !has_only_new_keys(tree, &after, (document, &paths), before) {
        return None;
    }
    let mut defaults = keys.iter().zip(&paths).filter(|(key, _)| key.is_default);
    if !defaults.all(|(_, path)| is_fine(&after, document, path, before)) {
        return None;
    }
    Some(Offer::at(finding.place, title_of_keys(keys), text).with_places(with_words, words))
}

/// True if no finding is about this key or its value.
fn is_fine(after: &Tree, document: usize, path: &Path, before: &Before) -> bool {
    let findings = (before.check)(after.text());
    let place = after.find(document, path).ok().and_then(|found| {
        let end = after.node(found.value).span.end as usize;
        Some(after.node(found.key?).span.start as usize..end)
    });
    place.is_some_and(|place| !findings.iter().any(|finding| place.contains(&finding.place.offset)))
}

/// A word that is not in the text.
fn mark(text: &str, number: usize) -> String {
    let mut mark = format!("value{number}");
    while text.contains(&mark) {
        mark.push('x');
    }
    mark
}

/// In brackets, the blank behind the colon stays, because `{name:}` is another key for some programs.
fn without_word(text: &str, word: &str) -> Option<String> {
    let (before, behind) = text.split_once(word)?;
    let is_last = behind.is_empty() || behind.starts_with(['\n', '\r']);
    let before = if is_last { before.trim_end_matches(' ') } else { before };
    Some([before, behind].concat())
}

/// Such as `Add kind: Pod and spec, the value of spec is still missing`.
fn title_of_keys(keys: &[MissingKey]) -> String {
    let part = |key: &MissingKey| match &key.value {
        Some(value) => {
            let kind = if key.is_default { " (the default)" } else { "" };
            format!("{}: {}{kind}", shown_name(&key.name), shown_name(value))
        }
        None => shown_name(&key.name),
    };
    let parts: Vec<String> = keys.iter().map(part).collect();
    let open: Vec<String> = keys.iter().filter(|key| key.value.is_none()).map(part).collect();
    let rest = match open.len() {
        0 => String::new(),
        1 if keys.len() == 1 => ", its value is still missing".into(),
        1 => format!(", the value of {} is still missing", open.concat()),
        count if count == keys.len() => ", their values are still missing".into(),
        _ => format!(", the values of {} are still missing", and(&open)),
    };
    format!("Add {}{rest}", and(&parts))
}

fn and(names: &[String]) -> String {
    match names.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, others)) => format!("{} and {last}", others.join(", ")),
        None => String::new(),
    }
}

/// True if nothing else is new, and only the new keys can have new findings.
fn has_only_new_keys(tree: &Tree, after: &Tree, (document, keys): (usize, &[Path]), before: &Before) -> bool {
    let (Ok(old), Ok(new)) = (Data::read(tree), Data::read(after)) else {
        return false;
    };
    let report = compare(&old, &new);
    let is_new = |what: &What| matches!(what, What::Added(_));
    let spans = keys.iter().filter_map(|path| {
        let found = after.find(document, path).ok()?;
        let end = after.node(found.value).span.end;
        Some(after.node(found.key?).span.start as usize..end as usize + 1)
    });
    let spans: Vec<Range<usize>> = spans.collect();
    let is_about_new = |finding: &&Finding<Rule>| spans.iter().any(|span| span.contains(&finding.place.offset));
    after.problems().is_empty()
        && report.differences.len() == keys.len()
        && report.differences.iter().all(|difference| is_new(&difference.what))
        && new_findings(&before.findings, &(before.check)(after.text()))
            .iter()
            .all(is_about_new)
}

/// The findings that the old text does not have.
fn new_findings<'f>(old: &[Finding<Rule>], after: &'f [Finding<Rule>]) -> Vec<&'f Finding<Rule>> {
    let mut known: HashMap<(Rule, &str), usize> = HashMap::new();
    for finding in old {
        *known.entry((finding.rule, &finding.message)).or_default() += 1;
    }
    let mut new = Vec::new();
    for finding in after {
        match known.get_mut(&(finding.rule, finding.message.as_str())) {
            Some(count) if *count > 0 => *count -= 1,
            _ => new.push(finding),
        }
    }
    new
}

/// How many findings are left, if this one is gone, no other one came and no key is there twice.
fn left(tree: &Tree, finding: &Finding<Rule>, text: &str, before: &Before) -> Option<usize> {
    let new = tree.read_again(text);
    if !new.problems().is_empty() || new.double_keys().len() > tree.double_keys().len() {
        return None;
    }
    let after = (before.check)(text);
    let is_same = |other: &&Finding<Rule>| (other.rule, &other.message) == (finding.rule, &finding.message);
    let count = |all: &[Finding<Rule>]| all.iter().filter(is_same).count();
    let is_solved = count(&after) < count(&before.findings) && new_findings(&before.findings, &after).is_empty();
    is_solved.then_some(after.len())
}

/// All single values in their order, which are the same if only the spaces in front of some lines change.
fn has_same_values(tree: &Tree, text: &str) -> bool {
    let after = tree.read_again(text);
    let values = |tree: &Tree| -> Vec<(Kind, Style, String)> {
        let single = all_nodes(tree).filter(|id| {
            let node = tree.node(*id);
            !node.is_collection() && node.style != Style::Empty
        });
        let value = |id: NodeId| (tree.node(id).kind, tree.node(id).style, tree.value(id).into_owned());
        single.map(value).collect()
    };
    let count = |tree: &Tree| (tree.documents().len(), tree.comments().count());
    count(tree) == count(&after) && values(tree) == values(&after)
}

/// The entries of the map around a key or a value, and the number of this one.
fn neighbours(tree: &Tree, at: usize) -> Option<(NodeId, Vec<Entry>, usize)> {
    let is_there = |id: NodeId| tree.node(id).span.start as usize == at;
    let (key, _) =
        entries(tree).find(|(key, value)| is_there(*key) || is_there(*value) && !tree.node(*value).is_collection())?;
    let map = tree.parent(key)?;
    let all: Vec<_> = tree.entries(map).collect();
    let number = all.iter().position(|(other, _)| *other == key)?;
    // an action such as {{ x | nindent 4 }} has its own number of spaces
    let is_clear = tree.node(map).style != Style::Flow && !tree.is_template();
    is_clear.then_some((map, all, number))
}

/// The lines of some entries, with the comments right above the first one. `None` if a key is not the first word of its line.
fn lines_of(tree: &Tree, entries: &[Entry]) -> Option<Range<usize>> {
    let text = tree.text();
    let ((first, _), (key, value)) = (entries.first()?, entries.last()?);
    let start = tree.node(*first).outer_start as usize;
    let mut from = line_start(text, start);
    let before = text.get(from..start)?;
    if !before.chars().all(|letter| letter == ' ') {
        return None;
    }
    while let Some(above) = text.get(..from).and_then(|above| above.strip_suffix('\n')) {
        let line = above.get(line_start(above, above.len())..)?;
        if !line.strip_prefix(before).is_some_and(|rest| rest.starts_with('#')) {
            break;
        }
        from -= line.len() + 1;
    }
    let last = tree.node(*value).span.end.max(tree.node(*key).span.end) as usize;
    let last = last.saturating_sub(usize::from(text.get(..last)?.ends_with('\n')));
    let end = text
        .get(last..)?
        .find('\n')
        .map_or(text.len(), |length| last + length + 1);
    Some(from..end)
}

/// The text with other lines in this place, each made by `shift`.
fn shifted(text: &str, lines: Range<usize>, shift: impl Fn(&str) -> Option<String>) -> Option<String> {
    let is_empty = |line: &str| line.trim().is_empty();
    let new = text.get(lines.clone())?.split_inclusive('\n');
    let new = new.map(|line| {
        if is_empty(line) {
            Some(line.to_string())
        } else {
            shift(line)
        }
    });
    let new = new.collect::<Option<String>>()?;
    Some([text.get(..lines.start)?, &new, text.get(lines.end..)?].concat())
}

fn spaces(count: usize) -> String {
    match count {
        0 => "no space".into(),
        1 => "1 space".into(),
        _ => format!("{count} spaces"),
    }
}

/// Such as `Write 4 spaces before image instead of 2, so it belongs to services.web`.
fn title_of_spaces(tree: &Tree, moved: &[Entry], (old, new): (usize, usize), map: &Path) -> String {
    let names: Vec<String> = moved.iter().map(|(key, _)| shown_name(&tree.value(*key))).collect();
    let they = if names.len() == 1 { "it belongs" } else { "they belong" };
    let map = if map.is_empty() {
        "the whole document".into()
    } else {
        map.to_string()
    };
    format!(
        "Write {} before {} instead of {old}, so {they} to {map}",
        spaces(new),
        and(&names)
    )
}

/// The key and all below it in its map belong to a map around it.
fn further_left(tree: &Tree, finding: &Finding<Rule>, target: &Path, before: &Before) -> Option<Offer> {
    let (map, all, number) = neighbours(tree, finding.place.offset)?;
    let moved = all.get(number..).filter(|moved| moved.len() <= MOST_KEYS)?;
    let (around, _) = target.split_last()?;
    let document = tree.node(map).document as usize;
    let right = tree.find(document, &around).ok()?.value;
    let (old, new) = (tree.node(map).indent as usize, tree.node(right).indent as usize);
    let gone = old.checked_sub(new).filter(|gone| *gone > 0)?;
    let shift = |line: &str| match line.strip_prefix(&" ".repeat(gone)) {
        Some(rest) => Some(rest.to_string()),
        None => line
            .trim_start()
            .starts_with('#')
            .then(|| line.trim_start().to_string()),
    };
    let text = shifted(tree.text(), lines_of(tree, moved)?, shift)?;
    if !has_same_values(tree, &text) {
        return None;
    }
    left(tree, finding, &text, before)?;
    let title = title_of_spaces(tree, moved, (old, new), &around);
    Some(Offer::at(
        finding.place,
        title + &lines_that_change(tree.text(), &text),
        text,
    ))
}

/// Something else follows in its map, so the lines get another place.
fn moved(tree: &Tree, finding: &Finding<Rule>, target: &Path, before: &Before) -> Option<Offer> {
    let key = entries(tree).find(|(key, _)| tree.node(*key).span.start as usize == finding.place.offset)?;
    let (document, path) = tree.locate_value(key.1);
    let mut editor = Editor::new(tree).ok()?;
    editor.move_entry(document, &path, target).ok()?;
    let text = editor.finish().ok()?.text;
    let (around, _) = target.split_last()?;
    let around = if around.is_empty() {
        "the end of the document".into()
    } else {
        around.to_string()
    };
    let title = format!("Move {} to {around}", shown_name(&tree.value(key.0)));
    let more = lines_that_change(tree.text(), &text);
    left(tree, finding, &text, before)?;
    Some(Offer::at(finding.place, title + &more, text))
}

/// The entries below an empty value belong into it, as many as fit there. The finding is about the value or about one of them.
fn further_right(tree: &Tree, finding: &Finding<Rule>, before: &Before) -> Option<Offer> {
    // each one is compared with its schema
    const MOST_BYTES: usize = 2 << 20;
    let most = MOST_BYTES
        .checked_div(tree.text().len())
        .unwrap_or(1)
        .clamp(1, MOST_KEYS);
    let (map, all, number) = neighbours(tree, finding.place.offset)?;
    let is_empty = |(_, value): &Entry| tree.node(*value).style == Style::Empty;
    let empty = all.get(..=number)?.iter().rposition(is_empty)?;
    let (above, below) = all.split_at_checked(empty + 1)?;
    // nobody looks at what is in a key that the schema does not know
    let start = tree.node(above.last()?.0).span.start as usize;
    let is_unknown = |other: &Finding<Rule>| other.rule == Rule::UnknownKey && other.place.offset == start;
    if before.findings.iter().any(is_unknown) {
        return None;
    }
    let least = (number - empty).max(1);
    let old = tree.node(map).indent as usize;
    let around = std::iter::successors(tree.parent(map), |node| tree.parent(*node));
    let around = around.map(|node| tree.node(node).indent as usize);
    let step = around
        .filter_map(|around| old.checked_sub(around))
        .find(|step| *step > 0)
        .unwrap_or(2);
    let shift = |line: &str| Some(" ".repeat(step) + line);
    let tries = (least..=below.len()).take(most).filter_map(|count| {
        let moved = below.get(..count)?;
        let text = shifted(tree.text(), lines_of(tree, moved)?, shift)?;
        let left = has_same_values(tree, &text).then(|| left(tree, finding, &text, before))??;
        Some((left, moved, text))
    });
    let (_, moved, text) = tries.min_by_key(|(findings, ..)| *findings)?;
    let (_, path) = tree.locate_value(above.last()?.1);
    let title = title_of_spaces(tree, moved, (old, old + step), &path);
    Some(Offer::at(
        finding.place,
        title + &lines_that_change(tree.text(), &text),
        text,
    ))
}
