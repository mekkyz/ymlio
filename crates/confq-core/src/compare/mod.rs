//! Differences in data between two texts. Comments, quotes, key order and layout do not count.

mod align;
mod data;
mod show;

pub use data::Data;
pub(crate) use data::decimal;

use crate::path::{Path, Step};
use crate::text::{Place, visible};
use crate::tree::Kind;
use data::{Shape, ValueId};
use std::collections::HashMap;
use std::fmt;

/// The maximum number of differences in a report.
pub const MOST_DIFFERENCES: usize = 1000;

/// A value prepared for display.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shown {
    /// The value on one line, shortened if needed. Empty for a value that must not be shown.
    pub text: String,
    /// Where it is written, for an alias at its anchor. `None` for a file without a value.
    pub place: Option<Place>,
}

/// The kind of a difference.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum What {
    /// The value is different.
    Changed {
        /// The old value.
        old: Shown,
        /// The new value.
        new: Shown,
    },
    /// Only in the new file.
    Added(Shown),
    /// Only in the old file.
    Removed(Shown),
    /// The item or document has another position, counted from 0.
    Moved {
        /// The new position.
        to: usize,
        /// The value in the old file.
        value: Shown,
    },
}

/// A difference between two files.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Difference {
    /// The document, counted from 0. `None` if both files have only one.
    pub document: Option<usize>,
    /// The kind and name of the document, such as "Deployment web".
    pub document_name: Option<String>,
    /// The path in the old file, or in the new file for an added value.
    pub path: Path,
    /// The path for display. A key such as `"1"` is quoted if it is text.
    pub shown_path: String,
    /// What is different.
    pub what: What,
}

impl Difference {
    /// The line without the values, for a public log. A value could be a password.
    pub fn without_values(&self) -> String {
        self.line(false)
    }

    /// Takes the values out, for files with passwords.
    pub fn hide_values(mut self) -> Difference {
        match &mut self.what {
            What::Changed { old, new } => {
                old.text.clear();
                new.text.clear();
            }
            What::Added(value) | What::Removed(value) | What::Moved { value, .. } => value.text.clear(),
        }
        self
    }

    /// `~` changed, `+` added, `-` removed, `>` moved.
    fn line(&self, has_values: bool) -> String {
        let path = &self.shown_path;
        let name = self.document_name.as_ref().map(|name| format!(" ({})", visible(name)));
        let document = |number: usize| format!("document {}{}", number + 1, name.as_deref().unwrap_or_default());
        let place = match (self.document, path.as_str()) {
            (None, "") => "the whole document".to_string(),
            (None, path) => path.to_string(),
            (Some(number), "") => document(number),
            (Some(number), path) => format!("{}, {path}", document(number)),
        };
        let value = |shown: &Shown| {
            if has_values && !shown.text.is_empty() {
                format!(": {}", shown.text)
            } else {
                String::new()
            }
        };
        match &self.what {
            What::Changed { old, new } if has_values && !(old.text.is_empty() && new.text.is_empty()) => {
                format!("~ {place}{} -> {}", value(old), new.text)
            }
            What::Changed { .. } => format!("~ {place}"),
            What::Added(new) => format!("+ {place}{}", value(new)),
            What::Removed(old) => format!("- {place}{}", value(old)),
            What::Moved { to, value: old } if path.is_empty() => {
                format!("> {place}{} is now document {}", value(old), to + 1)
            }
            What::Moved { to, value: old } => format!("> {place}{} is now at [{to}]", value(old)),
        }
    }
}

impl fmt::Display for Difference {
    /// One line: `~` changed, `+` added, `-` removed, `>` moved.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.line(true))
    }
}

/// The result of a comparison.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Report {
    /// In the order of the old file, at most [`MOST_DIFFERENCES`].
    pub differences: Vec<Difference>,
    /// False if there are more differences than listed.
    pub is_complete: bool,
}

/// Compares the data of two texts.
pub fn compare(old: &Data, new: &Data) -> Report {
    if old.tree.is_settings() == new.tree.is_settings() {
        return compare_all(old, new);
    }
    match (old.without_sections(), new.without_sections()) {
        (None, None) => compare_all(old, new),
        (one, two) => compare_all(one.as_ref().unwrap_or(old), two.as_ref().unwrap_or(new)),
    }
}

fn compare_all(old: &Data, new: &Data) -> Report {
    let mut comparison = Comparison {
        old,
        new,
        translation: translate(old, new),
        steps: Vec::new(),
        tasks: Vec::new(),
        document: None,
        document_name: None,
        differences: Vec::new(),
        is_complete: true,
    };
    if let ([old], [new]) = (old.documents.as_slice(), new.documents.as_slice()) {
        comparison.values(None, *old, *new);
    } else {
        for pair in comparison.align(&old.documents, &new.documents) {
            let one = pair.old.and_then(|place| old.documents.get(place).copied());
            let two = pair.new.and_then(|place| new.documents.get(place).copied());
            comparison.document = pair.old.or(pair.new);
            let name = one
                .map(|one| old.identity(one))
                .or_else(|| two.map(|two| new.identity(two)));
            comparison.document_name = name.flatten().map(|name| name.show());
            if let (true, Some(one), Some(to)) = (pair.is_moved, one, pair.new) {
                comparison.add(
                    None,
                    What::Moved {
                        to,
                        value: shown(old, one),
                    },
                );
            }
            comparison.pair(None, one, two);
            comparison.run();
        }
    }
    comparison.run();
    Report {
        differences: comparison.differences,
        is_complete: comparison.is_complete,
    }
}

fn shown(data: &Data, id: ValueId) -> Shown {
    Shown {
        text: data.show(id),
        place: place(data, id),
    }
}

fn place(data: &Data, id: ValueId) -> Option<Place> {
    let node = data.value(id).node?;
    Some(data.tree.place(data.tree.node(node).outer_start))
}

/// Maps each meaning of the new text to the same one in the old text.
fn translate(old: &Data, new: &Data) -> Vec<usize> {
    let mut translation: Vec<usize> = Vec::with_capacity(new.shapes.len());
    for shape in &new.shapes {
        // children have lower numbers than their parents
        let number = |meaning: &usize| translation.get(*meaning).copied().unwrap_or(usize::MAX);
        let shape = match &**shape {
            Shape::Map(tag, entries) => {
                let mut entries: Vec<_> = entries
                    .iter()
                    .map(|(key, value)| (number(key), number(value)))
                    .collect();
                entries.sort_unstable();
                Shape::Map(tag.clone(), entries)
            }
            Shape::List(tag, items) => Shape::List(tag.clone(), items.iter().map(number).collect()),
            other => other.clone(),
        };
        let unknown = old.shapes.len() + translation.len();
        translation.push(old.meanings.get(&shape).copied().unwrap_or(unknown));
    }
    translation
}

#[derive(Clone, Copy, Debug)]
enum Way {
    OldKey(ValueId),
    NewKey(ValueId),
    Index(usize),
}

/// Two values to compare, or one without a match.
#[derive(Clone, Copy, Debug)]
struct Task {
    /// The index in `steps`.
    step: Option<usize>,
    old: Option<ValueId>,
    new: Option<ValueId>,
    moved_to: Option<usize>,
}

struct Comparison<'data> {
    old: &'data Data<'data>,
    new: &'data Data<'data>,
    translation: Vec<usize>,
    /// Each step with the index of its parent, so that paths are not copied.
    steps: Vec<(Option<usize>, Way)>,
    tasks: Vec<Task>,
    document: Option<usize>,
    document_name: Option<String>,
    differences: Vec<Difference>,
    is_complete: bool,
}

impl Comparison<'_> {
    fn new_meaning(&self, id: ValueId) -> usize {
        self.translation
            .get(self.new.meaning(id))
            .copied()
            .unwrap_or(usize::MAX)
    }

    fn run(&mut self) {
        while let Some(task) = self.tasks.pop() {
            if !self.is_complete {
                return;
            }
            if let (Some(to), Some(old)) = (task.moved_to, task.old) {
                let value = shown(self.old, old);
                self.add(task.step, What::Moved { to, value });
            }
            self.pair(task.step, task.old, task.new);
        }
    }

    fn pair(&mut self, step: Option<usize>, old: Option<ValueId>, new: Option<ValueId>) {
        match (old, new) {
            (Some(old), Some(new)) => self.values(step, old, new),
            (Some(old), None) => self.add(step, What::Removed(shown(self.old, old))),
            (None, Some(new)) => self.add(step, What::Added(shown(self.new, new))),
            (None, None) => {}
        }
    }

    fn add(&mut self, step: Option<usize>, what: What) {
        if self.differences.len() == MOST_DIFFERENCES {
            self.is_complete = false;
            return;
        }
        let (path, shown_path) = self.path(step);
        self.differences.push(Difference {
            document: self.document,
            document_name: self.document_name.clone(),
            path,
            shown_path,
            what,
        });
    }

    fn path(&self, mut step: Option<usize>) -> (Path, String) {
        let mut ways = Vec::new();
        while let Some((before, way)) = step.and_then(|step| self.steps.get(step)) {
            ways.push(*way);
            step = *before;
        }
        let (mut steps, mut shown) = (Vec::new(), String::new());
        for way in ways.into_iter().rev() {
            let (data, key) = match way {
                Way::Index(index) => {
                    shown.push_str(&format!("[{index}]"));
                    steps.push(Step::Index(index));
                    continue;
                }
                Way::OldKey(key) => (self.old, key),
                Way::NewKey(key) => (self.new, key),
            };
            if !shown.is_empty() {
                shown.push('.');
            }
            shown.push_str(&data.show_key(key));
            let value = data.value(key);
            steps.push(Step::Key(if value.kind == Kind::Scalar {
                value.text.to_string()
            } else {
                data.show(key)
            }));
        }
        (steps.into_iter().collect(), shown)
    }

    fn values(&mut self, step: Option<usize>, old_id: ValueId, new_id: ValueId) {
        if self.old.meaning(old_id) == self.new_meaning(new_id) {
            return;
        }
        let (old, new) = (self.old.value(old_id), self.new.value(new_id));
        // one block of HCL is a map, and several of the same name are a list
        let blocks = |(data, other): (&Data, &Data), value: &data::Value, id| match value.kind {
            Kind::Map if value.node.is_some_and(|node| data.tree.is_block(node)) => Some(vec![id]),
            Kind::List if value.node.is_some_and(|node| data.tree.is_list_of_blocks(node)) => Some(value.items.clone()),
            // JSON has both forms for them
            Kind::Map if !data.tree.is_hcl() && other.tree.is_hcl() => Some(vec![id]),
            Kind::List if !data.tree.is_hcl() && other.tree.is_hcl() => Some(value.items.clone()),
            _ => None,
        };
        if old.kind != new.kind
            && let (Some(old), Some(new)) = (
                blocks((self.old, self.new), old, old_id),
                blocks((self.new, self.old), new, new_id),
            )
        {
            self.items(step, &old, &new);
            return;
        }
        if old.kind != new.kind || old.tag != new.tag || old.kind == Kind::Scalar {
            let (old_text, new_text) = show::show_both((self.old, old_id), (self.new, new_id));
            let (old, new) = (place(self.old, old_id), place(self.new, new_id));
            let what = What::Changed {
                old: Shown {
                    text: old_text,
                    place: old,
                },
                new: Shown {
                    text: new_text,
                    place: new,
                },
            };
            self.add(step, what);
            return;
        }
        if old.kind == Kind::List {
            self.items(step, &old.items, &new.items);
            return;
        }
        let before = self.tasks.len();
        self.entries(step, &old.entries, &new.entries);
        self.turn_round(before);
    }

    fn items(&mut self, step: Option<usize>, old: &[ValueId], new: &[ValueId]) {
        let before = self.tasks.len();
        for pair in self.align(old, new) {
            let Some(index) = pair.old.or(pair.new) else { continue };
            let item = |items: &[ValueId], place: Option<usize>| place.and_then(|place| items.get(place).copied());
            let moved_to = pair.new.filter(|_| pair.is_moved);
            let (one, two) = (item(old, pair.old), item(new, pair.new));
            self.add_task(step, Way::Index(index), one, two, moved_to);
        }
        self.turn_round(before);
    }

    /// The stack is processed from its end.
    fn turn_round(&mut self, before: usize) {
        if let Some(added) = self.tasks.get_mut(before..) {
            added.reverse();
        }
    }

    fn add_task(
        &mut self,
        before: Option<usize>,
        way: Way,
        old: Option<ValueId>,
        new: Option<ValueId>,
        moved_to: Option<usize>,
    ) {
        if let (Some(one), Some(two), None) = (old, new, moved_to)
            && self.old.meaning(one) == self.new_meaning(two)
        {
            return;
        }
        self.steps.push((before, way));
        self.tasks.push(Task {
            step: Some(self.steps.len() - 1),
            old,
            new,
            moved_to,
        });
    }

    fn entries(&mut self, step: Option<usize>, old: &[(ValueId, ValueId)], new: &[(ValueId, ValueId)]) {
        let mut new_values: HashMap<usize, ValueId> = new
            .iter()
            .map(|(key, value)| (self.new_meaning(*key), *value))
            .collect();
        for (key, value) in old {
            let other = new_values.remove(&self.old.meaning(*key));
            self.add_task(step, Way::OldKey(*key), Some(*value), other, None);
        }
        for (key, value) in new {
            if new_values.contains_key(&self.new_meaning(*key)) {
                self.add_task(step, Way::NewKey(*key), None, Some(*value), None);
            }
        }
    }
}
