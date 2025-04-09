//! What an editor can offer at a finding: possible repairs, and quotes around a word.

use super::message::Places;
use std::ops::Range;
use ymlio_core::json::string;
use ymlio_core::lint::{Finding, Rule};
use ymlio_core::preview::Preview;
use ymlio_core::text::excerpt;
use ymlio_core::{Editor, ReadAs, Repair, SetOptions, Tree, parse};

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
    let words = findings.iter().filter(|finding| is_about_a_word(finding.rule));
    let words: Vec<_> = words.take(MOST_VALUES).collect();
    if !words.is_empty() {
        let tree = parse(text);
        let quoted = words.iter().filter_map(|finding| {
            let mut offer = in_quotes(&tree, finding)?;
            if findings.len() > 1 {
                offer.title += &format!(" (column {})", finding.place.column);
            }
            Some(offer)
        });
        offers.extend(quoted);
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
    let preview = Preview::new(text, &repair.text, 0);
    let more = match preview.changed + preview.added + preview.removed {
        0 | 1 => String::new(),
        // an editor shows only the title, and nobody would expect the other lines
        count => format!(" ({count} lines change)"),
    };
    format!("Possible repair, {}{more}", steps.join(", then "))
}

/// True if the value can be meant as a text.
fn is_about_a_word(rule: Rule) -> bool {
    match rule {
        Rule::BooleanWord
        | Rule::LostZero
        | Rule::LeadingZero
        | Rule::Base60
        | Rule::NumberOrText
        | Rule::RoundedNumber
        | Rule::TemplateBraces => true,
        Rule::LostColor | Rule::DuplicateKey | Rule::UnknownAlias | Rule::InvisibleCharacter | Rule::Syntax => false,
    }
}

/// `None` for a key, for a value over several lines, and if more than this value would change.
fn in_quotes(tree: &Tree, finding: &Finding) -> Option<Offer> {
    let place = finding.place;
    let (document, path) = tree.locate_line(place.line, Some(place.column)).ok()?;
    let span = tree.node(tree.find(document, &path).ok()?.value).span;
    if span.start as usize != place.offset {
        return None;
    }
    // several lines would become block text and not get quotes
    let value = tree
        .text()
        .get(span.range())
        .filter(|value| !value.contains(['\r', '\n']))?;
    let options = SetOptions {
        read_as: ReadAs::Text,
        ..SetOptions::default()
    };
    let mut editor = Editor::new(tree).ok()?;
    editor.set(document, &path, value, options).ok()?;
    let changed = editor.finish().ok()?;
    // such as the aliases that get the new value too
    let has_more = changed.notes.iter().any(|note| note.advice.is_none());
    (!has_more && changed.text != tree.text()).then(|| Offer {
        title: format!("Write {} in quotes", excerpt(value)),
        text: changed.text,
    })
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
