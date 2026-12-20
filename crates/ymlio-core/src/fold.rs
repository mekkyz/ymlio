//! Finding the aliases of a text again in a part where their values were written out.

use crate::change::{Edit, apply};
use crate::cut::Cut;
use crate::entries::Places;
use crate::expected::{Aliases, Expected, Item, Source};
use crate::lines::slice;
use crate::problem::Result;
use crate::put::{Put, Way, edit};
use crate::text::Span;
use crate::tree::{Kind, NodeId, Tree};
use crate::write::parse_plain;
use std::collections::HashMap;

/// A changed part in which every alias stands again whose value is still the same.
pub(crate) struct Folded {
    pub(crate) text: String,
    /// The anchor in the whole text for each alias that was put back, in the order of the part.
    pub(crate) targets: Vec<(String, NodeId)>,
}

/// Puts the aliases back that were written out when the part was cut. One stays written out if its value was changed.
pub(crate) fn fold(places: &Places, value: NodeId, cut: &Cut, changed: &str) -> Result<Folded> {
    let unfolded = || Folded {
        text: changed.to_string(),
        targets: Vec::new(),
    };
    if cut.text == cut.with_aliases {
        return Ok(unfolded());
    }
    let tree = parse_plain(changed);
    let part = Places::new(&tree);
    let Some(root) = part.root(0) else {
        return Ok(unfolded());
    };
    let old_tree = parse_plain(&cut.with_aliases);
    let old_places = Places::new(&old_tree);
    let mut folder = Folder {
        places,
        part: &part,
        span: places.node(value).outer(),
        written: written_forms(places, value, &old_places),
        edits: Vec::new(),
        found: Vec::new(),
        anchors: HashMap::new(),
        part_anchors: HashMap::new(),
    };
    let document = places.root(places.node(value).document as usize);
    for id in document.into_iter().flat_map(|root| places.tree.below(root)) {
        if let Some(name) = places.tree.anchor(id) {
            folder.anchors.entry(name).or_default().push(id);
        }
    }
    for id in tree.below(root) {
        if let Some(name) = tree.anchor(id) {
            folder.part_anchors.entry(name).or_insert(id);
        }
    }
    folder.align(value, root);
    if folder.edits.is_empty() {
        return Ok(unfolded());
    }
    let text = apply(changed, &folder.edits)?;
    let mut found = folder.found;
    found.sort_by_key(|(at, ..)| *at);
    Ok(Folded {
        text,
        targets: found.into_iter().map(|(_, name, target)| (name, target)).collect(),
    })
}

/// How each alias stood in the part before it was written out: the blanks before it, and those before a comment.
fn written_forms(places: &Places, value: NodeId, old: &Places) -> HashMap<NodeId, (String, String)> {
    let aliases = |places: &Places, root: NodeId| -> Vec<NodeId> {
        let below = places.tree.below(root);
        below.filter(|id| places.node(*id).kind == Kind::Alias).collect()
    };
    let found = old.root(0).map(|root| aliases(old, root)).unwrap_or_default();
    let form = |(alias, in_part): (NodeId, NodeId)| {
        let entry = old.entry_of(in_part).filter(|entry| entry.value == in_part)?;
        let (start, end) = (old.start(in_part), old.end(in_part));
        let gap = slice(old.text, entry.mark?, start);
        let line_end = crate::lines::line_end(old.text, end);
        let is_last = crate::lines::is_blank_line(old.text, end);
        let blanks_end = if is_last {
            crate::lines::skip_blanks(old.text, end)
        } else {
            end
        };
        let comment = old.comments_between(end, line_end).first();
        let comment = comment.map_or(blanks_end, |comment| comment.span.start as usize);
        (!gap.contains(['\n', '\r', '#']))
            .then(|| (alias, (gap.to_string(), slice(old.text, end, comment).to_string())))
    };
    aliases(places, value).into_iter().zip(found).filter_map(form).collect()
}

struct Folder<'a, 't, 'p> {
    places: &'a Places<'t>,
    part: &'a Places<'p>,
    /// Where the part is in the whole text.
    span: Span,
    written: HashMap<NodeId, (String, String)>,
    edits: Vec<Edit>,
    /// The place, the name and the anchor of each alias.
    found: Vec<(usize, String, NodeId)>,
    /// All anchors of the document with the same name, in their order.
    anchors: HashMap<&'t str, Vec<NodeId>>,
    /// The first anchor with each name in the part.
    part_anchors: HashMap<&'p str, NodeId>,
}

/// Two values at the same place, and the alias that leads to the old one.
type Pair = (NodeId, NodeId, Option<NodeId>);

impl Folder<'_, '_, '_> {
    /// Walks through the old and the new value at the same time, as far as their keys and items fit together.
    fn align(&mut self, old: NodeId, new: NodeId) {
        let mut open: Vec<Pair> = vec![(old, new, None)];
        while let Some((old, new, through)) = open.pop() {
            let (tree, part) = (self.places.tree, self.part.tree);
            if tree.node(old).kind == Kind::Alias {
                let Some(target) = tree.anchors().target(old) else {
                    continue;
                };
                let leads_out = through.is_some() || !self.span.contains(tree.node(target).outer());
                if !leads_out || part.node(new).kind == Kind::Alias {
                    continue;
                }
                if self.can_be_alias(old, target, new, through) {
                    self.put_back(old, target, new);
                } else if !tree.node(target).outer().contains(tree.node(old).outer()) {
                    open.push((target, new, through.or(Some(old))));
                }
                continue;
            }
            if tree.node(old).kind != part.node(new).kind || !self.has_alias(old) {
                continue;
            }
            match tree.node(old).kind {
                Kind::Map => self.pairs_of_map(old, new, through, &mut open),
                Kind::List => self.pairs_of_list(old, new, through, &mut open),
                Kind::Scalar | Kind::Alias => {}
            }
        }
    }

    fn has_alias(&self, id: NodeId) -> bool {
        let tree = self.places.tree;
        tree.below(id).any(|id| tree.node(id).kind == Kind::Alias)
    }

    fn pairs_of_map(&self, old: NodeId, new: NodeId, through: Option<NodeId>, open: &mut Vec<Pair>) {
        let (tree, part) = (self.places.tree, self.part.tree);
        let mut keys: HashMap<_, Vec<_>> = HashMap::new();
        for (key, value) in part.entries(new) {
            keys.entry((part.value(key), part.tag(key)))
                .or_default()
                .push((key, value));
        }
        for (key, value) in tree.entries(old) {
            let resolved = tree.resolve(key).unwrap_or(key);
            let found = keys.get_mut(&(tree.value(resolved), tree.tag(resolved)));
            if let Some((new_key, new_value)) = found.filter(|found| !found.is_empty()).map(|found| found.remove(0)) {
                open.push((value, new_value, through));
                open.push((key, new_key, through));
            }
        }
    }

    /// Items that are the same at the start and at the end belong together, and the ones between them in their order.
    fn pairs_of_list(&self, old: NodeId, new: NodeId, through: Option<NodeId>, open: &mut Vec<Pair>) {
        let old: Vec<_> = self.places.tree.children(old).collect();
        let new: Vec<_> = self.part.tree.children(new).collect();
        if old.len() == new.len() {
            open.extend(old.into_iter().zip(new).map(|(old, new)| (old, new, through)));
            return;
        }
        let is_same = |(old, new): &(&NodeId, &NodeId)| self.has_same_data(**old, **new);
        let start = old.iter().zip(&new).take_while(is_same).count();
        let (old_rest, new_rest) = (
            old.get(start..).unwrap_or_default(),
            new.get(start..).unwrap_or_default(),
        );
        let end = old_rest
            .iter()
            .rev()
            .zip(new_rest.iter().rev())
            .take_while(is_same)
            .count();
        let middle = old_rest.len().min(new_rest.len()) - end;
        open.extend(
            old.iter()
                .zip(&new)
                .take(start + middle)
                .map(|(old, new)| (*old, *new, through)),
        );
        open.extend(
            old.iter()
                .rev()
                .zip(new.iter().rev())
                .take(end)
                .map(|(old, new)| (*old, *new, through)),
        );
    }

    /// True if the new value is still the one behind the alias, and the alias would lead there at its place.
    fn can_be_alias(&self, alias: NodeId, target: NodeId, new: NodeId, through: Option<NodeId>) -> bool {
        let part = self.part;
        let inside = part.comments_between(part.start(new), part.end(new));
        // the comment beside an alias stands behind the | of its text now
        let is_beside = part.is_block_text(new) && inside.len() == 1 && self.written.contains_key(&alias);
        let has_comment = !inside.is_empty() && !is_beside;
        let has_anchor = part
            .tree
            .below(new)
            .any(|id| part.node(id).anchor.is_some() || part.node(id).kind == Kind::Alias);
        !has_comment && !has_anchor && self.is_visible(alias, target, through, new) && self.has_same_data(target, new)
    }

    /// True if no other anchor with the same name stands between an anchor and the place for its alias.
    fn is_visible(&self, alias: NodeId, target: NodeId, through: Option<NodeId>, new: NodeId) -> bool {
        let name = self.places.tree.alias(alias);
        let place = self.places.start(through.unwrap_or(alias));
        let anchors = self.anchors.get(name).map(Vec::as_slice).unwrap_or_default();
        let before = anchors.partition_point(|id| self.places.start(*id) < place);
        let last = before.checked_sub(1).and_then(|index| anchors.get(index));
        let is_hidden = self.part_anchors.get(name).is_some_and(|first| *first < new);
        last == Some(&target) && (through.is_none() || !is_hidden)
    }

    fn has_same_data(&self, old: NodeId, new: NodeId) -> bool {
        let source = Source {
            tree: self.places.tree,
            node: old,
        };
        let mut expected = Expected::documents(vec![Item::Value(source)]);
        expected.aliases = Aliases::Gone;
        expected.is_value(self.part.tree, new)
    }

    /// True if a comment stands beside an alias in the whole text.
    fn had_comment(&self, alias: NodeId) -> bool {
        let end = self.places.end(alias);
        let line_end = crate::lines::line_end(self.places.text, end);
        !self.places.comments_between(end, line_end).is_empty()
    }

    fn put_back(&mut self, alias: NodeId, target: NodeId, new: NodeId) {
        let part = self.part;
        let name = format!("*{}", self.places.tree.alias(alias));
        let entry = part.entry_of(new);
        let (start, end) = (part.start(new), part.end_without_break(new));
        let form = self.written.get(&alias);
        let block = entry.filter(|entry| entry.value == new && !part.is_flow(entry.owner));
        let edits = match block.and_then(|entry| entry.mark) {
            Some(mark) if mark <= start => {
                let beside = part.comments_between(mark, start);
                let header_end = part.header_end(new);
                let in_header = part
                    .comments_between(start, end)
                    .first()
                    .filter(|_| part.is_block_text(new));
                let gap = form.map_or(" ", |(gap, _)| gap.as_str());
                match beside {
                    [] if let Some(comment) = in_header => {
                        let after = form.map_or(" ", |(_, after)| after.as_str());
                        let (comment_start, comment_end) = (comment.span.start as usize, comment.span.end as usize);
                        vec![
                            edit(mark, header_end, format!("{gap}{name}")),
                            edit(header_end, comment_start, after),
                            edit(comment_end, end, ""),
                        ]
                    }
                    [] => {
                        // the blanks that stood behind the alias, unless there was a comment
                        let after = form.map_or("", |(_, after)| after.as_str());
                        let is_at_end = crate::lines::line_end(part.text, end) == end;
                        let after = if is_at_end && !self.had_comment(alias) {
                            after
                        } else {
                            ""
                        };
                        vec![edit(mark, end, format!("{gap}{name}{after}"))]
                    }
                    [comment] if !comment.has_own_line => {
                        let after = form.map_or(" ", |(_, after)| after.as_str());
                        let comment_start = comment.span.start as usize;
                        vec![
                            edit(mark, comment_start, format!("{gap}{name}{after}")),
                            edit(comment.span.end as usize, end, ""),
                        ]
                    }
                    _ => Put::new(part, new).edits(&name, Way::AsItIs).unwrap_or_default(),
                }
            }
            _ => Put::new(part, new).edits(&name, Way::AsItIs).unwrap_or_default(),
        };
        if !edits.is_empty() {
            self.edits.extend(edits);
            self.found
                .push((start, self.places.tree.alias(alias).to_string(), target));
        }
    }
}

/// Connects the aliases of a folded part with the anchors they came from. An alias that somebody wrote into the part has
/// no such anchor and is refused, because the part alone would be broken.
pub(crate) fn connect<'a>(expected: &mut Expected<'a>, part: &'a Tree<'a>, targets: &[(String, NodeId)]) -> Result<()> {
    let mut targets = targets.iter();
    for alias in part.anchors().unknown() {
        match targets.next().filter(|(name, _)| name == part.alias(*alias)) {
            Some((_, target)) => expected.lead(part, *alias, *target),
            None => return part.resolve(*alias).map(|_| ()),
        }
    }
    Ok(())
}
