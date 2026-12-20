//! What came from which file, as a list for people.

use std::fmt::Write as _;
use ymlio_core::compare::What;
use ymlio_core::three_way::{Merged, MergedChange, Origin, Side, Way};

/// So many changes are shown for each origin.
const MOST_SHOWN: usize = 200;

/// The list with a headline for each origin. The names are those of the two files.
pub(super) fn show(merged: &Merged, ours: &str, theirs: &str) -> String {
    let name = |side: Side| match side {
        Side::Ours => ours,
        Side::Theirs => theirs,
    };
    if let Way::OneSide(side) = merged.way {
        let other = name(side.other());
        return format!("only {} has changes, {other} is as the base\n", name(side));
    }
    let Some(changes) = merged.changes() else {
        return match merged.conflicts() {
            0 => "the changes of both files are in the result\n".into(),
            1 => format!("{ours} and {theirs} changed the same lines at one place\n"),
            number => format!("{ours} and {theirs} changed the same lines at {number} places\n"),
        };
    };
    let mut text = String::new();
    let sections = [
        (Origin::One(Side::Theirs), format!("new from {theirs}")),
        (Origin::One(Side::Ours), format!("kept from {ours}")),
        (Origin::Both, "the same change in both".to_string()),
        (Origin::Undecided, "changed in both, you decide".to_string()),
    ];
    for (origin, headline) in sections {
        let found: Vec<_> = changes.list.iter().filter(|change| change.origin == origin).collect();
        if found.is_empty() {
            continue;
        }
        // writing into a String cannot fail
        let _ = writeln!(text, "{headline}");
        for change in found.iter().take(MOST_SHOWN) {
            let _ = writeln!(text, "  {}", line(change, ours, theirs));
        }
        if let Some(more @ 1..) = found.len().checked_sub(MOST_SHOWN) {
            let _ = writeln!(text, "  and {more} more");
        }
    }
    if text.is_empty() {
        text.push_str("only comments or the layout were changed\n");
    } else if !changes.is_complete {
        text.push_str("there are more changes than this list has\n");
    }
    text
}

fn line(change: &MergedChange, ours: &str, theirs: &str) -> String {
    let path = &change.path;
    if change.origin == Origin::Undecided {
        let value = |what: &Option<What>| match what {
            Some(What::Changed { new, .. } | What::Added(new)) => new.text.clone(),
            Some(What::Removed(_)) => "removed".into(),
            Some(What::Moved { .. }) => "moved".into(),
            None => "changed in another way".into(),
        };
        let (our_value, their_value) = (value(&change.ours), value(&change.theirs));
        return format!("{path}: {our_value} in {ours}, {their_value} in {theirs}");
    }
    match change.ours.as_ref().or(change.theirs.as_ref()) {
        Some(What::Changed { old, new }) => format!("{path}: {} -> {}", old.text, new.text),
        Some(What::Added(new)) => format!("{path}: {}", new.text),
        Some(What::Removed(old)) => format!("{path}: removed, it was {}", old.text),
        Some(What::Moved { to, .. }) => format!("{path}: moved to place {}", to + 1),
        None => path.clone(),
    }
}
