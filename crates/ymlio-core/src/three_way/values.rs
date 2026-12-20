//! The check of what programs read: the values of the four texts with aliases and merge keys put in. A value that all three
//! files have stays, and everything else that is not what one of the sides wanted is said with its value.

use super::align::pair_items;
use super::full::{Full, FullMeanings, Name};
use super::proof::{Merge, Part, stand_for, wrong};
use super::remark::Remark;
use super::side::{Side, Three};
use super::steps::Pairs;
use crate::path::{Path, Step};
use crate::problem::Result;
use crate::text::excerpt;
use crate::tree::{Kind, NodeId, Tree};
use std::collections::{HashMap, HashSet};

/// So many values are named, the others are only counted.
const MOST_NAMED: usize = 5;

/// One place in the four texts.
#[derive(Clone, Copy, Debug)]
struct Task {
    nodes: Three<Option<NodeId>>,
    after: Option<NodeId>,
    /// The number of its last step.
    step: Option<usize>,
    /// The map or the list around it is in all three texts.
    is_known: bool,
    /// No alias and no merge key is on the way, so the rest of the proof has compared it already.
    is_direct: bool,
    /// It stands between the marks of a conflict, so a person looks at it anyway.
    is_undecided: bool,
}

struct Values<'m, 'a> {
    merge: &'m Merge<'a>,
    texts: Three<Full<'a>>,
    after: Full<'a>,
    /// The nodes of the three texts for each node of the result.
    back: Three<HashMap<NodeId, NodeId>>,
    /// All steps with the number of the one before.
    steps: Vec<(Option<usize>, Step)>,
    open: Vec<Task>,
    document: Option<usize>,
    remarks: Vec<Remark>,
    more: usize,
    /// A value that all three files have is another one in the result.
    mistake: Option<String>,
}

impl<'a> Merge<'a> {
    /// Compares the values of all documents, and says where one is different from what the sides have.
    pub(super) fn values_behind_aliases(
        &self,
        roots: &Three<Vec<NodeId>>,
        pairs: &(Pairs, Pairs),
    ) -> Result<Vec<Remark>> {
        let mut meanings = FullMeanings::default();
        let Three { base, ours, theirs } = self.sources;
        let texts = Three::new(
            Full::new(base, &mut meanings)?,
            Full::new(ours, &mut meanings)?,
            Full::new(theirs, &mut meanings)?,
        );
        let after = Full::new(self.after, &mut meanings)?;
        if !after.has_aliases() && !texts.as_ref().into_iter().any(Full::has_aliases) {
            return Ok(Vec::new());
        }
        let back = self.partners.borrow();
        let back = back
            .as_ref()
            .map(|partners| partners.iter().map(|(old, new)| (*new, *old)).collect());
        let mut values = Values {
            merge: self,
            texts,
            after,
            back,
            steps: Vec::new(),
            open: Vec::new(),
            document: None,
            remarks: Vec::new(),
            more: 0,
            mistake: None,
        };
        let new = self.after.roots();
        let Some(documents) = values.items(roots.as_ref().map(Vec::as_slice), pairs, &new) else {
            return Err(wrong("the documents cannot be compared"));
        };
        for (number, (nodes, after)) in documents.into_iter().enumerate() {
            values.document = (new.len() > 1).then_some(number);
            values.open.push(Task {
                nodes,
                after: Some(after),
                step: None,
                is_known: true,
                is_direct: true,
                is_undecided: false,
            });
            values.run()?;
        }
        if values.more > 0 {
            let more = format!("because of aliases, {} more values are other ones too", values.more);
            values.remarks.push(Remark::new([more.into()]));
        }
        Ok(values.remarks)
    }
}

impl Values<'_, '_> {
    fn run(&mut self) -> Result<()> {
        let mut seen = HashSet::new();
        while let Some(task) = self.open.pop() {
            let nodes = self.texts.as_ref().zip(task.nodes);
            let nodes = nodes.map(|(text, node)| node.map(|node| text.resolve(node)));
            let after = task.after.map(|node| self.after.resolve(node));
            let task = Task {
                nodes,
                after,
                is_direct: task.is_direct && nodes == task.nodes && after == task.after,
                is_undecided: task.is_undecided || task.is_direct && self.is_between_marks(task.nodes),
                ..task
            };
            // values can be behind many aliases
            if (task.is_direct || seen.insert((task.nodes, task.after, task.is_known))) && !self.is_proven(&task) {
                self.compare(&task)?;
            }
        }
        self.mistake.take().map_or(Ok(()), |message| Err(wrong(message)))
    }

    fn is_between_marks(&self, nodes: Three<Option<NodeId>>) -> bool {
        let nodes = nodes.map(|node| node.into_iter().collect::<Vec<_>>());
        self.merge.is_undecided(self.merge.outer(&nodes))
    }

    /// True if the rest of the proof has compared this value: it has no alias, or all files have the alias and its value
    /// stands at another place.
    fn is_proven(&self, task: &Task) -> bool {
        if task.is_direct {
            let has_aliases =
                |(text, node): (&Full, Option<NodeId>)| node.is_some_and(|node| text.has_aliases_in(node));
            let mut all = self.texts.as_ref().zip(task.nodes).into_iter();
            let is_simple = task.after.is_none_or(|after| !self.after.has_aliases_in(after));
            return is_simple && !all.any(has_aliases);
        }
        let Some(after) = task.after else { return false };
        let partners = self.back.as_ref().map(|back| back.get(&after).copied());
        let is_same = partners
            .zip(task.nodes)
            .map(|(partner, node)| node.is_some() && partner == node);
        is_same.ours && is_same.theirs && (is_same.base || task.nodes.base.is_none())
    }

    fn compare(&mut self, task: &Task) -> Result<()> {
        let numbers = self.texts.as_ref().zip(task.nodes);
        let numbers = numbers.map(|(text, node)| node.map(|node| text.number(node)));
        let after = task.after.map(|node| self.after.number(node));
        if task.is_known && numbers.are_same() {
            if after == numbers.base {
                return Ok(());
            }
            // the next one is deeper, if there is one
            let (old, new) = (self.word(Some(Side::Ours), task), self.word(None, task));
            self.mistake = Some(format!(
                "because of an alias, {} would be {new}, but it is {old} in all three files",
                self.path(task.step)
            ));
        } else if numbers.decide().is_some_and(|side| numbers.of(side) == after) {
            return Ok(());
        }
        let kinds = self.merge.sources.zip(task.nodes);
        let kinds = kinds.map(|(source, node)| node.map(|node| source.tree.node(node).kind));
        let kind = task.after.map(|node| self.merge.after.tree.node(node).kind);
        let is_like = |other: &Option<Kind>| other.is_none() || *other == kind;
        let has_side = kinds.ours.is_some() || kinds.theirs.is_some();
        if has_side && kinds.as_ref().into_iter().all(is_like) {
            match kind {
                Some(Kind::Map) if self.entries(task)? => return Ok(()),
                Some(Kind::List) if self.list(task) => return Ok(()),
                _ => {}
            }
        }
        if let Some(message) = self.mistake.take().filter(|_| task.is_known && numbers.are_same()) {
            return Err(wrong(message));
        }
        // a direct value comes here only with an alias in it
        if !task.is_undecided {
            self.say(task);
        }
        Ok(())
    }

    fn step(&mut self, before: Option<usize>, step: Step) -> Option<usize> {
        self.steps.push((before, step));
        Some(self.steps.len() - 1)
    }

    /// Opens all entries of a map. False if the maps have different tags.
    fn entries(&mut self, task: &Task) -> Result<bool> {
        let tags = self.merge.sources.zip(task.nodes);
        let tags = tags.map(|(source, node)| node.map(|node| source.tree.tag(node).into_owned()));
        let tag = task.after.map(|node| self.merge.after.tree.tag(node).into_owned());
        if tags.decide().is_none_or(|side| tags.of(side) != tag) {
            return Ok(false);
        }
        let Some(after) = task.after else { return Ok(false) };
        let find = |(text, node): (&Full, Option<NodeId>)| -> HashMap<Name, (NodeId, NodeId)> {
            let entries = node.map(|node| text.entries(node)).unwrap_or_default();
            entries
                .iter()
                .map(|entry| (entry.name, (entry.key, entry.value)))
                .collect()
        };
        let mut all = self.texts.as_ref().zip(task.nodes).map(find);
        let new = self.after.entries(after);
        let is_known = task.nodes.all().is_some();
        let mut opened = Vec::new();
        // what all three have under this name stays, whatever happens to the names of the entries
        let here: HashMap<Name, NodeId> = new.iter().map(|entry| (entry.name, entry.value)).collect();
        for (name, (key, value)) in &all.base {
            let nodes = all.as_ref().map(|entries| entries.get(name).map(|(_, value)| *value));
            let numbers = self.texts.as_ref().zip(nodes);
            let numbers = numbers.map(|(text, node)| node.map(|node| text.number(node)));
            let found = here.get(name).map(|value| self.after.number(*value));
            if is_known && numbers.are_same() && found != Some(self.texts.base.number(*value)) {
                let key = self.merge.sources.base.tree.value(*key).into_owned();
                opened.push((key, nodes, here.get(name).copied(), false));
            }
        }
        for entry in new.iter() {
            let own = self.merge.after.tree.parent(entry.value) == Some(after);
            let take = |side: &mut HashMap<Name, (NodeId, NodeId)>,
                        tree: &Tree,
                        map: Option<NodeId>,
                        partner: Option<&NodeId>| {
                // an own entry with a new name is still the same one
                let partner = partner.filter(|partner| own && tree.parent(**partner) == map);
                let old = partner.and_then(|partner| side.iter().find(|(_, (_, value))| value == partner));
                let name = if side.contains_key(&entry.name) {
                    entry.name
                } else {
                    *old?.0
                };
                side.remove(&name).map(|(_, value)| value)
            };
            let trees = self.merge.sources.map(|source| source.tree);
            let partner = self.back.as_ref().map(|back| back.get(&entry.value));
            let nodes = Three::new(
                take(&mut all.base, trees.base, task.nodes.base, partner.base),
                take(&mut all.ours, trees.ours, task.nodes.ours, partner.ours),
                take(&mut all.theirs, trees.theirs, task.nodes.theirs, partner.theirs),
            );
            opened.push((
                self.merge.after.tree.value(entry.key).into_owned(),
                nodes,
                Some(entry.value),
                own,
            ));
        }
        let gone: HashSet<Name> = all.as_ref().into_iter().flat_map(HashMap::keys).copied().collect();
        for name in gone {
            let entries = all.as_ref().map(|entries| entries.get(&name).copied());
            let key = self.merge.sources.zip(entries);
            let key = key.map(|(source, entry)| entry.map(|(key, _)| source.tree.value(key).into_owned()));
            let key = key.into_iter().flatten().next().unwrap_or_default();
            opened.push((key, entries.map(|entry| entry.map(|(_, value)| value)), None, true));
        }
        for (key, nodes, value, is_own) in opened {
            let parents = self.merge.sources.zip(nodes).zip(task.nodes);
            let is_own_there =
                parents.map(|((source, node), map)| node.is_none_or(|node| source.tree.parent(node) == map));
            let step = self.step(task.step, Step::Key(key));
            self.open.push(Task {
                nodes,
                after: value,
                step,
                is_known,
                is_undecided: task.is_undecided,
                is_direct: task.is_direct && is_own && is_own_there == Three::new(true, true, true),
            });
        }
        Ok(true)
    }

    /// Opens all items of a list. False if nobody can tell which ones belong together.
    fn list(&mut self, task: &Task) -> bool {
        let Some(after) = task.after else { return false };
        let items = self.merge.sources.zip(task.nodes);
        let items = items.map(|(source, node)| node.map(|node| source.tree.children(node).collect::<Vec<_>>()));
        let items = items.map(Option::unwrap_or_default);
        let lists = items.as_ref().map(Vec::as_slice);
        let pairs = pair_items(self.merge.sources, lists);
        let new: Vec<_> = self.merge.after.tree.children(after).collect();
        let Some(found) = self.items(lists, &pairs, &new) else {
            return false;
        };
        let is_known = task.nodes.all().is_some();
        for (place, (nodes, after)) in found.into_iter().enumerate() {
            let step = self.step(task.step, Step::Index(place));
            self.open.push(Task {
                nodes,
                after: Some(after),
                step,
                is_known,
                is_direct: task.is_direct,
                is_undecided: task.is_undecided,
            });
        }
        true
    }

    /// The items of the result with those that they stand for. `None` if their number does not fit.
    fn items(
        &self,
        lists: Three<&[NodeId]>,
        pairs: &(Pairs, Pairs),
        new: &[NodeId],
    ) -> Option<Vec<(Three<Option<NodeId>>, NodeId)>> {
        let mut new = new.iter().copied();
        let mut found = Vec::new();
        for part in self.merge.parts(lists, pairs) {
            match part {
                Part::Same { nodes, .. } => found.push((nodes.map(Some), new.next()?)),
                Part::Gap { items, side, .. } => {
                    let side = side?;
                    for place in 0..items.of(side).len() {
                        found.push((stand_for(items, side, place), new.next()?));
                    }
                }
            }
        }
        new.next().is_none().then_some(found)
    }

    fn path(&self, mut step: Option<usize>) -> String {
        let mut steps = Vec::new();
        while let Some((before, found)) = step.and_then(|step| self.steps.get(step)) {
            steps.push(found.clone());
            step = *before;
        }
        let path: Path = steps.into_iter().rev().collect();
        match (self.document, path.is_empty()) {
            (None, true) => "the whole file".into(),
            (None, false) => path.to_string(),
            (Some(number), true) => format!("document {}", number + 1),
            (Some(number), false) => format!("{path} in document {}", number + 1),
        }
    }

    /// The value of one side, or of the result.
    fn word(&self, side: Option<Side>, task: &Task) -> String {
        let (tree, node) = match side {
            Some(side) => (self.merge.sources.of(side).tree, task.nodes.of(side)),
            None => (self.merge.after.tree, task.after),
        };
        let Some(node) = node else {
            return "missing".into();
        };
        let value = tree.value(node);
        match tree.node(node).kind {
            Kind::Map => "a map".into(),
            Kind::List => "a list".into(),
            Kind::Alias => format!("*{}", tree.alias(node)),
            Kind::Scalar if tree.tag(node).ends_with(":null") => "null".into(),
            Kind::Scalar if tree.node(node).is_plain() && (1..=20).contains(&value.chars().count()) => {
                value.into_owned()
            }
            Kind::Scalar => excerpt(&value),
        }
    }

    fn say(&mut self, task: &Task) {
        if self.remarks.len() == MOST_NAMED {
            self.more += 1;
            return;
        }
        let word = |side: Option<Side>| self.word(side, task).into();
        let start = format!("because of an alias, {} is ", self.path(task.step));
        let words = [
            start.into(),
            word(None),
            " here, while it is ".into(),
            word(Some(Side::Ours)),
            " in ".into(),
            Side::Ours.into(),
            " and ".into(),
            word(Some(Side::Theirs)),
            " in ".into(),
            Side::Theirs.into(),
        ];
        self.remarks.push(Remark::new(words));
    }
}
