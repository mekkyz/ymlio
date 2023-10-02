//! Applies the changed lines of a part to the source.

use crate::change::Edit;
use crate::cut::{Piece, Pieces};
use crate::entries::Places;
use crate::lines::{is_line_start, lines, skip_blanks, slice, spaces, without_break};
use crate::put::edit;
use crate::sequence::changes;

/// The edits for a changed part. Unchanged lines stay as they are. `None` if a change has no clear position.
pub(crate) fn merge(places: &Places, pieces: &Pieces, before: &str, after: &str) -> Option<Vec<Edit>> {
    let ends_with_break = |text: &str| text.ends_with(['\n', '\r']);
    if ends_with_break(before) != ends_with_break(after) && !before.is_empty() && !after.is_empty() {
        return None;
    }
    let [old, new] = [before, after].map(|text| lines(text).map(without_break).collect::<Vec<_>>());
    if old.len() != pieces.list.len() {
        return None;
    }
    let merge = Merge { places, pieces };
    let mut edits = Vec::new();
    for change in changes(&old, &new) {
        edits.extend(merge.change(change.old.start, change.old.end, new.get(change.new)?)?);
    }
    Some(edits)
}

struct Merge<'a, 't> {
    places: &'a Places<'t>,
    pieces: &'a Pieces<'t>,
}

impl Merge<'_, '_> {
    fn piece(&self, index: usize) -> Option<&Piece<'_>> {
        self.pieces.list.get(index)
    }

    /// New comments above the value go above the key.
    fn change(&self, start: usize, end: usize, added: &[&str]) -> Option<Vec<Edit>> {
        let head = self.pieces.head;
        let count = leading_comments(added);
        let is_beside_key = self
            .piece(head)
            .is_some_and(|piece| !is_line_start(self.places.text, piece.source.start as usize));
        let goes_above = count > 0 && start == head && (is_beside_key || end == head && head > 0);
        if start >= head && !goes_above {
            return self.replace(start, end, added, false);
        }
        if end <= head && (!goes_above || count == added.len()) {
            return self.replace(start, end, added, true);
        }
        let (above, below) = added.split_at_checked(count)?;
        let mut edits = self.replace(start, end.min(head).max(start), above, true)?;
        edits.extend(self.replace(start.max(head), end.max(start).max(head), below, false)?);
        Some(edits)
    }

    fn replace(&self, start: usize, end: usize, added: &[&str], is_head: bool) -> Option<Vec<Edit>> {
        // a comment further right would belong to the entry before
        let trimmed: Vec<&str> = added.iter().map(|line| line.trim_start_matches([' ', '\t'])).collect();
        let added = if is_head { trimmed.as_slice() } else { added };
        if start == end {
            return if added.is_empty() {
                Some(Vec::new())
            } else {
                self.insert(start, added, is_head)
            };
        }
        let gone = self.pieces.list.get(start..end)?;
        if added.is_empty() {
            return self.remove_all(start, end);
        }
        if added.len() == gone.len() {
            return self.replace_each(start, added);
        }
        let is_torn = gone
            .windows(2)
            .any(|pair| matches!(pair, [one, two] if one.source.end != two.source.start));
        if is_torn || gone.iter().any(|piece| piece.is_loose) {
            return None;
        }
        let text = self.places.text;
        let (first, last) = (gone.first()?, gone.last()?);
        let mut written = String::new();
        for (index, line) in added.iter().enumerate() {
            if index > 0 {
                written.push_str(self.places.newline);
            }
            let line = if index == 0 { unguarded(first, line) } else { line };
            match gone.get(index).filter(|piece| !piece.line.is_empty()) {
                _ if line.is_empty() => {}
                Some(piece) => {
                    let start = piece.source.start as usize;
                    written.push_str(slice(text, start, start + piece.indent));
                }
                None if index > 0 || is_line_start(text, first.source.start as usize) => {
                    written.push_str(&spaces(self.column_for(is_head)));
                }
                None => {}
            }
            written.push_str(line);
        }
        if self.ends_with_break(last) {
            written.push_str(self.places.newline);
        }
        Some(vec![edit(
            first.source.start as usize,
            last.source.end as usize,
            written,
        )])
    }

    fn column_for(&self, is_head: bool) -> usize {
        if is_head {
            self.pieces.head_column
        } else {
            self.pieces.column
        }
    }

    fn ends_with_break(&self, piece: &Piece) -> bool {
        let end = piece.source.end as usize;
        !piece.source.is_empty() && is_line_start(self.places.text, end) && !piece.is_loose
    }

    /// Keeps what surrounds each line in the source.
    fn replace_each(&self, start: usize, added: &[&str]) -> Option<Vec<Edit>> {
        let mut edits = Vec::new();
        for (index, line) in added.iter().enumerate() {
            let piece = self.piece(start + index)?;
            if piece.is_loose && !line.starts_with('#') {
                return None;
            }
            if *line == piece.line {
                continue;
            }
            let source = without_break(self.places.tree.raw(piece.source));
            let from = piece.source.start as usize;
            let end = from + source.len();
            let is_head = start + index < self.pieces.head;
            let is_full_line = is_line_start(self.places.text, from);
            edits.push(if line.is_empty() {
                edit(from, end, "")
            } else if piece.line.is_empty() && is_full_line {
                edit(from, end, spaces(self.column_for(is_head)) + line)
            } else {
                edit(from + piece.indent, end, unguarded(piece, line))
            });
        }
        Some(edits)
    }

    fn remove_all(&self, start: usize, end: usize) -> Option<Vec<Edit>> {
        let gone = self.pieces.list.get(start..end)?;
        let remove = |piece: &Piece| {
            if piece.is_loose {
                return Some(self.places.removal(piece.source, 0));
            }
            let is_whole_line =
                is_line_start(self.places.text, piece.source.start as usize) && self.ends_with_break(piece);
            is_whole_line.then(|| edit(piece.source.start as usize, piece.source.end as usize, ""))
        };
        gone.iter().map(remove).collect()
    }

    fn insert(&self, at: usize, added: &[&str], is_head: bool) -> Option<Vec<Edit>> {
        let newline = self.places.newline;
        let mut written = String::new();
        for line in added {
            if !line.is_empty() {
                written.push_str(&spaces(self.column_for(is_head)));
            }
            written.push_str(line);
            written.push_str(newline);
        }
        let before = at
            .checked_sub(1)
            .filter(|_| is_head || at > self.pieces.head)
            .and_then(|index| self.piece(index));
        let next = self.piece(at).map(|piece| piece.source.start as usize);
        if let Some(before) = before
            && self.ends_with_break(before)
        {
            let place = before.source.end as usize;
            return Some(vec![edit(place, place, written)]);
        }
        if is_head {
            return self.pieces.above.map(|place| vec![edit(place, place, written)]);
        }
        if let Some(next) = next.filter(|next| is_line_start(self.places.text, *next)) {
            return Some(vec![edit(next, next, written)]);
        }
        let end = before?.source.end as usize;
        let without_last = written.strip_suffix(newline)?;
        (end == self.places.text.len()).then(|| vec![edit(end, end, format!("{newline}{without_last}"))])
    }
}

/// Removes the space that only protects the line in the part.
fn unguarded<'l>(piece: &Piece, line: &'l str) -> &'l str {
    if piece.is_guarded {
        line.strip_prefix(' ').unwrap_or(line)
    } else {
        line
    }
}

fn leading_comments(added: &[&str]) -> usize {
    let mut count = 0;
    for (index, line) in added.iter().enumerate() {
        match line.as_bytes().get(skip_blanks(line, 0)) {
            None => {}
            Some(b'#') => count = index + 1,
            Some(_) => return count,
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change::apply;
    use crate::cut::Cutter;
    use crate::parse;

    #[test]
    fn changed_lines_find_their_place() {
        let text = "# file\na:  1\n\nb: # beside\n  # above\n  c:   'x'   # one\n\n  d: |\n     two\n\n     three\n  # below\ne: ...\n";
        let tree = parse(text).valid().unwrap();
        let places = Places::new(&tree);
        let root = tree.documents()[0].root.unwrap();
        let entries = places.entries(root);
        let mut tried = 0;
        for index in 0..entries.len() {
            let part = Cutter::new(&places).entry(&entries, index).unwrap();
            let old: Vec<_> = part.text.split_inclusive('\n').collect();
            for line in 0..old.len() {
                let changes = [
                    vec![],
                    vec!["# new\n", old[line]],
                    vec![old[line], "# new\n"],
                    vec!["z: 1\n"],
                    vec!["z: 1\n", "y: 2\n"],
                ];
                for change in changes {
                    let after = [&old[..line], &change, &old[line + 1..]].concat().concat();
                    if !parse(&after).problems().is_empty() {
                        continue;
                    }
                    let Some(edits) = merge(&places, &part.pieces, &part.text, &after) else {
                        continue;
                    };
                    let changed = apply(text, &edits).unwrap();
                    let tree = parse(&changed);
                    if !tree.problems().is_empty() {
                        continue;
                    }
                    let places = Places::new(&tree);
                    let entries = places.entries(tree.documents()[0].root.unwrap());
                    if entries.len() == 3
                        && let Ok(again) = Cutter::new(&places).entry(&entries, index)
                        && again.text == after
                    {
                        tried += 1;
                    }
                }
            }
        }
        assert!(tried > 30, "only {tried} changes came back as they were");
    }
}
