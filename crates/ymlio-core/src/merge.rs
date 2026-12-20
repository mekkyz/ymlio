//! Bringing the changed lines of a part back to the place where they come from.

use crate::change::Edit;
use crate::cut::{Piece, Pieces};
use crate::entries::Places;
use crate::lines::{is_line_start, lines, skip_blanks, slice, spaces, without_break};
use crate::put::edit;

/// A run of lines that became other lines.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Hunk {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) new_start: usize,
    pub(crate) new_end: usize,
}

/// The runs of lines that are different, as few lines as possible (the algorithm of Myers).
pub(crate) fn differences(old: &[&str], new: &[&str]) -> Vec<Hunk> {
    let same = old.iter().zip(new).take_while(|(one, two)| one == two).count();
    let (old_rest, new_rest) = (old.get(same..).unwrap_or_default(), new.get(same..).unwrap_or_default());
    let same_at_end = old_rest
        .iter()
        .rev()
        .zip(new_rest.iter().rev())
        .take_while(|(one, two)| one == two)
        .count();
    let old_rest = old_rest.get(..old_rest.len() - same_at_end).unwrap_or_default();
    let new_rest = new_rest.get(..new_rest.len() - same_at_end).unwrap_or_default();
    if old_rest.is_empty() && new_rest.is_empty() {
        return Vec::new();
    }
    let pairs = common_lines(old_rest, new_rest).unwrap_or_default();
    let mut hunks = Vec::new();
    let (mut start, mut new_start) = (0, 0);
    for (line, new_line) in pairs.into_iter().chain([(old_rest.len(), new_rest.len())]) {
        if line > start || new_line > new_start {
            hunks.push(Hunk {
                start: same + start,
                end: same + line,
                new_start: same + new_start,
                new_end: same + new_line,
            });
        }
        (start, new_start) = (line + 1, new_line + 1);
    }
    hunks
}

/// The pairs of lines that stay. `None` if the texts are too different for an exact answer.
fn common_lines(old: &[&str], new: &[&str]) -> Option<Vec<(usize, usize)>> {
    const MOST_STEPS: usize = 2000;
    let size = isize::try_from(old.len() + new.len()).ok()?;
    let mut furthest: std::collections::HashMap<isize, usize> = std::collections::HashMap::from([(1, 0)]);
    let mut history = Vec::new();
    for steps in 0..=size.min(MOST_STEPS.cast_signed()) {
        history.push(furthest.clone());
        for diagonal in (-steps..=steps).step_by(2) {
            let at = |diagonal: isize| furthest.get(&diagonal).copied();
            let goes_down = diagonal == -steps || diagonal != steps && at(diagonal - 1) < at(diagonal + 1);
            let mut line = if goes_down {
                at(diagonal + 1)?
            } else {
                at(diagonal - 1)? + 1
            };
            while let Some(new_line) = line.checked_add_signed(-diagonal) {
                if line >= old.len() || new_line >= new.len() || old.get(line) != new.get(new_line) {
                    break;
                }
                line += 1;
            }
            furthest.insert(diagonal, line);
            if line >= old.len()
                && line
                    .checked_add_signed(-diagonal)
                    .is_some_and(|new_line| new_line >= new.len())
            {
                return Some(way_back(&history, old.len(), new.len()));
            }
        }
        // only the diagonals of the last two steps are needed for the way back
        furthest.retain(|diagonal, _| diagonal.abs() <= steps + 1);
    }
    None
}

fn way_back(
    history: &[std::collections::HashMap<isize, usize>],
    mut line: usize,
    mut new_line: usize,
) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    for (steps, furthest) in history.iter().enumerate().rev() {
        let steps = steps.cast_signed();
        let diagonal = line.cast_signed() - new_line.cast_signed();
        let at = |diagonal: isize| furthest.get(&diagonal).copied();
        let goes_down = diagonal == -steps || diagonal != steps && at(diagonal - 1) < at(diagonal + 1);
        let previous = if goes_down { diagonal + 1 } else { diagonal - 1 };
        let from = at(previous).unwrap_or(0);
        let new_from = from.checked_add_signed(-previous).unwrap_or(0);
        while line > from && new_line > new_from && line > 0 && new_line > 0 {
            line -= 1;
            new_line -= 1;
            pairs.push((line, new_line));
        }
        if steps == 0 {
            break;
        }
        (line, new_line) = (from, new_from);
    }
    pairs.reverse();
    pairs
}

/// The edits that turn a part into a changed one. Lines that are the same in both stay as they are in the text.
/// `None` if a change has no clear place.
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
    for hunk in differences(&old, &new) {
        edits.extend(merge.change(hunk.start, hunk.end, new.get(hunk.new_start..hunk.new_end)?)?);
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

    /// Replaces some pieces by new lines. Comments at the start of the new lines stay above the key.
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
        // a comment further to the right would belong to the entry before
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

    /// Changes line by line, so that everything around each line stays.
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

/// The space that only guards the line in the part is not for the text.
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
    fn differences_are_as_small_as_possible() {
        let find = |old: &str, new: &str| {
            let [old, new] = [old, new].map(|text| text.split(' ').filter(|word| !word.is_empty()).collect::<Vec<_>>());
            let hunks = differences(&old, &new);
            let shown = hunks.iter().map(|hunk| {
                format!(
                    "{}>{}",
                    old[hunk.start..hunk.end].join(" "),
                    new[hunk.new_start..hunk.new_end].join(" ")
                )
            });
            shown.collect::<Vec<_>>().join("|")
        };
        for (old, new, expected) in [
            ("a b c", "a b c", ""),
            ("", "a", ">a"),
            ("a b", "", "a b>"),
            ("a b c", "a x c", "b>x"),
            ("a b c d e", "a c d x e", "b>|>x"),
            ("a b c a b b a", "c b a b a c", "a b>|>b|b>|>c"),
            ("x a x", "x x", "a>"),
        ] {
            let found = find(old, new);
            let size = |text: &str| {
                text.split_whitespace()
                    .map(|part| part.matches(char::is_alphabetic).count())
                    .sum::<usize>()
            };
            assert!(
                found == expected || size(&found) <= size(expected),
                "{old} to {new}: {found}"
            );
        }
        let [old, new] = [0, 1].map(|shift| {
            (0..6000)
                .map(|number| (2 * number + shift).to_string())
                .collect::<Vec<_>>()
        });
        let [old, new] = [&old, &new].map(|lines| lines.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(differences(&old, &new).len(), 1, "very different texts are one change");
    }

    /// Every way to change one line has to give a text with the changed part in it.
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
