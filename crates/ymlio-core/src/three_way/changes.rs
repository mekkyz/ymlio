//! The list of a merge: what came from which side, path by path.

use super::side::{Side, Three};
use crate::compare::{Data, Difference, What, compare};
use crate::parser::parse;
use crate::text::{Place, Span, visible};
use std::collections::HashMap;

/// Where a change comes from.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Origin {
    /// Only one side changed it.
    One(Side),
    /// Both sides made the same change.
    Both,
    /// Both sides changed it in different ways, so a person has to decide.
    Undecided,
}

/// One change of a merge.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MergedChange {
    /// Where it comes from.
    pub origin: Origin,
    /// The path as a person should see it, with the document if there are several.
    pub path: String,
    /// What is different from the base in our file.
    pub ours: Option<What>,
    /// What is different from the base in their file.
    pub theirs: Option<What>,
}

/// All changes of a merge.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Changes {
    /// In the order of the file.
    pub list: Vec<MergedChange>,
    /// False if there are more changes than the list has.
    pub is_complete: bool,
}

/// Works out the list. `None` if the data of one of the files cannot be read, as in a template. The spans are the places
/// of the conflicts in the three texts, and `None` stands for the whole files.
pub(super) fn changes(texts: &Three<String>, undecided: Option<&[Three<Span>]>) -> Option<Changes> {
    let trees = texts.as_ref().map(|text| parse(text));
    let data = trees.as_ref().map(|tree| Data::read(tree).ok()).all()?;
    let reports = Three::new(None, Some(&data.ours), Some(&data.theirs));
    let reports = reports.map(|side| side.map(|side| compare(&data.base, side)));
    let (ours, theirs) = (reports.ours?, reports.theirs?);
    let is_in_conflict = |difference: &Difference, side: Side| {
        let Some(undecided) = undecided else { return true };
        let is_inside = |place: &Option<Place>, find: fn(&Three<Span>) -> Span| {
            place.as_ref().is_some_and(|place| {
                let mut spans = undecided.iter().map(find);
                spans.any(|span| span.range().contains(&place.offset))
            })
        };
        let own: fn(&Three<Span>) -> Span = match side {
            Side::Ours => |spans| spans.ours,
            Side::Theirs => |spans| spans.theirs,
        };
        match &difference.what {
            What::Changed { old, new } => is_inside(&old.place, |spans| spans.base) || is_inside(&new.place, own),
            What::Added(new) => is_inside(&new.place, own),
            What::Removed(old) | What::Moved { value: old, .. } => is_inside(&old.place, |spans| spans.base),
        }
    };
    let name = |difference: &Difference| {
        let number = difference.document.map(|number| format!("document {}", number + 1));
        let title = difference
            .document_name
            .as_ref()
            .map(|name| format!(" ({})", visible(name)));
        let document = number.map(|number| number + &title.unwrap_or_default());
        match (document, difference.shown_path.as_str()) {
            (None, "") => "the whole file".to_string(),
            (None, path) => path.to_string(),
            (Some(document), "") => document,
            (Some(document), path) => format!("{document}, {path}"),
        }
    };
    let mut list: Vec<MergedChange> = Vec::new();
    let mut known: HashMap<String, Vec<usize>> = HashMap::new();
    for difference in &ours.differences {
        let is_undecided = is_in_conflict(difference, Side::Ours);
        let path = name(difference);
        known.entry(path.clone()).or_default().push(list.len());
        list.push(MergedChange {
            origin: if is_undecided {
                Origin::Undecided
            } else {
                Origin::One(Side::Ours)
            },
            path,
            ours: Some(difference.what.clone()),
            theirs: None,
        });
    }
    for difference in &theirs.differences {
        let is_undecided = is_in_conflict(difference, Side::Theirs);
        let path = name(difference);
        let partner = known.get(&path).into_iter().flatten().copied().find(|place| {
            let Some(change) = list.get(*place) else { return false };
            let is_same = change
                .ours
                .as_ref()
                .is_some_and(|ours| is_same_change(ours, &difference.what));
            change.theirs.is_none() && (is_same || is_undecided && change.origin == Origin::Undecided)
        });
        if let Some(change) = partner.and_then(|place| list.get_mut(place)) {
            if change.origin != Origin::Undecided {
                change.origin = Origin::Both;
            }
            change.theirs = Some(difference.what.clone());
            continue;
        }
        list.push(MergedChange {
            origin: if is_undecided {
                Origin::Undecided
            } else {
                Origin::One(Side::Theirs)
            },
            path,
            ours: None,
            theirs: Some(difference.what.clone()),
        });
    }
    Some(Changes {
        list,
        is_complete: ours.is_complete && theirs.is_complete,
    })
}

/// True if both sides did the same. Only the places in their own files can be different.
fn is_same_change(ours: &What, theirs: &What) -> bool {
    match (ours, theirs) {
        (What::Changed { new: one, .. }, What::Changed { new: two, .. }) | (What::Added(one), What::Added(two)) => {
            one.text == two.text
        }
        (What::Removed(_), What::Removed(_)) => true,
        (What::Moved { to: one, .. }, What::Moved { to: two, .. }) => one == two,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use crate::three_way::{Origin, Side, merge};

    fn list(base: &str, ours: &str, theirs: &str) -> Vec<String> {
        let changes = merge(base, ours, theirs).changes().unwrap();
        assert!(changes.is_complete);
        let show = |origin| match origin {
            Origin::One(Side::Ours) => "ours",
            Origin::One(Side::Theirs) => "theirs",
            Origin::Both => "both",
            Origin::Undecided => "undecided",
        };
        let line = |change: &super::MergedChange| format!("{}: {}", change.path, show(change.origin));
        changes.list.iter().map(line).collect()
    }

    #[test]
    fn every_change_has_its_origin() {
        let base = "tag: 1\nport: 80\nsame: 1\nmemory: 64\nlist: [a]\n";
        let ours = "tag: 2\nport: 80\nsame: 3\nmemory: 128\nlist: [a]\n";
        let theirs = "tag: 1\nport: 81\nsame: 3\nmemory: 256\nlist: [a]\nnew: {x: 1}\n";
        assert_eq!(
            list(base, ours, theirs),
            [
                "tag: ours",
                "same: both",
                "memory: undecided",
                "port: theirs",
                "new: theirs"
            ]
        );
    }

    #[test]
    fn a_removed_entry_that_the_other_side_changed_is_undecided() {
        let base = "a:\n  b: 1\n  c: 2\nd: 1\n";
        assert_eq!(
            list(base, "a:\n  c: 2\nd: 1\n", "a:\n  b: 3\n  c: 2\nd: 2\n"),
            ["a.b: undecided", "d: theirs"]
        );
    }

    #[test]
    fn new_items_at_other_places_are_no_conflict() {
        let base = "a:\n  - x\n  - y\n  - z\n";
        let ours = base.replace("  - x\n", "  - x\n  - n\n");
        let theirs = base.replace("  - z\n", "  - m\n  - z\n");
        assert_eq!(list(base, &ours, &theirs), ["a[1]: ours", "a[2]: theirs"]);
    }

    #[test]
    fn a_template_has_no_list() {
        let base = "{{- if .x }}\na: 1\n{{- end }}\nb: 1\nc: 1\nd: 1\n";
        let merged = merge(base, &base.replace("b: 1", "b: 2"), &base.replace("d: 1", "d: 2"));
        assert!(merged.changes().is_none());
    }
}
