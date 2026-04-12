//! Writes changed parts into the text.

use crate::change::{Edit, apply};
use crate::combine::without_blank_ends;
use crate::cut::{Cut, Cutter, Pieces};
use crate::editor::{adapted_breaks, check_value, put_edits};
use crate::entries::Places;
use crate::expected::{Checked, Expected, Item};
use crate::fold::{Folded, connect, fold};
use crate::lines::{
    count_breaks, count_spaces, is_blank_line, is_line_start, lines, move_left, next_line, skip_blanks, slice,
    without_break,
};
use crate::merge::merge;
use crate::plan::{Mark, PlannedFile};
use crate::problem::{Problem, Result};
use crate::put::{Put, Value, WAYS, comment_in_brackets, edit, no_way, text_in_brackets};
use crate::split::{SplitOptions, filled_documents, path_of_text, plan};
use crate::template;
use crate::text::{BYTE_ORDER_MARK, Span};
use crate::tree::{Kind, NodeId, Style, Token, TokenKind, Tree};
use crate::write::{
    Spot, double_quoted, double_quoted_lines, is_unsafe, literal, parse_plain, quoted_if_needed, single_quoted,
};
use std::collections::{HashMap, HashSet};

pub(super) struct ChangedPart<'p, 't> {
    /// The index in the plan.
    index: usize,
    pub(super) file: &'p PlannedFile,
    old: NodeId,
    cut: Option<&'p Cut<'t>>,
    /// The file content in the form that a split would produce.
    pub(super) wanted: String,
    /// The same with aliases restored, for YAML.
    folded: Folded,
    /// Only the layout differs, not the data or the comments.
    pub(super) is_layout_only: bool,
}

/// `None` if nothing changed, not even the layout.
pub(super) fn changed_part<'p, 't>(
    places: &Places<'t>,
    index: usize,
    file: &'p PlannedFile,
    cut: Option<&'p Cut<'t>>,
    given: &str,
) -> Result<Option<ChangedPart<'p, 't>>> {
    let source = &file.part;
    match file.mark {
        Some(Mark::Import) => {
            let message = "the file was changed, but its text comes from another file (__IMPORT)";
            return Err(Problem::new("import", message, "change that one"));
        }
        Some(Mark::Raw) => {
            let old = template::target(places, source.document, &path_of_text(&source.path, Mark::Raw))?.value;
            let folded = Folded {
                text: given.to_string(),
                targets: Vec::new(),
            };
            return Ok(Some(ChangedPart {
                index,
                file,
                old,
                cut: None,
                wanted: given.into(),
                folded,
                is_layout_only: false,
            }));
        }
        None => {}
    }
    if adapted_breaks(given, places.newline) == source.text {
        return Ok(None);
    }
    let keeps_directives = source.path.is_empty() && places.has_directives(source.document);
    let mut wanted = normal_part(places, given, source.path.is_empty(), keeps_directives)?;
    if keeps_directives && source.document > 0 {
        wanted = without_first_end_marks(&wanted)?;
    }
    let wanted = with_same_end(&source.text, wanted);
    if wanted == source.text {
        return Ok(None);
    }
    // the first --- goes with the lines with % above it
    let loses_mark = source.document == 0 && places.has_directives(0);
    let document = places.tree.documents().get(source.document);
    let keeps_mark = !loses_mark && document.is_some_and(|document| document.has_start_mark);
    let is_gone = || wanted.is_empty() || !keeps_mark && parse_plain(&wanted).first_root().is_none();
    if source.path.is_empty() && is_gone() {
        let message = "there is no value in the file, but a document needs one";
        return Err(Problem::new(
            "empty-document",
            message,
            "write null, or delete the file if the document should go",
        ));
    }
    let Some(old) = cut.and_then(|cut| cut.value) else {
        return Err(no_way());
    };
    let is_layout_only = {
        let (before, after) = (parse_plain(&source.text), parse_plain(&wanted));
        Expected::like(&Places::new(&before)).check(&after).is_ok()
    };
    let folded = match cut {
        Some(cut) => fold(places, old, cut, &wanted)?,
        None => return Err(no_way()),
    };
    Ok(Some(ChangedPart {
        index,
        file,
        old,
        cut,
        wanted,
        folded,
        is_layout_only,
    }))
}

/// Between two documents the comments above such a `...` would belong to the first one.
fn without_first_end_marks(value: &str) -> Result<String> {
    let tree = parse_plain(value);
    let start = tree.documents().first().map_or(0, |document| document.span.start);
    let marks = tree.tokens().iter();
    let marks = marks.filter(|token| token.kind == TokenKind::DocumentEnd && token.span.start < start);
    let removal = |mark: &Token| {
        let (start, end) = (mark.span.start as usize, mark.span.end as usize);
        let end = if is_blank_line(value, end) {
            next_line(value, end)
        } else {
            skip_blanks(value, end)
        };
        edit(start, end, "")
    };
    apply(value, &marks.map(removal).collect::<Vec<_>>())
}

/// Only if that does not change the value.
fn at_first_column(value: String) -> String {
    let full_lines = lines(&value).filter(|line| !is_blank_line(line, 0));
    let column = full_lines.map(|line| count_spaces(line, 0)).min().unwrap_or(0);
    let moved = move_left(&value, column, true);
    if moved == value {
        return value;
    }
    let (before, after) = (parse_plain(&value), parse_plain(&moved));
    let is_same = Expected::like(&Places::new(&before)).check(&after).is_ok();
    if is_same { moved } else { value }
}

/// Drops the last line break if the part has none and it makes no difference.
fn with_same_end(part: &str, wanted: String) -> String {
    if part.is_empty() || part.ends_with(['\n', '\r']) {
        return wanted;
    }
    let Some(short) = wanted.strip_suffix('\n') else {
        return wanted;
    };
    let short = short.strip_suffix('\r').unwrap_or(short);
    let (before, after) = (parse_plain(&wanted), parse_plain(short));
    let places = Places::new(&before);
    let is_same = Expected::like(&places).check(&after).is_ok() && !Places::new(&after).ends_with_open_line();
    if is_same { short.to_string() } else { wanted }
}

/// Uses the line breaks of the surrounding text and drops `---` and blank lines at the ends.
pub(super) fn normal_part(places: &Places, text: &str, is_document: bool, keeps_directives: bool) -> Result<String> {
    let text = adapted_breaks(text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text), places.newline);
    let tree = parse_plain(&text);
    tree.check()?;
    let part = Places::new(&tree);
    let filled = filled_documents(&part);
    if filled.len() > 1 {
        let message = "the text has several documents, only one is possible here";
        return Err(Problem::new("several-documents", message, "remove the lines with ---"));
    }
    if let Some(problem) = tree.unknown_aliases().into_iter().next() {
        return Err(problem);
    }
    let is_mark = |kind: TokenKind| matches!(kind, TokenKind::DocumentStart | TokenKind::DocumentEnd);
    let has_marks = tree.tokens().iter().any(|token| is_mark(token.kind));
    let is_plain = !has_marks && tree.documents().len() <= 1;
    let keeps_marks = keeps_directives && !tree.documents().is_empty();
    let value = match filled.first() {
        Some(number) if !is_plain && !keeps_marks => Cutter::new(&part).value_of_document(*number)?.text,
        None if !is_plain => String::new(),
        _ => text.clone(),
    };
    let value = without_blank_ends(&value, places.newline);
    Ok(if is_document { value } else { at_first_column(value) })
}

/// A change behind an alias would change the anchor.
pub(super) fn check_aliases_around(places: &Places, changed: &[ChangedPart]) -> Result<()> {
    let mut known = HashSet::new();
    for part in changed {
        let source = &part.file.part;
        let Some((around, _)) = source.path.split_last() else {
            continue;
        };
        if !known.insert((source.document, around.clone())) {
            continue;
        }
        let found = template::target(places, source.document, &around)?;
        if places.node(found.value).kind == Kind::Alias {
            return Err(template::comes_from_alias(places, found.value, &source.path));
        }
    }
    Ok(())
}

/// Names the anchor that has to stay in a file.
pub(super) fn check_lost_anchors(places: &Places, changed: &[ChangedPart]) -> Result<()> {
    let tree = places.tree;
    if tree.anchors().are_unused() {
        return Ok(());
    }
    // the parts are in source order
    let part_of = |id: NodeId| {
        let outer = tree.node(id).outer();
        let next = changed.partition_point(|part| places.node(part.old).outer().end < outer.end);
        let part = changed
            .get(next)
            .filter(|part| places.node(part.old).outer().contains(outer));
        part.filter(|part| part.file.mark.is_none())
    };
    let mut names: HashMap<NodeId, HashSet<String>> = HashMap::new();
    for root in tree.roots() {
        for alias in tree.below(root) {
            let Some(part) = tree.anchors().target(alias).and_then(part_of) else {
                continue;
            };
            if part_of(alias).is_some_and(|other| other.old == part.old) {
                continue;
            }
            let name = tree.alias(alias);
            let names = names
                .entry(part.old)
                .or_insert_with(|| parse_plain(&part.wanted).anchor_names().map(str::to_string).collect());
            if !names.contains(name) {
                let place = tree.place_of(alias);
                let message = format!(
                    "{}: the anchor &{name} is gone, but line {} uses it",
                    part.file.name, place.line
                );
                return Err(Problem::new("lost-anchor", message, "put it back").at(place));
            }
        }
    }
    Ok(())
}

pub(super) struct AllPut {
    pub(super) text: String,
    pub(super) checked: Checked,
    /// One list per part.
    pub(super) edits: Vec<Vec<Edit>>,
    /// A split would give exactly the same files again.
    pub(super) is_exact: bool,
}

/// Tries the nicest way for all parts at once first.
pub(super) fn put_all(places: &Places, changed: &[ChangedPart], split: &SplitOptions) -> Result<AllPut> {
    let nicest: Vec<_> = changed
        .iter()
        .map(|part| {
            (0..WAY_COUNT)
                .find_map(|way| part.edits(places, way).ok())
                .unwrap_or_default()
        })
        .collect();
    let all: Vec<usize> = (0..changed.len()).collect();
    let first = prove_all(places, changed, &all, &nicest);
    let mut exact = vec![false; changed.len()];
    if let Ok((text, checked)) = &first {
        let tree = parse_plain(text);
        let after = Places::new(&tree);
        if let Ok(planned) = plan(&after, split) {
            let files = planned.plan.files();
            let is_exact = |part: &ChangedPart| files.get(part.index).is_some_and(|file| file.part.text == part.wanted);
            exact = changed.iter().map(is_exact).collect();
        }
        if exact.iter().all(|is_exact| *is_exact) {
            return Ok(AllPut {
                text: text.clone(),
                checked: *checked,
                edits: nicest,
                is_exact: true,
            });
        }
    }
    let mut chosen = Vec::new();
    for (index, part) in changed.iter().enumerate() {
        if exact.get(index) == Some(&true) {
            chosen.push(nicest.get(index).cloned().unwrap_or_default());
            continue;
        }
        chosen.push(
            best_way(places, changed, index)
                .map_err(|problem| problem.during(format!("{} cannot be put back", part.file.name)))?,
        );
    }
    // each part is right alone, but an alias can follow the change of another one
    let (text, checked) = prove_all(places, changed, &all, &chosen)?;
    Ok(AllPut {
        text,
        checked,
        edits: chosen,
        is_exact: false,
    })
}

/// Prefers the exact file, then the same data with all comments, then the same data.
fn best_way(places: &Places, changed: &[ChangedPart], index: usize) -> Result<Vec<Edit>> {
    let Some(part) = changed.get(index) else {
        return Err(no_way());
    };
    let (mut whole, mut good, mut first_problem) = (None, None, None);
    for way in 0..2 * WAY_COUNT {
        let proven = part.edits(places, way).and_then(|edits| {
            let mut alone = vec![Vec::new(); changed.len()];
            if let Some(own) = alone.get_mut(index) {
                own.clone_from(&edits);
            }
            Ok((prove_all(places, changed, &[index], &alone)?.0, edits))
        });
        match proven {
            Ok((text, edits)) => {
                let tree = parse_plain(&text);
                let after = Places::new(&tree);
                let cut = part.cut_from(&after);
                if cut.as_ref() == Some(&part.wanted) {
                    return Ok(edits);
                }
                if whole.is_none() && cut.is_some_and(|cut| part.has_all_of(&cut)) {
                    whole = Some(edits.clone());
                }
                good = good.or(Some(edits));
            }
            Err(problem) if problem.code == "no-way" => {}
            Err(problem) => first_problem = first_problem.or(Some(problem)),
        }
    }
    if part.is_layout_only {
        return Ok(Vec::new());
    }
    whole.or(good).ok_or_else(|| first_problem.unwrap_or_else(no_way))
}

fn prove_all(
    places: &Places,
    changed: &[ChangedPart],
    wanted: &[usize],
    edits: &[Vec<Edit>],
) -> Result<(String, Checked)> {
    let trees: Vec<_> = changed.iter().map(ChangedPart::value_tree).collect();
    let trees: Vec<_> = trees.iter().map(|text| parse_plain(text)).collect();
    let mut expected = Expected::like(places);
    expected.inner_anchors_move = true;
    for index in wanted {
        let (Some(part), Some(tree)) = (changed.get(*index), trees.get(*index)) else {
            continue;
        };
        expected.replace(part.old, Item::whole(tree));
        if part.file.mark.is_some() {
            continue;
        }
        connect(&mut expected, tree, &part.folded.targets)?;
        let range = part.comment_range(places);
        let gone = places
            .comments_between(range.start as usize, range.end as usize)
            .iter()
            .map(|comment| comment.span);
        expected.drop_comments(places, gone);
        let content_end = places.end_of_content(part.old).min(range.end as usize);
        expected.areas.push(Span::new(range.start as usize, content_end));
        expected.comments.extend(tree.comment_texts());
    }
    expected.prove(places, &edits.concat())
}

/// Way 0 goes line by line. After all ways they repeat with trailing comments indented.
const WAY_COUNT: usize = 1 + WAYS.len();

impl ChangedPart<'_, '_> {
    fn value_tree(&self) -> String {
        if self.file.mark.is_none() {
            self.folded.text.clone()
        } else {
            double_quoted(&self.wanted)
        }
    }

    fn comment_range(&self, places: &Places) -> Span {
        match places.entry_of(self.old) {
            Some(entry) => places.comment_range(&places.entries(entry.owner), entry.index),
            None => places.region(self.file.part.document).span,
        }
    }

    fn edits(&self, places: &Places, way: usize) -> Result<Vec<Edit>> {
        let Some(way) = way.checked_sub(1) else {
            return self.line_edits(places).ok_or_else(no_way);
        };
        if way + 1 >= WAY_COUNT {
            let text = with_deeper_end(&self.folded.text).filter(|_| self.file.mark.is_none());
            return self.whole_edits(places, text.ok_or_else(no_way)?, (way + 1) % WAY_COUNT);
        }
        if self.file.mark.is_some() {
            return self.text_edits(places, way);
        }
        let is_in_brackets = places.is_in_brackets(self.old);
        if is_in_brackets {
            self.flow_edits(places, way)
        } else {
            self.whole_edits(places, self.folded.text.clone(), way)
        }
    }

    fn line_edits(&self, places: &Places) -> Option<Vec<Edit>> {
        if self.file.mark.is_some() {
            return self.text_line_edits(places);
        }
        let cut = self.cut?;
        let tree = parse_plain(&self.folded.text);
        let root = tree.first_root();
        let is_block = root.is_some_and(|root| tree.node(root).style == Style::Block);
        if is_block != places.is_block_collection(self.old) || !self.fits_as_it_is(places, &tree) {
            return None;
        }
        let source = &self.file.part;
        let had_mark = source.document > 0 && source.path.is_empty() && places.has_directives(source.document);
        if had_mark && !tree.documents().first().is_some_and(|document| document.has_start_mark) {
            // it separates the documents, also without the lines with %
            let text = format!("---{}{}", places.newline, self.folded.text);
            return merge(places, &cut.pieces, &cut.with_aliases, &text);
        }
        merge(places, &cut.pieces, &cut.with_aliases, &self.folded.text)
    }

    /// False if the value has to be written differently in brackets.
    fn fits_as_it_is(&self, places: &Places, value: &Tree) -> bool {
        if !places.is_in_brackets(self.old) {
            return true;
        }
        let value = Places::new(value);
        let value = Value::new(&value);
        value.root.is_none_or(|root| {
            let node = value.places.node(root);
            let is_only_anchor = node.style == Style::Empty && node.tag.is_none();
            let text = slice(value.places.text, value.places.start(root), value.places.end(root));
            is_only_anchor || text_in_brackets(&value).is_ok_and(|written| written == text)
        })
    }

    /// For block text after `|`.
    fn text_line_edits(&self, places: &Places) -> Option<Vec<Edit>> {
        let (text, old) = (places.text, self.old);
        let header = slice(text, places.node(old).span.start as usize, places.header_end(old));
        let (start, end) = (next_line(text, places.header_end(old)), places.end(old));
        if places.node(old).style != Style::Literal
            || header.contains(|mark: char| mark.is_ascii_digit())
            || start >= end
        {
            return None;
        }
        let column = places.node(old).indent as usize;
        let mut pieces = Pieces {
            column,
            ..Pieces::default()
        };
        pieces.add_text_lines(places, start, end);
        merge(places, &pieces, &self.file.part.text, &self.wanted)
    }

    /// For text below `__RAW`. The old style comes first.
    fn text_edits(&self, places: &Places, way: usize) -> Result<Vec<Edit>> {
        let old = places.node(self.old);
        let is_in_brackets = places.is_in_brackets(self.old);
        let mut styles = if count_breaks(&self.wanted) == 0 || is_in_brackets {
            let plain = quoted_if_needed(&self.wanted, Spot::Brackets);
            let first = if old.style == Style::Single && !self.wanted.contains(is_unsafe) {
                single_quoted(&self.wanted)
            } else {
                plain
            };
            vec![first, double_quoted(&self.wanted)]
        } else {
            vec![literal(&self.wanted), double_quoted_lines(&self.wanted)]
        };
        if old.style == Style::Double {
            styles.reverse();
        }
        let holds = |written: &&String| {
            let tree = parse_plain(written);
            let root = tree.first_root();
            tree.problems().is_empty() && root.is_some_and(|root| tree.value(root) == self.wanted)
        };
        let Some(written) = styles.iter().find(holds) else {
            let message = "this text has characters that YAML cannot hold";
            return Err(Problem::new("wrong-character", message, "leave them out"));
        };
        let value = adapted_breaks(written, places.newline);
        let way = WAYS.get(way).copied().ok_or_else(no_way)?;
        put_edits(&Put::new(places, self.old), &value, way)
    }

    /// Comments cannot change inside `{ }` or `[ ]`.
    fn flow_edits(&self, places: &Places, way: usize) -> Result<Vec<Edit>> {
        let tree = parse_plain(&self.folded.text);
        let value = Places::new(&tree);
        let range = self.comment_range(places);
        let old = places.comments_between(range.start as usize, range.end as usize).iter();
        let mut old: Vec<_> = old.map(|comment| places.comment_text(comment)).collect();
        let mut new: Vec<_> = value.tree.comment_texts().collect();
        old.sort_unstable();
        new.sort_unstable();
        if old != new {
            return Err(comment_in_brackets());
        }
        let text = value
            .root(0)
            .map_or("", |root| slice(value.text, value.start(root), value.end(root)));
        let way = WAYS.get(way).copied().ok_or_else(no_way)?;
        Put::new(places, self.old).edits(text, way)
    }

    /// Comments above the key stay if they are the same.
    fn whole_edits(&self, places: &Places, mut value: String, way: usize) -> Result<Vec<Edit>> {
        let pieces = &self.cut.ok_or_else(no_way)?.pieces;
        let head = pieces.list.get(..pieces.head).unwrap_or_default();
        // the comments behind an empty value go with it
        let start = places.start(self.old);
        let count = head.partition_point(|piece| (piece.source.start as usize) < start);
        let head = head.get(..count).unwrap_or_default();
        let mut edits = Vec::new();
        let new_lines: Vec<_> = lines(&value).map(without_break).collect();
        let is_kept = head.len() <= new_lines.len()
            && head
                .iter()
                .zip(&new_lines)
                .all(|(piece, line)| !piece.is_loose && piece.line == *line);
        if is_kept {
            let length: usize = lines(&value).take(head.len()).map(str::len).sum();
            value = value.split_off(length);
        } else {
            for piece in head {
                let source = piece.source;
                edits.push(if piece.is_loose {
                    places.removal(source, 0)
                } else if is_line_start(places.text, source.end as usize) {
                    edit(source.start as usize, source.end as usize, "")
                } else {
                    return Err(no_way());
                });
            }
        }
        check_value(&parse_plain(&value), "")?;
        let range = self.comment_range(places);
        let content_end = places.end_of_content(self.old);
        let mut area_end = places.end(self.old);
        for comment in places.comments_between(area_end, range.end as usize) {
            if comment.span.start as usize >= content_end {
                edits.push(places.removal(comment.span, 0));
            } else {
                area_end = comment.span.end as usize;
            }
        }
        let way = WAYS.get(way).copied().ok_or_else(no_way)?;
        let put = Put {
            area_end: Some(area_end),
            ..Put::new(places, self.old)
        };
        edits.extend(put_edits(&put, &value, way)?);
        Ok(edits)
    }

    fn cut_from(&self, after: &Places) -> Option<String> {
        let source = &self.file.part;
        if let Some(mark) = self.file.mark {
            let found = after.tree.find(source.document, &path_of_text(&source.path, mark));
            return found.ok().map(|found| after.tree.value(found.value).into_owned());
        }
        let found = after.tree.find(source.document, &source.path).ok()?;
        let cut = Cutter::new(after).found(source.document, &found);
        cut.ok().map(|cut| cut.text)
    }

    fn has_all_of(&self, cut: &str) -> bool {
        let (wanted, found) = (parse_plain(&self.wanted), parse_plain(cut));
        Expected::like(&Places::new(&wanted)).check(&found).is_ok()
    }
}

/// Indents comments after a list, because in the column of an unindented list they would belong to the next key.
fn with_deeper_end(value: &str) -> Option<String> {
    let tree = parse_plain(value);
    let places = Places::new(&tree);
    let list = places.root(0).filter(|root| places.node(*root).kind == Kind::List)?;
    let end = next_line(value, places.end_without_break(list));
    let (before, behind) = value.split_at_checked(end)?;
    let moved: String = lines(behind)
        .map(|line| {
            if line.starts_with('#') {
                format!("  {line}")
            } else {
                line.to_string()
            }
        })
        .collect();
    (moved != behind).then(|| format!("{before}{moved}"))
}
