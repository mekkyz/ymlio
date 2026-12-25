//! What an editor can offer at a finding: possible repairs, and another form of a value.

use super::findings::Shown;
use super::keys;
use super::schemas::Schemas;
use crate::broken::{as_lint_reads, is_safe};
use confq_core::compare::{Data, compare};
use confq_core::json::string;
use confq_core::lint::{AnyRule, Finding, Rule, behind_mark, check, lint_all};
use confq_core::preview::Preview;
use confq_core::program::PROGRAM;
use confq_core::reader::Meaning;
use confq_core::schema;
use confq_core::text::{excerpt, line_start};
use confq_core::{
    Document, Editor, Json, Kind, NodeId, Note, Path, Place, ReadAs, Repair, SetOptions, Style, Tree, parse_as,
    same_value,
};
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

/// A whole file can be on one line.
const MOST_VALUES: usize = 10;

/// A larger text only gets repairs.
const MOST_BYTES: usize = 2 << 20;

/// How many bytes are read for the values of one line, because all other questions wait for that.
const MOST_WORK: usize = 4 * MOST_BYTES;

/// A new text for the whole file, which nobody has chosen yet.
#[derive(Clone)]
pub(super) struct Offer {
    title: String,
    text: String,
    solves: Solves,
    /// The same text with words that a person replaces, for an editor that can jump to them.
    places: Option<(String, Vec<String>)>,
}

/// Which findings of the line are gone with an offer.
#[derive(Clone, Copy)]
enum Solves {
    Rule(&'static str),
    Place(Place),
    /// Only the finding of this rule at the place.
    One(Place, &'static str),
}

/// A finding of lint or of validate.
#[derive(Clone, Copy)]
pub(super) enum Found<'f> {
    Lint(&'f Finding),
    Schema(&'f Finding<schema::Rule>),
}

impl Found<'_> {
    fn place(self) -> Place {
        match self {
            Found::Lint(finding) => finding.place,
            Found::Schema(finding) => finding.place,
        }
    }

    fn end(self) -> Place {
        match self {
            Found::Lint(finding) => finding.end,
            Found::Schema(finding) => finding.end,
        }
    }

    /// No rule of lint has the name of one of validate.
    fn rule(self) -> &'static str {
        match self {
            Found::Lint(finding) => finding.rule.name(),
            Found::Schema(finding) => finding.rule.name(),
        }
    }

    fn is(self, rule: Rule) -> bool {
        matches!(self, Found::Lint(finding) if finding.rule == rule)
    }

    fn shown(self, shown: &Shown) -> String {
        match self {
            Found::Lint(finding) => shown.one(finding),
            Found::Schema(finding) => shown.one(finding),
        }
    }
}

/// The findings of a line that get offers of their own, the closest one to the cursor first.
pub(super) fn closest<'f>(text: &str, findings: &[Found<'f>], cursor: usize) -> Vec<Found<'f>> {
    // a line break for some programs, so they read all of it differently
    if text.contains(['\u{85}', '\u{2028}', '\u{2029}']) || text.len() > MOST_BYTES {
        return Vec::new();
    }
    let distance = |finding: &Found| {
        let (start, end) = (finding.place().offset, finding.end().offset);
        start.saturating_sub(cursor).max(cursor.saturating_sub(end))
    };
    let values = findings.iter().filter(|finding| !finding.is(Rule::Syntax));
    let mut values: Vec<Found> = values.copied().collect();
    values.sort_by_key(distance);
    values.truncate(MOST_VALUES);
    let mut work = MOST_WORK;
    values.retain(|finding| {
        let is_character = finding.is(Rule::InvisibleCharacter);
        let needed = if is_character { most_characters(text) } else { 4 } * text.len();
        let fits = needed <= work;
        work -= needed.min(work);
        fits
    });
    values
}

/// How many of the same character are replaced in one value.
fn most_characters(text: &str) -> usize {
    MOST_BYTES.checked_div(text.len()).unwrap_or(0).clamp(1, 20)
}

/// The offers of one text that were found already, in the form for the editor.
#[derive(Default)]
pub(super) struct Kept {
    repairs: Option<Vec<Offer>>,
    line: usize,
    /// For each finding of the line, by its offset and its rule.
    values: BTreeMap<(usize, &'static str), Vec<String>>,
    comments: Option<Vec<String>>,
}

impl Kept {
    /// The offers for the findings of a line. An editor asks again at every move of the cursor.
    pub(super) fn offers(
        &mut self,
        (line, version): (usize, i64),
        findings: &[Found],
        closest: &[Found],
        (shown, schemas): (&Shown, &Schemas),
    ) -> Vec<String> {
        let (text, json) = (shown.text, shown.language.json());
        let action = |offer: &Offer| offer.action(version, findings, shown);
        if self.line != line {
            self.line = line;
            self.values.clear();
            self.comments = None;
        }
        let mut offers: Vec<String> = Vec::new();
        if findings.iter().any(|finding| finding.is(Rule::Syntax)) {
            let repairs = self.repairs.get_or_insert_with(|| possible_repairs(text, json));
            offers.extend(repairs.iter().map(action));
        }
        if closest.is_empty() {
            return offers;
        }
        let mut tree = None;
        for finding in closest {
            let known = self
                .values
                .entry((finding.place().offset, finding.rule()))
                .or_insert_with(|| {
                    let tree = tree.get_or_insert_with(|| parse_as(text, json));
                    let mut found = match finding {
                        Found::Lint(finding) => for_value(tree, finding),
                        Found::Schema(finding) => {
                            let compare = |text: &str| schemas.check(shown.uri, text, json).findings;
                            let offer = with_name(tree, finding, &compare);
                            let offer = offer.or_else(|| keys::offer(tree, finding, &compare));
                            let solves = Solves::One(finding.place, finding.rule.name());
                            offer.map(|offer| Offer { solves, ..offer }).into_iter().collect()
                        }
                    };
                    if findings.len() > 1 {
                        let column = format!(" (column {})", finding.place().column);
                        found.iter_mut().for_each(|offer| offer.title += &column);
                    }
                    found.iter().map(action).collect()
                });
            offers.extend(known.iter().cloned());
        }
        let comments = self.comments.get_or_insert_with(|| {
            let tree = tree.get_or_insert_with(|| parse_as(text, json));
            let found = if takes_comments(tree) {
                comments(tree, findings, (shown.uri, schemas))
            } else {
                Vec::new()
            };
            found.iter().map(action).collect()
        });
        offers.extend(comments.iter().cloned());
        offers
    }
}

/// A comment for each rule that has a finding on the line.
fn comments(tree: &Tree, findings: &[Found], (uri, schemas): (&str, &Schemas)) -> Vec<Offer> {
    let most = MOST_WORK.checked_div(2 * tree.text().len()).unwrap_or(0);
    let (mut of_lint, mut of_validate) = (Vec::new(), Vec::new());
    for finding in findings {
        match finding {
            Found::Lint(finding) => of_lint.push(*finding),
            Found::Schema(finding) => of_validate.push(*finding),
        }
    }
    of_lint.retain(|finding| !finding.rule.is_error());
    let lint = |text: &str| lint_all(text.as_bytes(), tree.json(), &[]).findings;
    let compare = |text: &str| schemas.check(uri, text, tree.json()).findings;
    let mut offers = allowed_rules(tree, of_lint, &lint, most);
    let rest = most.saturating_sub(offers.len());
    offers.extend(allowed_rules(tree, of_validate, &compare, rest));
    offers
}

/// `check` gives the findings of another text.
fn allowed_rules<Rule: AnyRule + Ord>(
    tree: &Tree,
    findings: Vec<&Finding<Rule>>,
    check: &dyn Fn(&str) -> Vec<Finding<Rule>>,
    most: usize,
) -> Vec<Offer> {
    let mut rules: Vec<Rule> = findings.iter().map(|finding| finding.rule).collect();
    rules.sort_unstable();
    rules.dedup();
    if rules.is_empty() {
        return Vec::new();
    }
    let old = check(tree.text());
    let rules = rules.into_iter().take(most);
    rules
        .filter_map(|rule| allowed(tree, &old, &findings, rule, check))
        .collect()
}

/// The name that was probably meant, in place of the one with a mistake.
fn with_name(
    tree: &Tree,
    finding: &Finding<schema::Rule>,
    compare: &dyn Fn(&str) -> Vec<Finding<schema::Rule>>,
) -> Option<Offer> {
    let meant = finding.meant()?;
    let place = finding.place;
    let is_there = |finding: &Finding<schema::Rule>, place: Place| {
        (finding.place.line, finding.place.column) == (place.line, place.column)
    };
    let is_right = |text: &String| {
        let is_same = |other: &Finding<schema::Rule>| other.rule == finding.rule && is_there(other, place);
        tree.read_again(text).problems().is_empty() && !compare(text).iter().any(is_same)
    };
    let mut keys = all_nodes(tree).flat_map(|id| tree.entries(id)).map(|(key, _)| key);
    let (title, texts) = match keys.find(|key| tree.node(*key).span.start as usize == place.offset) {
        Some(key) => {
            let mut editor = Editor::new(tree).ok()?;
            editor
                .rename_on_line(place.line, Some(place.column), &meant.text)
                .ok()?;
            let old = shown_name(&tree.value(key));
            let title = format!("Write {} instead of {old}", shown_name(&meant.name));
            (title, vec![editor.finish().ok()?.text])
        }
        None => {
            let value = value_at(tree, finding)?;
            let forms = [ReadAs::Text, ReadAs::Yaml].into_iter();
            let texts = forms.filter_map(|form| with_value(tree, &value, &meant.text, form));
            (format!("Write {} here", shown_name(&meant.name)), texts.collect())
        }
    };
    let text = texts.into_iter().find(is_right)?;
    let more = lines_that_change(tree.text(), &text);
    Some(Offer::at(place, title + &more, text))
}

pub(super) fn shown_name(name: &str) -> String {
    let is_word = !name.is_empty() && !name.contains(|letter: char| letter.is_whitespace() || letter == '"');
    if is_word { name.to_string() } else { excerpt(name) }
}

fn possible_repairs(text: &str, json: Json) -> Vec<Offer> {
    let tree = as_lint_reads(text, json);
    let mut offers: Vec<Offer> = Vec::new();
    for repair in tree.repairs() {
        if !is_safe(&tree, &repair, json) {
            continue;
        }
        let title = title(&repair, text);
        if offers.iter().all(|known| known.title != title) {
            let text = repair.text;
            let solves = Solves::Rule(Rule::Syntax.name());
            offers.push(Offer {
                title,
                text,
                solves,
                places: None,
            });
        }
    }
    offers
}

/// Such as `Possible repair, line 4: write " at the end of the value`. The line can be another one than the one of the finding.
fn title(repair: &Repair, text: &str) -> String {
    let step = |cause: &confq_core::Problem| {
        let line = cause.place.map_or(1, |place| place.line);
        format!("line {line}: {}", cause.hint)
    };
    let steps: Vec<_> = repair.causes.iter().map(step).collect();
    let more = lines_that_change(text, &repair.text);
    format!("Possible repair, {}{more}", steps.join(", then "))
}

/// An editor shows only the title, and nobody would expect the other lines.
pub(super) fn lines_that_change(old: &str, new: &str) -> String {
    let hunks = Preview::new(old, new, 0).hunks;
    let mut count = hunks
        .iter()
        .map(|hunk| hunk.old.len().max(hunk.new.len()))
        .sum::<usize>();
    let [old, new] = [old, new].map(|text| text.split('\n'));
    if old.clone().count() == new.clone().count() {
        count = count.min(old.zip(new).filter(|(old, new)| old != new).count());
    }
    match count {
        0 | 1 => String::new(),
        _ => format!(" ({count} lines change)"),
    }
}

fn for_value(tree: &Tree, finding: &Finding) -> Vec<Offer> {
    if tree.json().is_named() && !tree.is_json() {
        return Vec::new();
    }
    let offers = match finding.rule {
        Rule::BooleanWord => vec![in_quotes(tree, finding), as_switch(tree, finding)],
        Rule::LostZero | Rule::LeadingZero | Rule::Base60 | Rule::NumberOrText | Rule::RoundedNumber => {
            vec![in_quotes(tree, finding)]
        }
        Rule::TemplateBraces => vec![braces_in_quotes(tree, finding)],
        Rule::LostColor => vec![color_in_quotes(tree, finding)],
        Rule::UnknownAlias => vec![star_in_quotes(tree, finding)],
        Rule::InvisibleCharacter => without_character(tree, finding),
        Rule::ExtraComma => vec![without_comma(tree, finding)],
        Rule::DuplicateKey | Rule::ListInText | Rule::CommentInJson | Rule::Syntax => Vec::new(),
    };
    offers.into_iter().flatten().collect()
}

/// The quotes of `set` would take the place of a tag and an anchor too.
fn braces_in_quotes(tree: &Tree, finding: &Finding) -> Option<Offer> {
    let value = value_at(tree, finding)?;
    if all_nodes(tree).any(|id| tree.anchors().target(id) == Some(value.node)) {
        return None;
    }
    let text = replaced(tree, tree.node(value.node).span.range(), &quoted(value.text));
    has_one_less(tree, &tree.read_again(&text), finding)
        .then(|| Offer::at(finding.place, "Write the value in quotes", text))
}

/// A word such as `no` or a version is what the finding is about. Any other value could be a password.
fn named(rule: Rule, value: &str) -> String {
    match rule {
        Rule::BooleanWord | Rule::LostZero | Rule::Base60 => excerpt(value),
        _ => "the value".into(),
    }
}

fn quoted(text: &str) -> String {
    if text.contains(['"', '\\']) {
        format!("'{}'", text.replace('\'', "''"))
    } else {
        format!("\"{text}\"")
    }
}

fn in_quotes(tree: &Tree, finding: &Finding) -> Option<Offer> {
    let value = value_at(tree, finding)?;
    let text = with_value(tree, &value, value.text, ReadAs::Text)?;
    let more = lines_that_change(tree.text(), &text);
    let title = format!("Write {} in quotes{more}", named(finding.rule, value.text));
    Some(Offer::at(finding.place, title, text))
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
        named(finding.rule, value.text)
    );
    Some(Offer::at(finding.place, title, text))
}

/// `None` if more than the value with the lost color would change.
fn color_in_quotes(tree: &Tree, finding: &Finding) -> Option<Offer> {
    let span = finding.place.offset..finding.end.offset;
    let color = tree.text().get(span.clone())?;
    // PyYAML refuses a tab behind quotes
    let rest = tree.text().get(span.end..)?.split(['\n', '\r']).next()?;
    let span = span.start..span.end + if rest.contains('\t') { rest.len() } else { 0 };
    let title = "Write the color in quotes".to_string();
    let text = replaced(tree, span, &format!("\"{color}\""));
    let after = tree.read_again(&text);
    let report = compare(&Data::read(tree).ok()?, &Data::read(&after).ok()?);
    let is_one = report.is_complete && report.differences.len() == 1;
    is_one.then_some(Offer::at(finding.place, title, text))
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
    let title = "Write the value in quotes".to_string();
    let text = replaced(tree, span, &quoted(star));
    has_one_less(tree, &tree.read_again(&text), finding).then_some(Offer::at(finding.place, title, text))
}

fn without_comma(tree: &Tree, finding: &Finding) -> Option<Offer> {
    let text = replaced(tree, finding.place.offset..finding.end.offset, "");
    let after = tree.read_again(&text);
    (has_one_less(tree, &after, finding) && has_same_data(tree, &after))
        .then(|| Offer::at(finding.place, "Delete the comma behind the last entry", text))
}

pub(super) fn all_nodes(tree: &Tree) -> impl Iterator<Item = NodeId> {
    let roots = tree.documents().iter().filter_map(|document| document.root);
    roots.flat_map(|root| tree.below(root))
}

fn replaced(tree: &Tree, span: Range<usize>, new: &str) -> String {
    let mut text = tree.text().to_string();
    text.replace_range(span, new);
    text
}

/// True if both can be read, and the only change for lint is that this finding is gone.
fn has_one_less(before: &Tree, after: &Tree, finding: &Finding) -> bool {
    let line = finding.place.line;
    let count = |tree: &Tree| tree.text().matches('\n').count();
    // the change can join this line with the one above
    let joined = count(before).saturating_sub(count(after));
    let findings = |tree: &Tree, line: usize| {
        let findings = check(tree).into_iter().map(|other| {
            let is_below = other.place.line > line;
            let place = if is_below {
                count(tree) + 1 - other.place.line
            } else {
                other.place.line
            };
            (other.rule, is_below, place)
        });
        let mut findings: Vec<_> = findings.collect();
        findings.sort_unstable();
        findings
    };
    let (mut old, new) = (findings(before, line), findings(after, line - joined));
    let gone = old.iter().position(|other| *other == (finding.rule, false, line));
    gone.is_some_and(|gone| {
        old.remove(gone);
        before.problems().is_empty() && after.problems().is_empty() && old == new
    })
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
    let (old, new): (Vec<NodeId>, Vec<NodeId>) = (all_nodes(before).collect(), all_nodes(after).collect());
    let pairs = || old.iter().copied().zip(new.iter().copied());
    // an alias may not lead to another anchor
    let same: HashMap<NodeId, NodeId> = pairs().collect();
    let leads_to = |tree: &Tree, id| tree.anchors().target(id);
    let is_same = |(old, new): (NodeId, NodeId)| {
        let target = leads_to(before, old).and_then(|target| same.get(&target).copied());
        shape(before, old) == shape(after, new) && target == leads_to(after, new)
    };
    old.len() == new.len() && after.is_template() == before.is_template() && pairs().all(is_same)
}

/// The same check for a file that cannot be read before. A character that none may have becomes one that a text can have.
fn is_same_when_allowed(letter: char, (line, is_at_mark): (usize, bool), before: &Tree, after: &Tree) -> bool {
    const ALLOWED: char = '\u{200b}';
    let is_refused = |other: char| other == '\u{feff}' || other.is_control() && !matches!(other, '\n' | '\r' | '\t');
    let allowed = |other: char| if is_refused(other) { ALLOWED } else { other };
    let [old, new] = [before, after].map(|tree| tree.text().chars().map(allowed).collect::<String>());
    let mistake = |text: &str| {
        Some(
            before
                .read_again(text)
                .problems()
                .first()?
                .place
                .map_or(1, |place| place.line),
        )
    };
    match (mistake(&old), mistake(&new)) {
        // this line has another mistake, so nothing can be compared, but a # may not start a comment
        (Some(old), _) if old <= line => !is_at_mark,
        (old, new) if old != new => false,
        // the other mistake is further down
        (mistake, _) => {
            let ends = mistake.map_or([usize::MAX; 2], |mistake| [mistake - 1, line]);
            let parts =
                ends.map(|end| [&old, &new].map(|text| text.split_inclusive('\n').take(end).collect::<String>()));
            let can_be_read = |[old, _]: &&[String; 2]| before.read_again(old).problems().is_empty();
            let part = parts.iter().find(can_be_read);
            part.is_some_and(|[old, new]| {
                is_same_but_for(allowed(letter), &before.read_again(old), &before.read_again(new))
            })
        }
    }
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
    let most = most_characters(tree.text());
    let first = finding.place.offset;
    let is_inside = |id: &NodeId| !tree.node(*id).is_collection() && tree.node(*id).span.range().contains(&first);
    let mut end = match all_nodes(tree).find(is_inside) {
        Some(owner) => tree.node(owner).span.end as usize,
        None => first + tree.text().get(first..)?.split(['\n', '\r']).next()?.len(),
    };
    let mut text = tree.text().to_string();
    let (mut next, mut count, mut is_at_mark) = (Some(first), 0, false);
    while let Some(at) = next.filter(|_| count < most) {
        text.replace_range(at..at + letter.len_utf8(), new);
        is_at_mark |= text.get(at + new.len()..).is_some_and(|rest| rest.starts_with('#'));
        end -= letter.len_utf8() - new.len();
        count += 1;
        let is_same = |other: &Finding| {
            let at = other.place.offset;
            let is_letter = text.get(at..).is_some_and(|rest| rest.starts_with(letter));
            other.rule == Rule::InvisibleCharacter && is_letter && (first..end).contains(&at)
        };
        next = check(&tree.read_again(&text))
            .into_iter()
            .find(is_same)
            .map(|other| other.place.offset);
    }
    let after = tree.read_again(&text);
    let is_better = if tree.problems().is_empty() {
        has_one_less(tree, &after, finding) && is_same_but_for(letter, tree, &after)
    } else {
        // the next mistake is further down, or there is none
        let is_behind = |place: Place| place.offset >= first + new.len();
        let is_further = after
            .problems()
            .first()
            .is_none_or(|problem| problem.place.is_some_and(is_behind));
        is_further && is_same_when_allowed(letter, (finding.place.line, is_at_mark), tree, &after)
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
    is_better.then_some(Offer::at(finding.place, title, text))
}

/// The text with a comment that allows all findings of a rule on a line, or in a value over several lines. `None` if no comment
/// can be there.
fn allowed<Rule: AnyRule>(
    tree: &Tree,
    old: &[Finding<Rule>],
    findings: &[&Finding<Rule>],
    rule: Rule,
    check: &dyn Fn(&str) -> Vec<Finding<Rule>>,
) -> Option<Offer> {
    let first = findings.iter().find(|finding| finding.rule == rule)?.place;
    let value = value_over_lines(tree, first.offset);
    let lines = value.map_or(first.line..=first.line, |value| {
        let span = tree.node(value).span;
        tree.line(span.start)..=tree.line(span.end - 1)
    });
    let is_block = |value| matches!(tree.node(value).style, Style::Literal | Style::Folded);
    // the first line of any other value would end with the comment
    let is_above = value.is_some_and(|value| !is_block(value));
    let at = value.map_or(first.offset, |value| tree.node(value).span.start as usize);
    let (text, comment) = if is_above {
        with_comment_above(tree, at, rule)?
    } else {
        with_comment_behind(tree, at, rule)?
    };
    let after = tree.read_again(&text);
    // the comment moves all offsets behind it, and a new one all lines
    let place = |finding: &Finding<Rule>, more: usize| (finding.rule, finding.place.line + more, finding.place.column);
    let is_meant = |finding: &&Finding<Rule>| finding.rule == rule && lines.contains(&finding.place.line);
    let more = |finding: &Finding<Rule>| usize::from(is_above && finding.place.line >= *lines.start());
    let others = old.iter().filter(|finding| !is_meant(finding));
    let others = others.map(|finding| place(finding, more(finding)));
    let is_allowed = after.problems().is_empty() && check(&text).iter().map(|finding| place(finding, 0)).eq(others);
    let what = match old.iter().filter(is_meant).count() {
        0 | 1 => "it".into(),
        count => format!("all {count}"),
    };
    let title = match value {
        None => format!("Allow {what} on this line with {comment}"),
        Some(_) if is_above => format!("Allow {what} in this text with {comment} above it"),
        Some(_) => format!("Allow {what} in this text with {comment}"),
    };
    (is_allowed && has_same_data(tree, &after)).then_some(Offer {
        title,
        text,
        solves: Solves::Rule(rule.name()),
        places: None,
    })
}

/// The value at this place if it goes over several lines.
fn value_over_lines(tree: &Tree, at: usize) -> Option<NodeId> {
    let is_there = |id: &NodeId| !tree.node(*id).is_collection() && tree.node(*id).span.range().contains(&at);
    let value = all_nodes(tree).find(is_there)?;
    let text = tree.raw(tree.node(value).span);
    text.trim_end_matches(['\n', '\r']).contains('\n').then_some(value)
}

fn mark_of_comments(tree: &Tree) -> &'static str {
    if tree.is_json() { "//" } else { "#" }
}

/// At the end of the line, or behind the rules in a comment that is there already.
fn with_comment_behind<Rule: AnyRule>(tree: &Tree, at: usize, rule: Rule) -> Option<(String, String)> {
    let start = line_start(tree.text(), at);
    let line = tree.text().get(start..)?.split(['\n', '\r']).next()?;
    let line = line.trim_end_matches([' ', '\t']);
    let mark = mark_of_comments(tree);
    let (span, comment) = match line.rfind(mark).and_then(|at| Some((at, line.get(at..)?))) {
        Some((at, last)) if is_for_a_line(last) => (start + at..start + line.len(), format!("{last}, {rule}")),
        _ => (
            start + line.len()..start + line.len(),
            format!("{mark} {PROGRAM}: ignore {rule}"),
        ),
    };
    let space = if span.is_empty() { " " } else { "" };
    Some((replaced(tree, span, &format!("{space}{comment}")), comment))
}

/// On a line of its own, with the same spaces in front.
fn with_comment_above<Rule: AnyRule>(tree: &Tree, at: usize, rule: Rule) -> Option<(String, String)> {
    let start = line_start(tree.text(), at);
    let line = tree.text().get(start..)?;
    let spaces = line.get(..line.len() - line.trim_start_matches(' ').len())?;
    let end = if tree.text().contains("\r\n") { "\r\n" } else { "\n" };
    let comment = format!("{} {PROGRAM}: ignore {rule}", mark_of_comments(tree));
    let text = replaced(tree, start..start, &format!("{spaces}{comment}{end}"));
    Some((text, comment))
}

/// `# confq: ignore RULE`, where a comma and another rule can follow.
fn is_for_a_line(comment: &str) -> bool {
    let words = behind_mark(comment.trim_start_matches(['#', '/']));
    let names = words.and_then(|words| words.trim_start().strip_prefix("ignore "));
    let first = names.and_then(|names| names.split([' ', ',']).find(|name| !name.is_empty()));
    first.is_some_and(|first| first.parse::<Rule>().is_ok() || first.parse::<schema::Rule>().is_ok())
}

/// No comment belongs in plain JSON. A `.json` file with a comment is read by a program that takes them.
fn takes_comments(tree: &Tree) -> bool {
    match tree.json() {
        Json::Never | Json::WithComments | Json::Json5 => true,
        Json::Expected => tree.comments().next().is_some(),
        Json::IfClear | Json::Plain | Json::Lines => false,
    }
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
fn value_at<'t, Rule>(tree: &Tree<'t>, finding: &Finding<Rule>) -> Option<Value<'t>> {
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
    // in a template, only one of the two parsers can check the change, and a note says so
    let about_proof = changed.proof.note().filter(|_| tree.is_template());
    // such as the aliases that get the new value too
    let has_more = |note: &Note| note.advice.is_none() && Some(note) != about_proof.as_ref();
    let has_more = changed.notes.iter().any(has_more);
    (!has_more && changed.text != tree.text()).then_some(changed.text)
}

impl Offer {
    /// Solves the finding at a place.
    pub(super) fn at(place: Place, title: impl Into<String>, text: String) -> Offer {
        Offer {
            title: title.into(),
            text,
            solves: Solves::Place(place),
            places: None,
        }
    }

    /// `text` has a word at each place that is still empty.
    pub(super) fn with_places(self, text: String, words: Vec<String>) -> Offer {
        Offer {
            places: (!words.is_empty()).then_some((text, words)),
            ..self
        }
    }

    /// A `CodeAction`.
    pub(super) fn action(&self, version: i64, findings: &[Found], shown: &Shown) -> String {
        let places = self.places.as_ref().filter(|_| shown.abilities.fills_in);
        let edit = match places {
            Some((text, words)) => edit_with_places(shown, version, text, words),
            None => workspace_edit(shown, version, &self.text),
        };
        let is_solved = |finding: &&Found| match self.solves {
            Solves::Rule(rule) => finding.rule() == rule,
            Solves::Place(place) => finding.place() == place,
            Solves::One(place, rule) => finding.place() == place && finding.rule() == rule,
        };
        let solved = findings.iter().filter(is_solved).take(MOST_VALUES);
        let solved: Vec<_> = solved.map(|finding| finding.shown(shown)).collect();
        let (title, solved) = (string(&self.title), solved.join(","));
        format!(r#"{{"title":{title},"kind":"quickfix","diagnostics":[{solved}],"edit":{edit}}}"#)
    }
}

/// A `WorkspaceEdit` with one edit from the first to the last changed character.
pub(super) fn workspace_edit(shown: &Shown, version: i64, new: &str) -> String {
    let (span, new) = difference(shown.text, new);
    let edit = format!(r#"{{"range":{},"newText":{}}}"#, shown.places.range(span), string(new));
    document_change(shown, version, &edit)
}

/// The same with a `SnippetTextEdit`, where `$1` is the first place to fill in.
fn edit_with_places(shown: &Shown, version: i64, new: &str, words: &[String]) -> String {
    let (span, new) = difference(shown.text, new);
    let mut snippet = new.replace('\\', r"\\").replace('$', r"\$").replace('}', r"\}");
    for (number, word) in (1..).zip(words) {
        snippet = snippet.replace(word.as_str(), &format!("${number}"));
    }
    let snippet = format!(r#"{{"kind":"snippet","value":{}}}"#, string(&snippet));
    let edit = format!(r#"{{"range":{},"snippet":{snippet}}}"#, shown.places.range(span));
    document_change(shown, version, &edit)
}

fn document_change(shown: &Shown, version: i64, edit: &str) -> String {
    let document = format!(r#"{{"uri":{},"version":{version}}}"#, string(shown.uri));
    format!(r#"{{"documentChanges":[{{"textDocument":{document},"edits":[{edit}]}}]}}"#)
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
