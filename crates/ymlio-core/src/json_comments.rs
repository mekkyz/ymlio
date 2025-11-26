//! JSON with comments in a file that is read as YAML, because of its name or because it makes sense as YAML. There `//` is text, so a
//! new value can end up inside of a comment.

use crate::change::{Action, Change};
use crate::entries::Places;
use crate::parser::template::has_marks;
use crate::parser::{closed_comments, masked, parse, without_actions};
use crate::problem::{Problem, Result};
use crate::text::Span;
use crate::tree::Tree;
use crate::write::is_json;
use std::borrow::Cow;

const HINT: &str = "give the file the ending .json or .jsonc, take the comments out, or change the line in an editor";
const HINT_IN_TEMPLATE: &str = "take the comments out, or change the line in an editor";

/// Stops a change of such a file if it would hit a comment, or if the file would be no JSON any more.
pub(crate) fn check(before: &Tree, after: &str, changes: &[Change]) -> Result<()> {
    let text = before.text();
    if text == after || before.is_json() {
        return Ok(());
    }
    let is_template = has_marks(text);
    let readable = |text| match is_template {
        true => Cow::Owned(without_actions(text)),
        false => Cow::Borrowed(text),
    };
    let (old_text, new_text) = (readable(text), readable(after));
    let ranges = closed_comments(&old_text).filter(|found| !found.is_empty());
    let Some((plain, ranges)) = ranges.and_then(|found| Some((json_without(&old_text, &found)?, found))) else {
        return Ok(());
    };
    let texts = |text: &str, ranges: &[Span]| -> Vec<String> {
        let texts = ranges.iter().filter_map(|range| text.get(range.range()));
        texts.map(str::to_string).collect()
    };
    let old = texts(text, &ranges);
    // `None` if it is no JSON any more
    let new = closed_comments(&new_text).filter(|found| json_without(&new_text, found).is_some());
    let new = new.map(|found| texts(after, &found));
    // a deleted entry takes its comments along
    let is_deleted = changes.iter().all(|change| change.action == Action::Delete);
    let mut left = old.iter();
    let is_fine = |new: &Vec<String>| *new == old || is_deleted && new.iter().all(|new| left.any(|old| old == new));
    // YAML can take a comment for an item, and then the others have other numbers
    let plain = parse(&plain);
    let start = |tree: &Tree, change: &Change| {
        let found = tree.find(change.document, &change.path).ok()?;
        Some(tree.node(found.value).span.start)
    };
    let is_same_place = |change: &Change| start(before, change) == start(&plain, change);
    // only JSON knows which entry a comment goes with
    let is_moved = |change: &Change| matches!(change.action, Action::Sort | Action::Move(_));
    // for YAML, the value can end in a comment, and an entry behind it there would count without this value
    let switches_on = |change: &Change| {
        let found = before.find(change.document, &change.path).ok();
        let end = found.map(|found| before.node(found.value).span.end);
        let rest = end.and_then(|end| {
            let comment = ranges.iter().find(|comment| comment.start < end && end < comment.end)?;
            text.get(end as usize..comment.end as usize)
        });
        change.action == Action::Delete && rest.is_some_and(|rest| !rest.trim().is_empty())
    };
    let is_safe = |change: &Change| is_same_place(change) && !is_moved(change) && !switches_on(change);
    if new.as_ref().is_some_and(is_fine) && changes.iter().all(is_safe) {
        return Ok(());
    }
    let new = new.unwrap_or_default();
    let lost = old.iter().zip(&new).take_while(|(old, new)| old == new).count();
    let at = ranges.get(lost).or(ranges.first()).map_or(0, |range| range.start);
    let place = before.place(at);
    let message = "this is JSON with comments, but it is read as YAML, and the change would damage it";
    let hint = if is_template { HINT_IN_TEMPLATE } else { HINT };
    Err(Problem::new("json-comment", message, hint).at(place))
}

/// The text with blanks in place of the comments, if that is JSON.
fn json_without(text: &str, comments: &[Span]) -> Option<String> {
    let plain = masked(text, comments);
    let short: String = plain.split_whitespace().collect();
    let is_json = matches!(short.trim_start_matches('\u{FEFF}'), "{}" | "[]") || {
        let tree = parse(&plain);
        tree.check().is_ok() && is_json(&Places::new(&tree))
    };
    is_json.then(|| plain.into_owned())
}
