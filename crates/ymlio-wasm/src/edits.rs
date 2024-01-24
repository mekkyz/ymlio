//! The difference between two texts as edits, so that an editor keeps the cursor and the rest of the file.

use crate::answers::line_starts;
use crate::json::{list, raw};
use crate::units::Units;
use std::ops::Range;
use ymlio_core::preview::Preview;
use ymlio_core::{Edit, Span, apply};

/// Edits as `[start, end, text]`.
pub(crate) fn show(edits: &[Edit], units: &Units) -> String {
    let place = |at: u32| units.at(at as usize).to_string();
    list(
        edits
            .iter()
            .map(|edit| list([place(edit.span.start), place(edit.span.end), raw(&edit.text)])),
    )
}

/// Small edits that make `after` out of `before`.
pub(crate) fn between(before: &str, after: &str) -> Vec<Edit> {
    let (old_starts, new_starts) = (line_starts(before), line_starts(after));
    let bytes = |starts: &[usize], text: &str, lines: &Range<usize>| {
        let at = |line: usize| starts.get(line).copied().unwrap_or(text.len());
        at(lines.start)..at(lines.end)
    };
    let hunks = Preview::new(before, after, 0).hunks.into_iter();
    let edits = hunks.map(|hunk| {
        let old = bytes(&old_starts, before, &hunk.old);
        let new = bytes(&new_starts, after, &hunk.new);
        shortest(before, old, after.get(new).unwrap_or_default())
    });
    let edits: Vec<Edit> = edits.collect();
    match apply(before, &edits) {
        Ok(text) if text == after => edits,
        _ => vec![shortest(before, 0..before.len(), after)],
    }
}

/// Leaves out what is the same at the start and at the end.
fn shortest(text: &str, range: Range<usize>, new: &str) -> Edit {
    let old = text.get(range.clone()).unwrap_or_default();
    let same = |pairs: &mut dyn Iterator<Item = (char, char)>| -> usize {
        let same = pairs.take_while(|(one, two)| one == two);
        same.map(|(one, _)| one.len_utf8()).sum()
    };
    let start = same(&mut old.chars().zip(new.chars()));
    let (old_rest, new_rest) = (
        old.get(start..).unwrap_or_default(),
        new.get(start..).unwrap_or_default(),
    );
    let end = same(&mut old_rest.chars().rev().zip(new_rest.chars().rev()));
    Edit {
        span: Span::new(range.start + start, range.end - end),
        text: new_rest.get(..new_rest.len() - end).unwrap_or_default().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_touch_only_what_differs() {
        let shown = |before: &str, after: &str| {
            let edits = between(before, after);
            assert_eq!(apply(before, &edits).unwrap(), after);
            show(&edits, &Units::new(before))
        };
        assert_eq!(shown("ü: 1\nb: nginx\n", "ü: 1\nb: caddy\n"), r#"[[8,13,"caddy"]]"#);
        assert_eq!(
            shown("a: 1\r\nb: 2\r\nc: 3\r\n", "a: 5\r\nb: 2\r\nc: 3\r\nd: 4\r\n"),
            r#"[[3,4,"5"],[18,18,"d: 4\r\n"]]"#
        );
        assert_eq!(shown("a: 1\nb: 2\n", "b: 2\n"), r#"[[0,5,""]]"#);
        assert_eq!(shown("a: 1", "a: 1\nb: 2\n"), r#"[[4,4,"\nb: 2\n"]]"#);
        assert_eq!(shown("a: 1\n", "a: 1\n"), "[]");
        assert_eq!(shown("", "a"), r#"[[0,0,"a"]]"#);
    }
}
