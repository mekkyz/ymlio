//! The list of a merge: what came from which side, path by path. It is made from the result and not from the plan, so that
//! every line of it is true.

use super::side::{Side, Three};
use crate::compare::{Data, Difference, Report, What, compare};
use crate::parser::parse;
use crate::text::visible;
use std::collections::HashMap;

/// Where a change comes from.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Origin {
    /// Only one side changed it.
    One(Side),
    /// Both sides made the same change.
    Both,
    /// None of the two files has this value, it comes out of the changes of both. An example is an alias of one side that
    /// leads to a value which the other side changed.
    Together,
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
    /// What is different in the result. The old value is the one of the side that did not change it. For
    /// [`Origin::Undecided`] the old value is the one of ours and the new value the one of theirs.
    pub what: What,
}

/// All changes of a merge.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Changes {
    /// First what comes from theirs, then what stays from ours, what both did, and what a person has to decide.
    pub list: Vec<MergedChange>,
    /// False if there are more changes than the list has.
    pub is_complete: bool,
}

/// The path as a person should see it.
fn path(difference: &Difference) -> String {
    let number = difference.document.map(|number| format!("document {}", number + 1));
    let title = difference.document_name.as_ref();
    let title = title.map(|name| format!(" ({})", visible(name)));
    let document = number.map(|number| number + &title.unwrap_or_default());
    match (document, difference.shown_path.as_str()) {
        (None, "") => "the whole file".to_string(),
        (None, path) => path.to_string(),
        (Some(document), "") => document,
        (Some(document), path) => format!("{document}, {path}"),
    }
}

/// A change without the numbers of the items, which are other ones in each file.
type Mark = (String, &'static str, String);

fn mark(difference: &Difference) -> Mark {
    let mut path = String::new();
    let mut is_number = false;
    for character in difference.shown_path.chars() {
        is_number &= character.is_ascii_digit();
        if !is_number {
            path.push(character);
        }
        is_number |= character == '[';
    }
    let (kind, value) = match &difference.what {
        What::Changed { new, .. } => ("changed", new),
        What::Added(new) => ("added", new),
        What::Removed(old) => ("removed", old),
        What::Moved { value, .. } => ("moved", value),
    };
    (path, kind, value.text.clone())
}

/// How often each change is in a report.
fn marks(report: &Report) -> HashMap<Mark, usize> {
    let mut marks = HashMap::new();
    for difference in &report.differences {
        *marks.entry(mark(difference)).or_insert(0) += 1;
    }
    marks
}

/// Works out the list. `None` if the data of one of the files cannot be read, as in a template. The results are those with
/// all conflicts decided for ours and for theirs.
pub(super) fn changes(texts: &Three<String>, results: &[String; 2]) -> Option<Changes> {
    let trees = texts.as_ref().map(|text| parse(text));
    let data = trees.as_ref().map(|tree| Data::read(tree).ok()).all()?;
    let [for_ours, for_theirs] = results;
    // without a conflict both are the same
    let other = (for_ours != for_theirs).then(|| parse(for_theirs));
    let for_ours = parse(for_ours);
    let for_ours = Data::read(&for_ours).ok()?;
    let other = other.as_ref().map(Data::read).transpose().ok()?;
    let for_theirs = other.as_ref().unwrap_or(&for_ours);
    let (from_theirs, from_ours) = (compare(&data.ours, &for_ours), compare(&data.theirs, for_theirs));
    let undecided = compare(&for_ours, for_theirs);
    let sides = [&data.ours, &data.theirs].map(|side| compare(&data.base, side));
    let result = compare(&data.base, &for_ours);
    let mut list = Vec::new();
    let mut add = |difference: &Difference, origin: Origin| {
        list.push(MergedChange {
            origin,
            path: path(difference),
            what: difference.what.clone(),
        });
    };
    let mut ours = marks(&from_ours);
    for difference in &from_theirs.differences {
        // a value that is new for both files
        let is_together = ours.get_mut(&mark(difference)).filter(|number| **number > 0);
        let origin = if is_together.map(|number| *number -= 1).is_some() {
            Origin::Together
        } else {
            Origin::One(Side::Theirs)
        };
        add(difference, origin);
    }
    for difference in &from_ours.differences {
        // the others are in the list already
        if let Some(number) = ours.get_mut(&mark(difference)).filter(|number| **number > 0) {
            *number -= 1;
            add(difference, Origin::One(Side::Ours));
        }
    }
    let [mut one, mut two] = sides.each_ref().map(marks);
    for difference in &result.differences {
        let mark = mark(difference);
        let numbers = [&mut one, &mut two].map(|marks| marks.get_mut(&mark).filter(|number| **number > 0));
        if let [Some(one), Some(two)] = numbers {
            *one -= 1;
            *two -= 1;
            add(difference, Origin::Both);
        }
    }
    for difference in &undecided.differences {
        add(difference, Origin::Undecided);
    }
    let reports = [&from_theirs, &from_ours, &undecided, &result];
    Some(Changes {
        list,
        is_complete: reports.into_iter().chain(&sides).all(|report| report.is_complete),
    })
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
            Origin::Together => "together",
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
                "port: theirs",
                "new: theirs",
                "tag: ours",
                "same: both",
                "memory: undecided"
            ]
        );
    }

    #[test]
    fn a_removed_entry_that_the_other_side_changed_is_undecided() {
        let base = "a:\n  b: 1\n  c: 2\nd: 1\n";
        assert_eq!(
            list(base, "a:\n  c: 2\nd: 1\n", "a:\n  b: 3\n  c: 2\nd: 2\n"),
            ["d: theirs", "a.b: undecided"]
        );
    }

    #[test]
    fn new_items_at_other_places_are_no_conflict() {
        let base = "a:\n  - x\n  - y\n  - z\n";
        let ours = base.replace("  - x\n", "  - x\n  - n\n");
        let theirs = base.replace("  - z\n", "  - m\n  - z\n");
        assert_eq!(list(base, &ours, &theirs), ["a[3]: theirs", "a[1]: ours"]);
    }

    #[test]
    fn a_template_has_no_list() {
        let base = "{{- if .x }}\na: 1\n{{- end }}\nb: 1\nc: 1\nd: 1\n";
        let merged = merge(base, &base.replace("b: 1", "b: 2"), &base.replace("d: 1", "d: 2"));
        assert!(merged.changes().is_none());
    }
}
