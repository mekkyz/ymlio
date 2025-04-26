//! What an editor can offer at a finding: possible repairs, and another form of a value.

use super::findings::Shown;
use std::ops::Range;
use ymlio_core::compare::{Data, compare};
use ymlio_core::json::string;
use ymlio_core::lint::{Finding, Rule, check, lint_all};
use ymlio_core::preview::Preview;
use ymlio_core::reader::Meaning;
use ymlio_core::text::{excerpt, line_start};
use ymlio_core::{
    Document, Editor, Kind, NodeId, Path, Place, ReadAs, Repair, SetOptions, Style, Tree, parse, same_value,
};

/// An editor can ask with a whole file selected.
const MOST_VALUES: usize = 10;

/// Each value takes some checks of the whole text, and all other questions wait for them.
const MOST_BYTES: usize = 2 << 20;

/// A new text for the whole file, which nobody has chosen yet.
#[derive(Clone)]
pub(super) struct Offer {
    title: String,
    text: String,
    solves: Solves,
}

/// Which findings of the line are gone with an offer.
#[derive(Clone, Copy)]
enum Solves {
    Rule(Rule),
    Place(Place),
}

/// The offers for the findings of one line. `repairs` keeps the ones of this text, because looking for them takes a moment.
pub(super) fn offers(
    text: &str,
    findings: &[&Finding],
    repairs: &mut Option<Vec<Offer>>,
    can_have_comments: bool,
) -> Vec<Offer> {
    let mut offers: Vec<Offer> = Vec::new();
    if findings.iter().any(|finding| finding.rule == Rule::Syntax) {
        offers.clone_from(repairs.get_or_insert_with(|| possible_repairs(text)));
    }
    let mut most = MOST_BYTES.checked_div(text.len()).unwrap_or(0).min(MOST_VALUES);
    // a line break for some programs, so they read all of it differently
    if text.contains(['\u{85}', '\u{2028}', '\u{2029}']) {
        most = 0;
    }
    let values = findings.iter().filter(|finding| finding.rule != Rule::Syntax);
    let values: Vec<_> = values.take(most).collect();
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
        let rules = findings.iter().filter(|_| can_have_comments);
        let mut rules: Vec<Rule> = rules.map(|finding| finding.rule).collect();
        rules.sort_unstable();
        rules.dedup();
        offers.extend(rules.into_iter().filter_map(|rule| allowed(&tree, findings, rule)));
    }
    offers
}

fn possible_repairs(text: &str) -> Vec<Offer> {
    let mut offers: Vec<Offer> = Vec::new();
    for repair in parse(text).repairs() {
        let title = title(&repair, text);
        if offers.iter().all(|known| known.title != title) {
            let text = repair.text;
            let solves = Solves::Rule(Rule::Syntax);
            offers.push(Offer { title, text, solves });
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
    let hunks = Preview::new(old, new, 0).hunks;
    let mut count = hunks
        .iter()
        .map(|hunk| hunk.old.len().max(hunk.new.len()))
        .sum::<usize>();
    let [old, new] = [old, new].map(|text| text.split_inclusive('\n'));
    if old.clone().count() == new.clone().count() {
        count = count.min(old.zip(new).filter(|(old, new)| old != new).count());
    }
    match count {
        0 | 1 => String::new(),
        _ => format!(" ({count} lines change)"),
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
    let text = with_value(tree, &value, value.text, ReadAs::Text)?;
    if finding.rule == Rule::TemplateBraces && !has_one_less(tree, &parse(&text)) {
        return None;
    }
    let more = lines_that_change(tree.text(), &text);
    let title = format!("Write {} in quotes{more}", excerpt(value.text));
    Some(Offer {
        title,
        text,
        solves: Solves::Place(finding.place),
    })
}

/// `no` as `false`, which all programs read alike.
fn as_switch(tree: &Tree, finding: &Finding) -> Option<Offer> {
    let value = value_at(tree, finding)?;
    let Meaning::Boolean(is_on) = tree.reading(value.node).yaml11 else {
        return None;
    };
    let text = with_value(tree, &value, &is_on.to_string(), ReadAs::Yaml)?;
    let more = lines_that_change(tree.text(), &text);
    let title = format!(
        "Write {is_on} instead of {} if it is a switch{more}",
        excerpt(value.text)
    );
    Some(Offer {
        title,
        text,
        solves: Solves::Place(finding.place),
    })
}

/// `None` if more than the value with the lost color would change.
fn color_in_quotes(tree: &Tree, finding: &Finding) -> Option<Offer> {
    let span = finding.place.offset..finding.end.offset;
    let color = tree.text().get(span.clone())?;
    // PyYAML refuses a tab behind quotes
    let rest = tree.text().get(span.end..)?.split(['\n', '\r']).next()?;
    let span = span.start..span.end + if rest.contains('\t') { rest.len() } else { 0 };
    let title = format!("Write \"{color}\" in quotes");
    let text = replaced(tree, span, &format!("\"{color}\""));
    let after = parse(&text);
    let report = compare(&Data::read(tree).ok()?, &Data::read(&after).ok()?);
    let is_one = report.is_complete && report.differences.len() == 1;
    is_one.then_some(Offer {
        title,
        text,
        solves: Solves::Place(finding.place),
    })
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
    has_one_less(tree, &parse(&text)).then_some(Offer {
        title,
        text,
        solves: Solves::Place(finding.place),
    })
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

/// True if both can be read, and the only change for lint is that one finding is gone.
fn has_one_less(before: &Tree, after: &Tree) -> bool {
    let can_be_read = before.problems().is_empty() && after.problems().is_empty();
    let (old, new) = (check(before), check(after));
    let count = |findings: &[Finding], rule| findings.iter().filter(|finding| finding.rule == rule).count();
    let is_new = |rule: Rule| count(&new, rule) > count(&old, rule);
    can_be_read && old.len() == new.len() + 1 && !Rule::ALL.into_iter().any(is_new)
}

/// False if something else gets another meaning, such as a # that is a comment without the character before it.
fn is_same_but_for(letter: char, before: &Tree, after: &Tree) -> bool {
    let cleaned = |text: &str| text.replace(letter, if letter.is_whitespace() { " " } else { "" });
    let shape = |tree: &Tree, id: NodeId| {
        let node = tree.node(id);
        let text = match node.kind {
            Kind::Scalar if node.style == Style::Plain => cleaned(&tree.value(id)).trim_matches(' ').to_string(),
            Kind::Scalar => cleaned(&tree.value(id)),
            Kind::Alias => cleaned(tree.alias(id)),
            Kind::Map | Kind::List => String::new(),
        };
        let (anchor, has_tag) = (tree.anchor(id).map(cleaned), node.tag.is_some());
        (node.kind, node.style, anchor, has_tag, text)
    };
    if after.is_template() && !before.is_template() {
        return false;
    }
    let (mut old, mut new) = (all_nodes(before), all_nodes(after));
    loop {
        match (old.next(), new.next()) {
            (None, None) => return true,
            (Some(old), Some(new)) if shape(before, old) == shape(after, new) => {}
            _ => return false,
        }
    }
}

/// The same check for a file with characters that none may have, with one in their place that a text can have.
fn is_same_when_allowed(letter: char, before: &Tree, after: &Tree) -> bool {
    const ALLOWED: char = '\u{200b}';
    let is_refused = |other: char| other == '\u{feff}' || other.is_control() && !matches!(other, '\n' | '\r' | '\t');
    let allowed = |other: char| if is_refused(other) { ALLOWED } else { other };
    let [old, new] = [before, after].map(|tree| tree.text().chars().map(allowed).collect::<String>());
    let (old, new) = (parse(&old), parse(&new));
    !old.problems().is_empty() || is_same_but_for(allowed(letter), &old, &new)
}

fn without_character(tree: &Tree, finding: &Finding) -> Vec<Option<Offer>> {
    let rest = tree.text().get(finding.place.offset..).unwrap_or_default();
    let Some(letter) = rest.chars().next() else {
        return Vec::new();
    };
    let with = |new| with_other_character(tree, finding, letter, new);
    match letter {
        _ if !letter.is_whitespace() => vec![with("")],
        _ if tree.problems().is_empty() => vec![with(" ")],
        _ => vec![with(" "), with("")],
    }
}

/// Lint has one finding for the same character in a whole value, and leaves out those that belong there.
fn with_other_character(tree: &Tree, finding: &Finding, letter: char, new: &str) -> Option<Offer> {
    let most = MOST_BYTES.checked_div(tree.text().len()).unwrap_or(0).clamp(1, 20);
    let first = finding.place.offset;
    let is_inside = |id: &NodeId| !tree.node(*id).is_collection() && tree.node(*id).span.range().contains(&first);
    let mut end = match all_nodes(tree).find(is_inside) {
        Some(owner) => tree.node(owner).span.end as usize,
        None => first + tree.text().get(first..)?.split(['\n', '\r']).next()?.len(),
    };
    let mut text = tree.text().to_string();
    let (mut next, mut count) = (Some(first), 0);
    while let Some(at) = next.filter(|_| count < most) {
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
        has_one_less(tree, &after) && is_same_but_for(letter, tree, &after)
    } else {
        // the next mistake is further down, or there is none
        let is_behind = |place: Place| place.offset > first;
        let is_further = after
            .problems()
            .first()
            .is_none_or(|problem| problem.place.is_some_and(is_behind));
        is_further && is_same_when_allowed(letter, tree, &after)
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
    is_better.then_some(Offer {
        title,
        text,
        solves: Solves::Place(finding.place),
    })
}

/// The line with a comment that allows all findings of a rule there. `None` if no comment can be at its end.
fn allowed(tree: &Tree, findings: &[&Finding], rule: Rule) -> Option<Offer> {
    let same = findings.iter().filter(|finding| finding.rule == rule);
    let count = same.clone().count();
    let at = same.clone().next().filter(|_| !rule.is_error())?.place.offset;
    let start = line_start(tree.text(), at);
    let line = tree.text().get(start..)?.split(['\n', '\r']).next()?;
    let line = line.trim_end_matches([' ', '\t']);
    let (span, comment) = match line.rfind('#').and_then(|mark| Some((mark, line.get(mark..)?))) {
        Some((mark, last)) if is_for_a_line(last) => (start + mark..start + line.len(), format!("{last}, {rule}")),
        _ => (
            start + line.len()..start + line.len(),
            format!("# ymlio: ignore {rule}"),
        ),
    };
    let space = if span.is_empty() { " " } else { "" };
    let text = replaced(tree, span, &format!("{space}{comment}"));
    let after = parse(&text);
    let (old, new) = (lint_all(tree.text().as_bytes(), &[]), lint_all(text.as_bytes(), &[]));
    let is_allowed = after.problems().is_empty() && new.findings.len() + count == old.findings.len();
    let what = if count > 1 { format!("all {count}") } else { "it".into() };
    let title = format!("Allow {what} on this line with {comment}");
    (is_allowed && has_same_data(tree, &after)).then_some(Offer {
        title,
        text,
        solves: Solves::Rule(rule),
    })
}

/// `# ymlio: ignore RULE`, where a comma and another rule can follow.
fn is_for_a_line(comment: &str) -> bool {
    let words = comment.trim_start_matches('#').trim_start().strip_prefix("ymlio:");
    let names = words.and_then(|words| words.trim_start().strip_prefix("ignore "));
    let first = names.and_then(|names| names.split([' ', ',']).find(|name| !name.is_empty()));
    first.is_some_and(|first| first.parse::<Rule>().is_ok())
}

fn has_same_data(before: &Tree, after: &Tree) -> bool {
    let (old, new) = (before.documents(), after.documents());
    let is_same = |(old, new): (&Document, &Document)| match (old.root, new.root) {
        (Some(old), Some(new)) => same_value(before, old, after, new).is_ok(),
        (old, new) => old.is_none() && new.is_none(),
    };
    old.len() == new.len() && old.iter().zip(new).all(is_same)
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
    pub(super) fn action(&self, version: i64, findings: &[&Finding], shown: &Shown) -> String {
        let (span, new) = difference(shown.text, &self.text);
        let edit = format!(r#"{{"range":{},"newText":{}}}"#, shown.places.range(span), string(new));
        let document = format!(r#"{{"uri":{},"version":{version}}}"#, string(shown.uri));
        let changes = format!(r#"{{"textDocument":{document},"edits":[{edit}]}}"#);
        let is_solved = |finding: &&&Finding| match self.solves {
            Solves::Rule(rule) => finding.rule == rule,
            Solves::Place(place) => finding.place == place,
        };
        let solved = findings.iter().filter(is_solved).take(MOST_VALUES);
        let solved: Vec<_> = solved.map(|finding| shown.one(finding)).collect();
        let (title, solved) = (string(&self.title), solved.join(","));
        format!(
            r#"{{"title":{title},"kind":"quickfix","diagnostics":[{solved}],"edit":{{"documentChanges":[{changes}]}}}}"#
        )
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
