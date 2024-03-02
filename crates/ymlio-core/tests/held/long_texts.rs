//! A small change of a text over several lines keeps its form and all lines without a changed word.

use super::changes::same;
use super::*;
use ymlio_core::{Editor, ReadAs, SetOptions};

/// Every byte of the input decides something.
pub struct Decisions<'i>(pub std::slice::Iter<'i, u8>);

impl Decisions<'_> {
    pub fn below(&mut self, limit: usize) -> usize {
        self.0.next().map_or(0, |byte| *byte as usize) % limit.max(1)
    }

    pub fn pick<T: Copy>(&mut self, parts: &[T]) -> T {
        parts[self.below(parts.len())]
    }
}

const WORDS: &[&str] = &[
    "a",
    "bb",
    "the",
    "x:y",
    "it's",
    "\"q\"",
    "#",
    "-",
    "é",
    "\\d",
    "http://x/#y",
    "dog.",
    "- z",
    "?",
    "1",
    "%a",
];

const GAPS: &[&str] = &[
    " ", " ", " ", " ", "\n", "\n", "\n", "\n\n", "  ", " \n", "\n ", "\t", "\n\n\n", "\\\n", "\n#", "\n  ", "\n\t",
];

const NEW_WORDS: &[&str] = &[
    "#x", "x:", "- x", "'x'", "\"x\"", "\\x", "\\", "x #", "%x", "@x", "a\tb", "[x", "x,", "}", "---", "...", "~",
    "8080", "&x", "*x", "!x", "|", ">", "x  y", "\u{a0}", "`x", "", " ", "\n", "\n\n", " \n", "\n  ", "é\nü",
];

/// Often not valid, and then nothing is checked.
fn file(decisions: &mut Decisions) -> String {
    let mut body = String::new();
    for _ in 0..2 + decisions.below(9) {
        body += decisions.pick(WORDS);
        body += decisions.pick(GAPS);
    }
    if decisions.below(3) > 0 {
        body.truncate(body.trim_end().len());
    }
    let margin = " ".repeat(decisions.pick(&[1, 2, 4]));
    let body = body.replace('\n', &format!("\n{margin}"));
    let comment = decisions.pick(&["", "", " # c"]);
    let end = decisions.pick(&["\n", "\n", "\n\n", "\n\n\n", ""]);
    let mark = decisions.pick(&["", "", "-", "+", "2", "2-", "1+"]);
    let text = match decisions.below(6) {
        0 => format!("|{mark}{comment}\n{margin}{body}{end}"),
        1 | 2 => format!(">{mark}{comment}\n{margin}{body}{end}"),
        3 => format!("'{}'{comment}{end}", body.replace('\'', "''")),
        4 => format!("\"{}\"{comment}{end}", body.replace("\\d", "\\t").replace('"', "\\\"")),
        _ => format!("{body}{comment}{end}"),
    };
    let around = [
        ("a: ", "b: 1\n"),
        ("- ", "- 2\n"),
        ("x:\n  a: ", "  b: 1\n"),
        ("", ""),
        ("a: &x ", "b: *x\n"),
        ("a: !t ", "# d\nb: 1\n"),
        ("a: [", ", 2]\n"),
        ("- - ", "- 3\n"),
    ];
    let (before, after) = decisions.pick(&around);
    let text = if matches!(before, "x:\n  a: " | "- - ") {
        text.replace('\n', "\n  ").trim_end_matches(' ').to_string()
    } else {
        text
    };
    let newline = decisions.pick(&["\n", "\n", "\n", "\n", "\r\n"]);
    let has_more = !end.is_empty() || before == "a: [";
    format!("{before}{text}{}", if has_more { after } else { "" }).replace('\n', newline)
}

fn words(text: &str) -> Vec<(usize, usize)> {
    let starts = text.split_ascii_whitespace();
    let place = |word: &str| word.as_ptr() as usize - text.as_ptr() as usize;
    starts.map(|word| (place(word), place(word) + word.len())).collect()
}

pub fn long_texts(judges: &[Judge], input: &[u8]) {
    let mut decisions = Decisions(input.iter());
    let text = file(&mut decisions);
    let tree = yaml(&text);
    let is_long = |target: &Target| {
        let node = tree.node(target.node);
        node.kind == Kind::Scalar && tree.raw(node.span).contains(['\n', '\r'])
    };
    let Some(target) = targets(&tree).into_iter().find(is_long) else {
        return;
    };
    let Ok(editor) = Editor::new(&tree) else { return };
    let set = |new: &str| {
        let options = SetOptions {
            read_as: ReadAs::Text,
            creates_path: false,
        };
        let mut editor = editor.clone();
        let done = editor.set(target.document, &target.path, new, options).cloned();
        let done = done.and_then(Editor::finish);
        done.unwrap_or_else(|problem| panic!("{problem} for {new:?} in\n{text:?}"))
            .text
    };
    let old = tree.value(target.node).into_owned();
    if old.contains('\r') {
        return;
    }
    assert_eq!(set(&old), text, "the same text");

    let words = words(&old);
    if words.is_empty() {
        return;
    }
    let (start, end) = decisions.pick(&words);
    let (new_word, is_simple) = match decisions.below(3) {
        0 => ("zebra", true),
        _ => (decisions.pick(NEW_WORDS), false),
    };
    let from = if is_simple {
        start
    } else {
        decisions.pick(&[start, end])
    };
    let new = format!("{}{new_word}{}", &old[..from], &old[end..]);
    let after = set(&new);
    let what = format!("{} set to {new:?} in\n{text:?}\nbecame\n{after:?}", target.path);
    for (judge, before) in fair(judges, &text) {
        let after = documents(judge, &after).unwrap_or_else(|| panic!("a judge cannot read it, {what}"));
        assert_eq!(before.len(), after.len(), "{what}");
        for (number, (before, after)) in before.iter().zip(&after).enumerate() {
            let place = (number == target.document).then_some(target.place.as_slice());
            same(before, after, place, &what, &mut |before, after| {
                assert_eq!(after.text, new, "{what}");
                assert!(before.anchor == after.anchor && before.tag == after.tag, "{what}");
            });
        }
    }

    let node = tree.node(target.node);
    // a word over two lines, such as "a\<line break>b", cannot stay on both
    let is_over_lines = node.style == Style::Double && (text.contains("\\\n") || text.contains("\\\r"));
    // not all programs read these without quotes
    let is_unusual = old.starts_with('?') || text.contains('[') && old.contains(['?', '#']);
    let is_strange = node.style == Style::Plain && is_unusual;
    if is_simple && words.len() > 1 && !is_over_lines && !is_strange {
        // the last line can end without a line break
        let lines = |text: &str| text.trim_end().lines().map(String::from).collect::<Vec<_>>();
        let (before, after) = (lines(&text), lines(&after));
        let changed = before.iter().zip(&after).filter(|(one, two)| one != two).count();
        assert_eq!((before.len(), changed), (after.len(), 1), "{what}");
    }
}

/// The same inputs every time.
pub fn random_long_texts(judges: &[Judge], count: usize) {
    let mut number = 7_u64;
    for _ in 0..count {
        let input = std::array::from_fn::<u8, 60, _>(|_| {
            number = number.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (number >> 40) as u8
        });
        long_texts(judges, &input);
    }
}
