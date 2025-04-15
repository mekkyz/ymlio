//! What an editor can offer at a finding: possible repairs, and another form of a value.

use super::message::Places;
use std::ops::Range;
use ymlio_core::compare::{Data, compare};
use ymlio_core::json::string;
use ymlio_core::lint::{Finding, Rule, check};
use ymlio_core::preview::Preview;
use ymlio_core::reader::Meaning;
use ymlio_core::text::excerpt;
use ymlio_core::{Editor, NodeId, Path, Place, ReadAs, Repair, SetOptions, Tree, parse};

/// An editor can ask with a whole file selected.
const MOST_VALUES: usize = 10;

/// A new text for the whole file, which nobody has chosen yet.
#[derive(Clone)]
pub(super) struct Offer {
    title: String,
    text: String,
}

/// The offers for the findings of one line. `repairs` keeps the ones of this text, because looking for them takes a moment.
pub(super) fn offers(text: &str, findings: &[&Finding], repairs: &mut Option<Vec<Offer>>) -> Vec<Offer> {
    let mut offers: Vec<Offer> = Vec::new();
    if findings.iter().any(|finding| finding.rule == Rule::Syntax) {
        offers.clone_from(repairs.get_or_insert_with(|| possible_repairs(text)));
    }
    let values = findings.iter().filter(|finding| finding.rule != Rule::Syntax);
    let values: Vec<_> = values.take(MOST_VALUES).collect();
    if !values.is_empty() {
        let tree = parse(text);
        for finding in values {
            for mut offer in for_value(&tree, finding) {
                if findings.len() > 1 {
                    offer.title += &format!(" (column {})", finding.place.column);
                }
                offers.push(offer);
            }
        }
    }
    offers
}

fn possible_repairs(text: &str) -> Vec<Offer> {
    let mut offers: Vec<Offer> = Vec::new();
    for repair in parse(text).repairs() {
        let title = title(&repair, text);
        if offers.iter().all(|known| known.title != title) {
            let text = repair.text;
            offers.push(Offer { title, text });
        }
    }
    offers
}

/// Such as `Possible repair, line 4: write " at the end of the value`. The line can be another one than the one of the finding.
fn title(repair: &Repair, text: &str) -> String {
    let step = |cause: &ymlio_core::Problem| {
        let line = cause.place.map_or(1, |place| place.line);
        format!("line {line}: {}", cause.hint)
    };
    let steps: Vec<_> = repair.causes.iter().map(step).collect();
    let more = lines_that_change(text, &repair.text);
    format!("Possible repair, {}{more}", steps.join(", then "))
}

/// An editor shows only the title, and nobody would expect the other lines.
fn lines_that_change(old: &str, new: &str) -> String {
    let preview = Preview::new(old, new, 0);
    // a line that is very different counts as removed and added
    match preview.changed + preview.added.max(preview.removed) {
        0 | 1 => String::new(),
        count => format!(" ({count} lines change)"),
    }
}

fn for_value(tree: &Tree, finding: &Finding) -> Vec<Offer> {
    let offers = match finding.rule {
        Rule::BooleanWord => vec![in_quotes(tree, finding), as_switch(tree, finding)],
        Rule::LostZero
        | Rule::LeadingZero
        | Rule::Base60
        | Rule::NumberOrText
        | Rule::RoundedNumber
        | Rule::TemplateBraces => vec![in_quotes(tree, finding)],
        Rule::LostColor => vec![color_in_quotes(tree, finding)],
        Rule::UnknownAlias => vec![star_in_quotes(tree, finding)],
        Rule::InvisibleCharacter => without_character(tree, finding),
        Rule::DuplicateKey | Rule::Syntax => Vec::new(),
    };
    offers.into_iter().flatten().collect()
}

fn in_quotes(tree: &Tree, finding: &Finding) -> Option<Offer> {
    let value = value_at(tree, finding)?;
    let title = format!("Write {} in quotes", excerpt(value.text));
    Some(Offer {
        title,
        text: with_value(tree, &value, value.text, ReadAs::Text)?,
    })
}

/// `no` as `false`, which all programs read alike.
fn as_switch(tree: &Tree, finding: &Finding) -> Option<Offer> {
    let value = value_at(tree, finding)?;
    let Meaning::Boolean(is_on) = tree.reading(value.node).yaml11 else {
        return None;
    };
    let title = format!("Write {is_on} instead of {} if it is a switch", excerpt(value.text));
    Some(Offer {
        title,
        text: with_value(tree, &value, &is_on.to_string(), ReadAs::Yaml)?,
    })
}

/// `None` if more than the value with the lost color would change.
fn color_in_quotes(tree: &Tree, finding: &Finding) -> Option<Offer> {
    let span = finding.place.offset..finding.end.offset;
    let color = tree.text().get(span.clone())?;
    let title = format!("Write \"{color}\" in quotes");
    let text = replaced(tree, span, &format!("\"{color}\""));
    let after = parse(&text);
    let report = compare(&Data::read(tree).ok()?, &Data::read(&after).ok()?);
    let is_one = report.is_complete && report.differences.len() == 1;
    is_one.then_some(Offer { title, text })
}

/// `*.example.com` as a text. `None` for a key, and behind `<<`, where only a map can be.
fn star_in_quotes(tree: &Tree, finding: &Finding) -> Option<Offer> {
    let span = finding.place.offset..finding.end.offset;
    let star = tree.text().get(span.clone())?;
    let alias = all_nodes(tree).find(|id| tree.node(*id).span.range() == span)?;
    let is_needed = |id: NodeId| {
        let around = tree.parent(id);
        let mut entries = around.into_iter().flat_map(|around| tree.entries(around));
        entries.any(|(key, value)| key == id || value == id && tree.is_merge_key(key))
    };
    if is_needed(alias) || tree.parent(alias).is_some_and(is_needed) {
        return None;
    }
    let quoted = if star.contains(['"', '\\']) {
        format!("'{}'", star.replace('\'', "''"))
    } else {
        format!("\"{star}\"")
    };
    let title = format!("Write {} in quotes", excerpt(star));
    let text = replaced(tree, span, &quoted);
    has_one_less(tree, &parse(&text)).then_some(Offer { title, text })
}

fn all_nodes(tree: &Tree) -> impl Iterator<Item = NodeId> {
    let roots = tree.documents().iter().filter_map(|document| document.root);
    roots.flat_map(|root| tree.below(root))
}

fn replaced(tree: &Tree, span: Range<usize>, new: &str) -> String {
    let mut text = tree.text().to_string();
    text.replace_range(span, new);
    text
}

/// True if both can be read, and the new text has one finding less.
fn has_one_less(before: &Tree, after: &Tree) -> bool {
    let can_be_read = before.problems().is_empty() && after.problems().is_empty();
    can_be_read && check(before).len() == check(after).len() + 1
}

fn without_character(tree: &Tree, finding: &Finding) -> Vec<Option<Offer>> {
    let rest = tree.text().get(finding.place.offset..).unwrap_or_default();
    let Some(letter) = rest.chars().next() else {
        return Vec::new();
    };
    let with = |new| with_other_character(tree, finding, letter, new);
    match letter {
        // a line break for some programs, so nobody can say what is meant
        '\u{85}' | '\u{2028}' | '\u{2029}' => Vec::new(),
        _ if !letter.is_whitespace() => vec![with("")],
        _ if tree.problems().is_empty() => vec![with(" ")],
        _ => vec![with(" "), with("")],
    }
}

/// Lint has one finding for the same character in a whole value, and leaves out those that belong there.
fn with_other_character(tree: &Tree, finding: &Finding, letter: char, new: &str) -> Option<Offer> {
    const MOST: usize = 20;
    let first = finding.place.offset;
    let is_inside = |id: &NodeId| !tree.node(*id).is_collection() && tree.node(*id).span.range().contains(&first);
    let mut end = match all_nodes(tree).find(is_inside) {
        Some(owner) => tree.node(owner).span.end as usize,
        None => first + tree.text().get(first..)?.split(['\n', '\r']).next()?.len(),
    };
    let mut text = tree.text().to_string();
    let (mut next, mut count) = (Some(first), 0);
    while let Some(at) = next.filter(|_| count < MOST) {
        text.replace_range(at..at + letter.len_utf8(), new);
        end -= letter.len_utf8() - new.len();
        count += 1;
        let is_same = |other: &Finding| {
            let at = other.place.offset;
            let is_letter = text.get(at..).is_some_and(|rest| rest.starts_with(letter));
            other.rule == Rule::InvisibleCharacter && is_letter && (first..end).contains(&at)
        };
        next = check(&parse(&text))
            .into_iter()
            .find(is_same)
            .map(|other| other.place.offset);
    }
    let after = parse(&text);
    let is_better = if tree.problems().is_empty() {
        has_one_less(tree, &after)
    } else {
        // the next mistake is further down, or there is none
        let is_behind = |place: Place| place.offset > first;
        after
            .problems()
            .first()
            .is_none_or(|problem| problem.place.is_some_and(is_behind))
    };
    let what = if new.is_empty() {
        "Delete"
    } else {
        "Write a normal space instead of"
    };
    let times = if count > 1 {
        format!(", {count} times")
    } else {
        String::new()
    };
    let more = lines_that_change(tree.text(), &text);
    let title = format!(
        "{what} the invisible character U+{:04X}{times}{more}",
        u32::from(letter)
    );
    is_better.then_some(Offer { title, text })
}

struct Value<'t> {
    document: usize,
    path: Path,
    node: NodeId,
    text: &'t str,
}

/// `None` for a key and for a value over several lines, which would become block text and not get quotes.
fn value_at<'t>(tree: &Tree<'t>, finding: &Finding) -> Option<Value<'t>> {
    let place = finding.place;
    let (document, path) = tree.locate_line(place.line, Some(place.column)).ok()?;
    let node = tree.find(document, &path).ok()?.value;
    let span = tree.node(node).span;
    let text = tree.raw(span);
    (span.start as usize == place.offset && !text.contains(['\r', '\n'])).then_some(Value {
        document,
        path,
        node,
        text,
    })
}

/// The whole text with a new value. `None` if more than this value would change.
fn with_value(tree: &Tree, value: &Value, new: &str, read_as: ReadAs) -> Option<String> {
    let options = SetOptions {
        read_as,
        ..SetOptions::default()
    };
    let mut editor = Editor::new(tree).ok()?;
    editor.set(value.document, &value.path, new, options).ok()?;
    let changed = editor.finish().ok()?;
    // such as the aliases that get the new value too
    let has_more = changed.notes.iter().any(|note| note.advice.is_none());
    (!has_more && changed.text != tree.text()).then_some(changed.text)
}

impl Offer {
    /// A `CodeAction` with one edit from the first to the last changed character.
    pub(super) fn action(&self, uri: &str, version: i64, old: &str, places: &Places) -> String {
        let (span, new) = difference(old, &self.text);
        let edit = format!(r#"{{"range":{},"newText":{}}}"#, places.range(span), string(new));
        let document = format!(r#"{{"uri":{},"version":{version}}}"#, string(uri));
        let changes = format!(r#"{{"textDocument":{document},"edits":[{edit}]}}"#);
        let title = string(&self.title);
        format!(r#"{{"title":{title},"kind":"quickfix","edit":{{"documentChanges":[{changes}]}}}}"#)
    }
}

/// The part of the old text that goes and the text that comes. Neither ends inside of a letter or of a line break.
fn difference<'n>(old: &str, new: &'n str) -> (Range<usize>, &'n str) {
    let is_edge = |text: &str, at: usize| {
        let around = text.as_bytes().get(at.saturating_sub(1)..=at).unwrap_or_default();
        text.is_char_boundary(at) && around != b"\r\n"
    };
    let same = |pair: &(u8, u8)| pair.0 == pair.1;
    let mut start = old.bytes().zip(new.bytes()).take_while(same).count();
    while !(is_edge(old, start) && is_edge(new, start)) {
        start -= 1;
    }
    let most = old.len().min(new.len()) - start;
    let mut end = old
        .bytes()
        .rev()
        .zip(new.bytes().rev())
        .take(most)
        .take_while(same)
        .count();
    while !(is_edge(old, old.len() - end) && is_edge(new, new.len() - end)) {
        end -= 1;
    }
    let come = new.get(start..new.len() - end).unwrap_or_default();
    (start..old.len() - end, come)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_different_is_replaced() {
        for (old, new, goes, comes) in [
            ("a: no\n", "a: \"no\"\n", "no", "\"no\""),
            ("a\n", "a\n", "", ""),
            ("a", "a\nb", "", "\nb"),
            ("", "x", "", "x"),
            ("aaa", "aa", "a", ""),
            ("x: \u{e4}\n", "x: \u{e5}\n", "\u{e4}", "\u{e5}"),
            ("x: \u{1f389}\n", "x: \u{1f38a}\n", "\u{1f389}", "\u{1f38a}"),
            ("a\r\nb\r\n", "a\r\n\r\nb\r\n", "", "\r\n"),
            ("a\r\n\r\nb", "a\r\nb", "\r\n", ""),
            ("a\r\nb", "ab", "\r\n", ""),
            ("a\nb", "a\r\nb", "\n", "\r\n"),
        ] {
            let (span, text) = difference(old, new);
            assert_eq!((old.get(span.clone()).unwrap(), text), (goes, comes), "{old:?} {new:?}");
            let mut changed = old.to_string();
            changed.replace_range(span, text);
            assert_eq!(changed, new);
        }
    }
}
