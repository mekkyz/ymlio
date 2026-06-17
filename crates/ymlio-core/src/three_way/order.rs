//! The order of the keys in a map. If one side changed it, the two other texts get it too, and then only the entries differ.

use super::edits::{DEEPEST, Entry, Version};
use crate::tree::{Kind, NodeId};
use std::collections::HashMap;

impl Version<'_> {
    /// The numbers of the lines with each map in the order of the first model that has another one.
    pub(super) fn lines_in_order_of(&self, models: &[&Version]) -> Option<Vec<usize>> {
        let documents = self.tree.documents();
        let mut lines = Vec::with_capacity(self.lines.len());
        for (number, document) in documents.iter().enumerate() {
            let next = documents.get(number + 1);
            let end = next.map_or(self.lines.len(), |next| self.line_of(next.span.start));
            let root = |model: &&Version| model.tree.documents().get(number)?.root;
            let models = models.iter().filter_map(|model| Some((*model, root(model)?)));
            let models: Vec<_> = models.collect();
            lines.extend(self.in_order(document.root?, &models, (lines.len(), end), 0));
        }
        Some(lines)
    }

    /// The lines `from..to`, in which this value ends.
    fn in_order(
        &self,
        value: NodeId,
        models: &[(&Version, NodeId)],
        (from, to): (usize, usize),
        depth: usize,
    ) -> Vec<usize> {
        // the merge stops there too
        if depth > DEEPEST {
            return (from..to).collect();
        }
        let kind = self.tree.node(value).kind;
        let own = self.entries(value).unwrap_or_default();
        let mut at = own.first().map_or(to, |entry| entry.first);
        let mut lines: Vec<usize> = (from..at).collect();
        let same_kind = models
            .iter()
            .filter(|(model, value)| model.tree.node(*value).kind == kind);
        let models = same_kind.filter_map(|(model, value)| Some((*model, model.entries(*value)?)));
        let models: Vec<_> = models.map(|(model, entries)| (model, places(&entries))).collect();
        let mut parts = Vec::with_capacity(own.len());
        for entry in &own {
            let below = models
                .iter()
                .filter_map(|(model, places)| Some((*model, places.get(&*entry.name)?.1)));
            let below: Vec<_> = below.collect();
            parts.push(self.in_order(entry.value, &below, (at, entry.last), depth + 1));
            at = entry.last;
        }
        if kind == Kind::Map {
            let wanted = models.iter().find_map(|(_, places)| other_order(&own, places));
            // the first key of an item can stand behind the dash
            let first = own.first().and_then(|entry| self.lines.get(entry.first)).unwrap_or(&"");
            let has_dash = first.trim_start().starts_with("- ");
            if let Some(wanted) = wanted.filter(|wanted| !has_dash || wanted.first() == Some(&0)) {
                parts = wanted.iter().filter_map(|number| parts.get(*number).cloned()).collect();
            }
        }
        lines.extend(parts.into_iter().flatten());
        lines.extend(at..to);
        lines
    }
}

/// The number and the value of each entry.
fn places(entries: &[Entry]) -> HashMap<String, (usize, NodeId)> {
    let numbered = entries.iter().enumerate();
    numbered
        .map(|(number, entry)| (entry.name.to_string(), (number, entry.value)))
        .collect()
}

/// The numbers of the entries in the order of the model. One that it does not have stays below its neighbour.
fn other_order(own: &[Entry], places: &HashMap<String, (usize, NodeId)>) -> Option<Vec<usize>> {
    let mut last = None;
    let ranks = own.iter().map(|entry| {
        last = places.get(&*entry.name).map(|(number, _)| *number).or(last);
        last
    });
    let ranks: Vec<_> = ranks.collect();
    let mut order: Vec<usize> = (0..own.len()).collect();
    order.sort_by_key(|number| ranks.get(*number));
    (!order.is_sorted()).then_some(order)
}
