//! The code of a template stays as it is, whatever is changed around it.

use super::*;
use ymlio_core::{Editor, ReadAs, SetOptions, SplitOptions, parse};

/// The pieces `{{ }}`, `{% %}` and `{# #}` in their order, found without the library. `None` if one of them is never closed,
/// because no program can use such a template.
fn actions(text: &str) -> Option<Vec<&str>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(start) = text[at..].find(['{']).map(|start| at + start) {
        let end = match text.as_bytes().get(start + 1) {
            Some(b'{') => "}}",
            Some(b'%') => "%}",
            // only Jinja has comments like this, in a Helm chart it is a usual text
            Some(b'#') if text.contains("{%") => "#}",
            _ => {
                at = start + 1;
                continue;
            }
        };
        let opener = &text[start..start + 2];
        let inside = text[start + 2..].split_once(end)?.0;
        let words = inside.trim_matches(['-', ' ', '\t', '\n', '\r']);
        let is_open_comment = words.starts_with("/*") && !words.ends_with("*/");
        if inside.contains(opener) || is_open_comment {
            return None;
        }
        at = start + 2 + inside.len() + 2;
        found.push(&text[start..at]);
    }
    Some(found)
}

/// One value of a template is set or deleted, or a part is edited.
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
    let after = editor
        .finish()
        .unwrap_or_else(|problem| panic!("{problem} in {text:?} with {value:?}"))
        .text;
    let what = format!("{path} of\n{text:?}\nwith {value:?}\nbecame\n{after:?}");
    assert_eq!(actions(&after), before, "{what}");
    let node = tree.node(target.node);
    assert!(
        !node.has_action || (how / 3) % 4 == 1,
        "code in a value was changed, {what}"
    );
    let after_tree = parse(&after);
    assert!(after_tree.problems().is_empty(), "{what}");
    none_is_lost(&lines_with_actions(text), &lines_with_actions(&after), &what);
    if (how / 3) % 4 == 0 {
        let (before, behind) = lines_around(text, 0, node.span.end as usize);
        let is_kept = after.starts_with(before) && after.ends_with(behind);
        assert!(is_kept, "another line changed, {what}");
    }
}

/// Lines that are only code stay whole, with the spaces in front of them.
fn lines_with_actions(text: &str) -> Vec<String> {
    let lines = text.split(['\n', '\r']);
    let is_code = |line: &&str| {
        let line = line.trim();
        let inside = line.strip_prefix("{{").and_then(|line| line.strip_suffix("}}"));
        inside.is_some_and(|inside| !inside.contains("}}"))
    };
    lines.filter(is_code).map(str::to_string).collect()
}
