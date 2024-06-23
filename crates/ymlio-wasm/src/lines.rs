//! Where the parts of a plan are in the whole file.

use std::collections::HashMap;
use ymlio_core::text::Lines;
use ymlio_core::{Part, Plan, Span, Tree};

/// The first and the last line, counted from 1.
pub(crate) type Range = (usize, usize);

/// The lines of every file of a plan, with the comments that go with it.
pub(crate) fn lines(tree: &Tree, plan: &Plan) -> Vec<Range> {
    let words: Vec<&str> = tree.text().lines().map(str::trim).collect();
    let starts = Lines::new(tree.text());
    let entries = entries(tree, plan);
    let files = plan.files().iter();
    files
        .map(|file| {
            let range = lines_of(tree, &starts, span(tree, &entries, &file.part));
            with_comments(&words, &file.part, range)
        })
        .collect()
}

/// From the first line of a span to the last one that is not empty.
pub(crate) fn lines_of(tree: &Tree, starts: &Lines, span: Span) -> Range {
    let text = tree.text().get(..span.end as usize).unwrap_or_default();
    let first = starts.line(span.start as usize);
    (first, starts.line(text.trim_end().len()).max(first))
}

/// The entries next to the first part by the start of their value. Looking for each path would take too long.
fn entries(tree: &Tree, plan: &Plan) -> HashMap<u32, Span> {
    let first = plan.files().iter().find(|file| !file.part.path.is_empty());
    let found = first.and_then(|file| tree.find(file.part.document, &file.part.path).ok());
    let owner = found.and_then(|found| tree.parent(found.value));
    let entries = owner.into_iter().flat_map(|owner| tree.entries(owner));
    let list = owner.filter(|owner| tree.entries(*owner).next().is_none());
    let items = list.into_iter().flat_map(|list| tree.children(list));
    let items = items.map(|item| (item, item));
    let entries = entries.chain(items).flat_map(|(key, value)| {
        let entry = around(tree.node(key).outer(), tree.node(value).outer());
        [tree.node(value).outer_start, tree.node(value).span.start].map(|start| (start, entry))
    });
    entries.collect()
}

fn around(key: Span, value: Span) -> Span {
    Span {
        start: key.start.min(value.start),
        end: key.end.max(value.end),
    }
}

/// From the key to the end of the value, or a whole document without the comments above it.
fn span(tree: &Tree, entries: &HashMap<u32, Span>, part: &Part) -> Span {
    if part.path.is_empty() {
        let Some(document) = tree.documents().get(part.document) else {
            return Span::default();
        };
        let start = document.root.map(|root| tree.node(root).outer_start);
        return Span {
            start: start.unwrap_or(document.span.start),
            ..document.span
        };
    }
    let start = Span::new(part.place.offset, 0).start;
    entries.get(&start).copied().unwrap_or_else(|| {
        let found = tree.find(part.document, &part.path);
        found.map_or(Span::default(), |found| {
            let value = tree.node(found.value).outer();
            around(found.key.map_or(value, |key| tree.node(key).outer()), value)
        })
    })
}

fn with_comments(words: &[&str], part: &Part, (mut first, mut last): Range) -> Range {
    let line = |number: usize| words.get(number - 1).copied().unwrap_or_default();
    let comments = |lines: &mut dyn Iterator<Item = &str>| {
        let lines = lines.map(str::trim);
        let open = lines.take_while(|line| line.is_empty() || line.starts_with('#'));
        open.filter(|line| !line.is_empty()).count()
    };
    for _ in 0..comments(&mut part.text.lines()) {
        match (1..first).rev().find(|number| !line(*number).is_empty()) {
            Some(number) if line(number).starts_with('#') => first = number,
            _ => break,
        }
    }
    for _ in 0..comments(&mut part.text.lines().rev()) {
        match (last + 1..=words.len()).find(|number| !line(*number).is_empty()) {
            Some(number) if line(number).starts_with('#') => last = number,
            _ => break,
        }
    }
    (first, last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ymlio_core::{Path, SplitOptions, parse};

    fn found(text: &str, at: &str) -> Vec<Range> {
        let (tree, at): (_, Path) = (parse(text), at.parse().unwrap());
        let options = SplitOptions {
            at: Some(&at),
            ..SplitOptions::default()
        };
        lines(&tree, &tree.plan_split(&options).unwrap())
    }

    #[test]
    fn a_part_goes_from_its_key_to_the_last_line_of_its_value() {
        assert_eq!(
            found("a: 1\nb:\n  c: 2\n  d: 3\n\n\ne: |\n  x\n\nf: 1\n", ""),
            [(1, 1), (2, 4), (7, 8), (10, 10)]
        );
        assert_eq!(found("s:\n  - a: 1\n    b: 2\n  - c\n", "s"), [(2, 3), (4, 4)]);
        assert_eq!(found("s: {a: 1, b: [2,\n  3]}\n", "s"), [(1, 1), (1, 2)]);
        assert_eq!(found("a: &x\n  b: 1\nc: *x\n", ""), [(1, 2), (3, 3)]);
    }

    #[test]
    fn comments_that_go_with_a_part_belong_to_its_lines() {
        assert_eq!(
            found("# top\n\n# one\na: 1\n# two\nb:\n  c: 1\n  # end\n", ""),
            [(1, 4), (5, 8)]
        );
    }

    #[test]
    fn no_entry_of_a_map_or_a_list_is_looked_for_alone() {
        for text in ["a: 1\nb:\n  c: 1\n", "- a\n- b: 1\n- [c]\n"] {
            let tree = parse(text);
            let plan = tree.plan_split(&SplitOptions::default()).unwrap();
            let entries = entries(&tree, &plan);
            let starts = plan.files().iter().map(|file| file.part.place.offset as u32);
            assert!(starts.clone().count() > 1);
            assert!(starts.clone().all(|start| entries.contains_key(&start)), "{text:?}");
        }
    }

    #[test]
    fn documents_and_folders_have_lines_too() {
        assert_eq!(found("a: 1\nb: 2\n---\n# x\nc: 3\n", ""), [(1, 2), (4, 5)]);
        assert_eq!(
            found("a/:\n  b: 1\n  c:\n    d: 2\ne: 1\n", ""),
            [(2, 2), (3, 4), (5, 5)]
        );
    }
}
