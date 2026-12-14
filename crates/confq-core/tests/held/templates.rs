//! The actions of a template never change, whatever is changed around them.

use super::*;
use confq_core::{Editor, ReadAs, SetOptions, SplitOptions, parse};

/// All actions in order, found without the library. `None` if there is a broken one, as no program accepts that.
pub(super) fn actions(text: &str) -> Option<Vec<&str>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = text[at..].find('{').map(|start| at + start) {
        let close = match text.as_bytes().get(start + 1) {
            Some(b'{') => "}}",
            Some(b'%') => "%}",
            // only Jinja has such comments, in a Helm chart this is normal text
            Some(b'#') if text.contains("{%") => "#}",
            _ => {
                at = start + 1;
                continue;
            }
        };
        at = start + 2 + length(&text[start + 2..], &text[start..start + 2], close)?;
        found.push(&text[start..at]);
    }
    Some(found)
}

/// The length up to the end of the closing mark. `None` for an open quote or comment and for an action in an action.
fn length(inside: &str, open: &str, close: &str) -> Option<usize> {
    let words = inside.trim_start_matches(['-', ' ', '\t', '\n', '\r']);
    let mut at = inside.len() - words.len();
    if open == "{#" || words.starts_with("/*") {
        let end = if open == "{#" { at } else { at + words.find("*/")? };
        return Some(end + inside[end..].find(close)? + 2);
    }
    loop {
        let rest = &inside[at..];
        let letter = rest.chars().next()?;
        if rest.starts_with(close) {
            return Some(at + 2);
        }
        if rest.starts_with(open) {
            return None;
        }
        at += match letter {
            '"' | '\'' | '`' => {
                let is_escaped = |end: usize| letter != '`' && rest[..end].ends_with('\\');
                let mut ends = rest.match_indices(letter).map(|(end, _)| end).skip(1);
                let quoted = &rest[..=ends.find(|end| !is_escaped(*end))?];
                // only Jinja has text over several lines in simple quotes
                let has_mark = quoted.contains(open) || quoted.contains(close);
                if letter != '`' && quoted.contains('\n') && has_mark {
                    return None;
                }
                quoted.len()
            }
            _ => letter.len_utf8(),
        };
    }
}

pub fn templates(input: &[u8]) {
    let Some(([which, how], [value, text])) = parts::<2, 2>(input) else {
        return;
    };
    let tree = parse(text);
    let before = actions(text);
    if !tree.is_template() || !tree.problems().is_empty() || before.is_none() {
        return;
    }
    assert!(
        tree.plan_split(&SplitOptions::default()).is_err(),
        "a template was split: {text:?}"
    );
    let Ok(mut editor) = Editor::new(&tree) else { return };
    let all = targets(&tree);
    let Some(target) = all.get(which % all.len().max(1)) else {
        return;
    };
    let read_as = [ReadAs::LikeBefore, ReadAs::Text, ReadAs::Yaml][how % 3];
    let options = SetOptions {
        read_as,
        creates_path: how / 12 > 0,
    };
    let path = &target.path;
    let is_done = match (how / 3) % 4 {
        0 => editor.set(target.document, path, value, options),
        1 => editor.set(target.document, &path.join(PathStep::Key("new".into())), value, options),
        2 => editor.delete(target.document, path),
        _ => editor.replace(target.document, path, value),
    }
    .is_ok();
    if !is_done {
        assert_eq!(editor.text(), text, "a refused step has changed something");
        return;
    }
    let after = match editor.finish() {
        Ok(changed) => changed.text,
        // only the end can tell that a merge key has no map any more
        Err(problem) if problem.code == "merge-without-map" => return,
        Err(problem) => panic!("{problem} in {text:?} with {value:?}"),
    };
    let what = format!("{path} of\n{text:?}\nwith {value:?}\nbecame\n{after:?}");
    assert_eq!(actions(&after), before, "{what}");
    let node = tree.node(target.node);
    assert!(
        !node.has_action
            || (how / 3) % 4 == 1
            || node.style == Style::Empty && writes_nothing(&text[node.span.end as usize..]),
        "code in a value was changed, {what}"
    );
    let after_tree = parse(&after);
    assert!(after_tree.problems().is_empty(), "{what}");
    lines_stay(&tree, target.node, &after, &what);
    if (how / 3) % 4 == 0 {
        changes::other_lines_stay(&tree, target.node, &after, &what);
    }
}

/// True if the actions up to the next entry only control what is there, such as `{% endif %}`.
fn writes_nothing(text: &str) -> bool {
    let rest = text.trim_start();
    if rest.starts_with('#') {
        return writes_nothing(rest.split_once('\n').map_or("", |(_, rest)| rest));
    }
    let (open, close) = match rest.get(..2) {
        Some("{%") => ("{%", "%}"),
        Some("{{") => ("{{", "}}"),
        _ => return true,
    };
    let inside = &rest[2..];
    let words = inside.trim_start_matches(['-', '+']).trim_start();
    let is_part = |letter: char| letter.is_alphanumeric() || letter == '_';
    let word = &words[..words.find(|letter| !is_part(letter)).unwrap_or(words.len())];
    let is_silent = match open {
        "{%" => matches!(
            word,
            "if" | "elif"
                | "else"
                | "endif"
                | "for"
                | "endfor"
                | "set"
                | "endset"
                | "macro"
                | "endmacro"
                | "with"
                | "endwith"
                | "import"
                | "from"
                | "raw"
                | "endraw"
        ),
        _ => {
            matches!(
                word,
                "if" | "else" | "end" | "range" | "with" | "define" | "break" | "continue"
            ) || words.starts_with("/*")
                || words.starts_with('$') && words.contains('=') && !words.contains("==")
        }
    };
    is_silent && length(inside, open, close).is_some_and(|length| writes_nothing(&inside[length..]))
}

/// Every line of actions is still there after a change of the value.
pub fn lines_stay(tree: &Tree, value: NodeId, after: &str, what: &str) {
    let after = match key_over_lines(tree, value) {
        Some((mark, key)) => after.replacen(&format!("{mark}{key} : "), &format!("{key}\n"), 1),
        None => after.to_string(),
    };
    none_is_lost(&lines_with_actions(tree.text()), &lines_with_actions(&after), what);
}

/// In brackets a new value of such a key makes `? key : value` of it. Also gives the mark if it is not there yet.
fn key_over_lines<'t>(tree: &Tree<'t>, value: NodeId) -> Option<(&'static str, &'t str)> {
    let around = tree
        .parent(value)
        .filter(|around| tree.node(*around).style == Style::Flow)?;
    let is_absent = tree.node(value).style == Style::Empty;
    let (key, _) = tree.entries(around).find(|(_, other)| *other == value && is_absent)?;
    let (before, rest) = tree.text().split_at(tree.node(key).outer_start as usize);
    let key = &rest[..tree.node(key).span.end as usize - before.len()];
    let mark = if before.trim_end().ends_with('?') { "" } else { "? " };
    key.contains(['\n', '\r']).then_some((mark, key))
}

/// Lines with nothing but actions keep their indentation.
fn lines_with_actions(text: &str) -> Vec<String> {
    let lines = text.split(['\n', '\r']).map(|line| line.trim_end_matches([' ', '\t']));
    let is_code = |line: &&str| {
        let inside = line.trim_start_matches([' ', '\t']).strip_prefix("{{");
        inside.is_some_and(|inside| length(inside, "{{", "}}") == Some(inside.len()))
    };
    lines.filter(is_code).map(str::to_string).collect()
}
