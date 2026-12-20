//! The difference between two pieces of text, line by line.

/// A line and whether it is old, new or the same on both sides.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Line<'text> {
    Old(&'text str),
    New(&'text str),
    Same(&'text str),
    /// So many lines that are the same were left out.
    Skipped(usize),
}

/// Lines around a change that help to find it.
const AROUND: usize = 1;

/// Above this number of compared pairs the whole old text and the whole new text are shown.
const MOST_PAIRS: usize = 4_000_000;

pub(super) fn compare<'text>(old: &'text str, new: &'text str) -> Vec<Line<'text>> {
    let (old, new): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    let same_start = old.iter().zip(&new).take_while(|(old, new)| old == new).count();
    let rest = old.len().min(new.len()) - same_start;
    let ends = old.iter().rev().zip(new.iter().rev());
    let same_end = ends.take(rest).take_while(|(old, new)| old == new).count();
    let middle = |lines: &[&'text str]| -> Vec<&'text str> {
        let end = lines.len() - same_end;
        lines.get(same_start..end).unwrap_or_default().to_vec()
    };
    let mut lines: Vec<_> = old.iter().take(same_start).copied().map(Line::Same).collect();
    lines.extend(compare_middle(&middle(&old), &middle(&new)));
    lines.extend(old.iter().skip(old.len() - same_end).copied().map(Line::Same));
    shorten(lines)
}

/// The longest common lines stay, everything else is old or new.
fn compare_middle<'text>(old: &[&'text str], new: &[&'text str]) -> Vec<Line<'text>> {
    let all_old = old.iter().copied().map(Line::Old);
    let all_new = new.iter().copied().map(Line::New);
    if old.is_empty() || new.is_empty() || old.len().saturating_mul(new.len()) > MOST_PAIRS {
        return all_old.chain(all_new).collect();
    }
    // lengths[i][j] is the number of common lines behind i and j
    let mut lengths = vec![vec![0_u32; new.len() + 1]; old.len() + 1];
    let length = |lengths: &[Vec<u32>], i: usize, j: usize| {
        let row = lengths.get(i);
        row.and_then(|row| row.get(j)).copied().unwrap_or_default()
    };
    for (i, old_line) in old.iter().enumerate().rev() {
        for (j, new_line) in new.iter().enumerate().rev() {
            let best = if old_line == new_line {
                length(&lengths, i + 1, j + 1) + 1
            } else {
                length(&lengths, i + 1, j).max(length(&lengths, i, j + 1))
            };
            if let Some(place) = lengths.get_mut(i).and_then(|row| row.get_mut(j)) {
                *place = best;
            }
        }
    }
    let mut lines = Vec::with_capacity(old.len() + new.len());
    let (mut i, mut j) = (0, 0);
    loop {
        match (old.get(i), new.get(j)) {
            (Some(old_line), Some(new_line)) if old_line == new_line => {
                lines.push(Line::Same(old_line));
                (i, j) = (i + 1, j + 1);
            }
            (Some(old_line), other) if other.is_none() || length(&lengths, i + 1, j) >= length(&lengths, i, j + 1) => {
                lines.push(Line::Old(old_line));
                i += 1;
            }
            (_, Some(new_line)) => {
                lines.push(Line::New(new_line));
                j += 1;
            }
            _ => return lines,
        }
    }
}

/// Leaves out lines that are far from every change.
fn shorten(lines: Vec<Line>) -> Vec<Line> {
    let changes: Vec<_> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| !matches!(line, Line::Same(_)))
        .map(|(number, _)| number)
        .collect();
    let is_near = |number: usize| {
        let next = changes.partition_point(|change| *change < number);
        let before = next.checked_sub(1).and_then(|last| changes.get(last));
        let distances = [changes.get(next), before];
        distances
            .into_iter()
            .flatten()
            .any(|change| change.abs_diff(number) <= AROUND)
    };
    let mut short = Vec::new();
    for (number, line) in lines.into_iter().enumerate() {
        if is_near(number) {
            short.push(line);
        } else if let Some(Line::Skipped(count)) = short.last_mut() {
            *count += 1;
        } else {
            short.push(Line::Skipped(1));
        }
    }
    short
}

#[cfg(test)]
mod tests {
    use super::Line::{New, Old, Same, Skipped};
    use super::*;

    #[test]
    fn only_lines_near_a_change_are_shown() {
        assert_eq!(
            compare("a\nb\nc\nd\ne\n", "a\nb\nC\nd\ne\n"),
            [Skipped(1), Same("b"), Old("c"), New("C"), Same("d"), Skipped(1)]
        );
        assert_eq!(compare("", "a\nb"), [New("a"), New("b")]);
        assert_eq!(compare("a", ""), [Old("a")]);
        assert_eq!(compare("a\nb", "b\nc"), [Old("a"), Same("b"), New("c")]);
        assert_eq!(compare("a", "a"), [Skipped(1)]);
        assert_eq!(compare("x\nx", "x"), [Same("x"), Old("x")]);
    }

    #[test]
    fn very_long_texts_are_shown_whole() {
        let text = |word: &str| (0..3000).map(|number| format!("{word}{number}\n")).collect::<String>();
        assert_eq!(compare(&text("a"), &text("b")).len(), 6000);
    }
}
