//! Set, edit and delete change exactly one place in the data and keep all other lines.

use super::*;
use confq_core::{Editor, ReadAs, SetOptions, Span};

/// What a change may touch in the old text.
struct Around<'t> {
    before: &'t str,
    behind: &'t str,
}

impl Around<'_> {
    fn check(&self, after: &str, what: &str) {
        let is_kept = after.starts_with(self.before)
            && after.ends_with(self.behind)
            && after.len() >= self.before.len() + self.behind.len();
        assert!(is_kept, "another line changed, {what}");
    }
}

/// The end of the last leaf before a node, its key and its dash.
fn end_before(tree: &Tree, node_id: NodeId) -> usize {
    let mut first = node_id;
    if let Some(around) = tree.parent(node_id)
        && tree.node(around).kind == Kind::Map
    {
        let key = tree
            .entries(around)
            .find(|(_, value)| *value == node_id)
            .map(|(key, _)| key);
        first = key.unwrap_or(node_id);
    }
    let start = tree.node(first).outer_start as usize;
    let roots = tree.documents().iter().filter_map(|document| document.root);
    let inside: Vec<NodeId> = tree.below(node_id).chain([first]).collect();
    let leaves = roots.flat_map(|root| tree.below(root)).filter(|id| {
        let node = tree.node(*id);
        !node.is_collection() && (node.span.end as usize) <= start && !inside.contains(id)
    });
    leaves.map(|id| tree.node(id).span.end as usize).max().unwrap_or(0)
}

/// The start of the first leaf after a node.
fn start_behind(tree: &Tree, node: NodeId) -> Option<usize> {
    let end = tree.node(node).span.end as usize;
    let roots = tree.documents().iter().filter_map(|document| document.root);
    let all: Vec<NodeId> = roots.flat_map(|root| tree.below(root)).collect();
    let number = all.iter().position(|id| *id == node)?;
    let inside = tree.below(node).count();
    let next = all.get(number + inside)?;
    Some((tree.node(*next).outer_start as usize).max(end))
}

/// Compares everything except one place, which goes to `other`.
pub(super) fn same(old: &Value, new: &Value, at: Option<&[usize]>, what: &str, other: &mut dyn FnMut(&Value, &Value)) {
    if at.is_some_and(<[usize]>::is_empty) {
        return other(old, new);
    }
    let is_same = old.kind == new.kind
        && old.text == new.text
        && old.style == new.style
        && old.anchor == new.anchor
        && old.tag == new.tag
        && old.below.len() == new.below.len();
    assert!(is_same, "another value changed: {old:?} became {new:?}, {what}");
    for (number, (old, new)) in old.below.iter().zip(&new.below).enumerate() {
        let at = at
            .and_then(|at| at.split_first())
            .filter(|(first, _)| **first == number);
        same(old, new, at.map(|(_, rest)| rest), what, other);
    }
}

/// The places that the aliases of a document refer to.
fn alias_targets(document: &Value) -> Vec<(Vec<usize>, Option<Vec<usize>>)> {
    fn go(
        value: &Value,
        place: &mut Vec<usize>,
        anchors: &mut HashMap<String, Vec<usize>>,
        found: &mut Vec<(Vec<usize>, Option<Vec<usize>>)>,
    ) {
        if let Some(anchor) = &value.anchor {
            anchors.insert(anchor.clone(), place.clone());
        }
        if value.kind == Kind::Alias {
            found.push((place.clone(), anchors.get(&value.text).cloned()));
        }
        for (number, below) in value.below.iter().enumerate() {
            place.push(number);
            go(below, place, anchors, found);
            place.pop();
        }
    }
    let mut found = Vec::new();
    go(document, &mut Vec::new(), &mut HashMap::new(), &mut found);
    found
}

/// The new place of a node after some children of a collection were deleted.
fn moved(place: &[usize], around: &[usize], gone: std::ops::Range<usize>) -> Option<Vec<usize>> {
    let mut place = place.to_vec();
    if place.len() > around.len()
        && place.starts_with(around)
        && let Some(number) = place.get_mut(around.len())
    {
        if gone.contains(number) {
            return None;
        }
        if *number >= gone.end {
            *number -= gone.len();
        }
    }
    Some(place)
}

/// Aliases outside of the change still refer to the same places.
fn aliases_stay(old: &Value, new: &Value, translate: impl Fn(&[usize]) -> Option<Vec<usize>>, what: &str) {
    let found = alias_targets(new);
    for (place, target) in alias_targets(old) {
        let (Some(place), Some(target)) = (translate(&place), target) else {
            continue;
        };
        let now = found.iter().find(|(other, _)| *other == place);
        // the place can be in the new value, which is compared separately
        let Some((_, now)) = now else { continue };
        assert_eq!(
            *now,
            translate(&target),
            "the alias at {place:?} leads to another place, {what}"
        );
    }
}

/// The judges that can read a text with the new value in it.
fn fair_for(judges: &[Judge], text: &str, value: &str, read_as: ReadAs) -> Vec<(Judge, Vec<Value>)> {
    let mut fair = fair(judges, text);
    fair.retain(|(judge, _)| read_as == ReadAs::Text || !(judge.has_other_rules)(value));
    fair
}

/// The ways in which the new value may be read.
struct Wanted {
    all: Vec<String>,
}

fn text_data(text: &str) -> String {
    format!("Text {text:?}")
}

fn without_tag(data: &str) -> &str {
    match data.split_once("> ") {
        Some((tag, rest)) if tag.starts_with("!<") => rest,
        _ => data,
    }
}

/// Every word in it has quotes, so confq also writes a new word with quotes.
fn is_json(text: &str) -> bool {
    let tree = yaml(text);
    let has_json_style = |id: NodeId| match tree.node(id).kind {
        Kind::Alias => false,
        Kind::Scalar if tree.node(id).style == Style::Double => true,
        Kind::Scalar => tree.reading(id).yaml12 != reader::Meaning::Text,
        Kind::Map | Kind::List => tree.node(id).style == Style::Flow,
    };
    let roots = tree.documents().iter().filter_map(|document| document.root);
    let mut all = roots.flat_map(|root| tree.below(root));
    all.all(has_json_style)
}

/// `{"port": {{ port }}}` is a template of JSON. Nobody can tell where an action with an open quote ends, so it may be one too.
fn may_be_json_template(text: &str) -> bool {
    templates::actions(text).is_none_or(|actions| {
        let without_actions = actions.iter().fold(text.to_string(), |text, action| {
            text.replacen(action, if action.starts_with("{{") { "0" } else { "" }, 1)
        });
        is_json(&without_actions)
    })
}

/// The same data with quotes around every word that YAML 1.2 reads as text.
fn with_quotes(value: &Value) -> Value {
    let is_word = value.kind == Kind::Scalar
        && value.style == Style::Plain
        && value.tag.is_none()
        && reader::read(&value.text).yaml12 == reader::Meaning::Text;
    Value {
        style: if is_word { Style::Double } else { value.style },
        below: value.below.iter().map(with_quotes).collect(),
        ..value.clone()
    }
}

fn wanted(text: &str, old: Option<&Value>, value: &str, read_as: ReadAs, judge: Judge) -> Option<Wanted> {
    let with_normal_lines = value.replace("\r\n", "\n");
    let value = if read_as == ReadAs::LikeBefore {
        &with_normal_lines
    } else {
        value
    };
    let as_text = text_data(value);
    if read_as == ReadAs::Text {
        return Some(Wanted { all: vec![as_text] });
    }
    if (judge.has_other_rules)(value) {
        return None;
    }
    let read = documents(judge, value).filter(|documents| documents.len() < 2);
    let as_yaml = read
        .as_ref()
        .map(|documents| documents.first().map_or("null".into(), Value::data));
    let old_is_text =
        old.is_some_and(|old| old.kind == Kind::Scalar && old.tag.is_none() && old.data().starts_with("Text "));
    let quoted = documents(OURSELVES, value).is_some_and(|documents| {
        let root = documents.first();
        root.is_some_and(|root| matches!(root.style, Style::Single | Style::Double))
    });
    let mut all = match read_as {
        ReadAs::LikeBefore if old_is_text && !quoted => vec![as_text],
        // a byte order mark in front of the value is no part of it
        ReadAs::LikeBefore => vec![
            as_yaml?,
            as_text,
            text_data(value.strip_prefix('\u{FEFF}').unwrap_or(value)),
        ],
        _ => vec![as_yaml?],
    };
    if read_as == ReadAs::LikeBefore
        && let Some(documents) = documents(judge, &with_quoted_actions(value))
    {
        all.extend(documents.first().map(Value::data));
    }
    if is_json(text) || may_be_json_template(text) {
        let read = read.iter().flatten().map(with_quotes);
        all.extend(read.map(|value| value.data()));
    }
    Some(Wanted { all })
}

/// confq writes `{{ x }}` in quotes, also in a larger value, but not if there is another one inside of it.
fn with_quoted_actions(value: &str) -> String {
    let tree = yaml(value);
    let roots = tree.documents().iter().filter_map(|document| document.root);
    let actions = roots
        .flat_map(|root| tree.below(root))
        .filter(|id| tree.bare_action(*id).is_some());
    let (mut written, mut at) = (String::new(), 0);
    for span in actions.map(|id| tree.node(id).span.range()) {
        if span.start < at {
            return value.to_string();
        }
        let action = &value[span.clone()];
        assert!(
            action.starts_with("{{") && action.ends_with("}}"),
            "{action:?} in {value:?}"
        );
        let is_usual = |letter: char| matches!(letter, ' '..='~') && !matches!(letter, '"' | '\\');
        let letters = action.chars().map(|letter| match letter {
            _ if is_usual(letter) => letter.to_string(),
            _ => format!("\\U{:08X}", u32::from(letter)),
        });
        written += &format!("{}\"{}\"", &value[at..span.start], letters.collect::<String>());
        at = span.end;
    }
    written + &value[at..]
}

fn can_read(judge: Judge, value: &str, read_as: ReadAs) -> bool {
    read_as == ReadAs::Text || !(judge.has_other_rules)(value) && documents(judge, value).is_some()
}

impl Wanted {
    fn check(&self, found: &Value, what: &str) {
        let data = found.data();
        let is_wanted = |wanted: &String| *wanted == data || Some(wanted.as_str()) == text_behind_tag(&data).as_deref();
        assert!(
            self.all.iter().any(is_wanted),
            "{data} is not one of {:?}, {what}",
            self.all
        );
    }
}

/// A tag such as `!Sub` stays on the new text.
fn text_behind_tag(data: &str) -> Option<String> {
    data.starts_with("!<").then(|| format!("Text {}", without_tag(data)))
}

fn describe(judge_number: usize, text: &str, target: &Target, value: &str, after: &str) -> String {
    format!(
        "{} set to {value:?} in\n{text:?}\nbecame\n{after:?}\njudge {judge_number}",
        target.path
    )
}

pub fn set(judges: &[Judge], input: &[u8]) {
    let Some(([which, how], [value, text])) = parts::<2, 2>(input) else {
        return;
    };
    let tree = yaml(text);
    let Ok(mut editor) = Editor::new(&tree) else { return };
    let all = targets(&tree);
    let Some(target) = all.get(which % all.len().max(1)) else {
        // an empty file gets its first entry
        let path = Path::default().join(PathStep::Key("new".into()));
        if editor.set(0, &path, value, SetOptions::default()).is_ok() {
            let after = parse_whole(editor.text(), text);
            assert_eq!(after.documents().len(), 1, "{text:?} {value:?}");
            none_is_lost(&comments(&tree), &comments(&after), text);
        }
        return;
    };
    let read_as = [ReadAs::LikeBefore, ReadAs::Text, ReadAs::Yaml][how % 3];
    match (how / 3) % 3 {
        0 => set_value(judges, text, &tree, target, value, read_as),
        1 => add_entry(judges, text, &tree, target, value, read_as),
        _ => edit_part(judges, text, &tree, target, value),
    }
}

fn parse_whole<'t>(after: &'t str, before: &str) -> Tree<'t> {
    let tree = yaml(after);
    assert!(
        tree.problems().is_empty(),
        "{before:?}\nbecame broken\n{after:?}: {:?}",
        tree.problems()
    );
    tree
}

/// The new text. `None` if a merge key would lose its map or JSON its comment, because that is refused only at the end.
fn finished(editor: Editor, text: &str, what: &str) -> Option<String> {
    match editor.finish() {
        Ok(changed) => {
            // a file of Windows stays one
            let has_single_break = |text: &str| text.replace("\r\n", "").contains('\n');
            let is_kept = !text.contains("\r\n") || has_single_break(text) || !has_single_break(&changed.text);
            assert!(is_kept, "another line break {what}, {:?}", changed.text);
            Some(changed.text)
        }
        Err(problem) if matches!(problem.code, "merge-without-map" | "json-comment") => None,
        Err(problem) => panic!("{problem} {what}"),
    }
}

fn set_value(judges: &[Judge], text: &str, tree: &Tree, target: &Target, value: &str, read_as: ReadAs) {
    let mut editor = Editor::new(tree).unwrap();
    let options = SetOptions {
        read_as,
        creates_path: false,
    };
    if editor.set(target.document, &target.path, value, options).is_err() {
        assert_eq!(editor.text(), text, "a refused step has changed something");
        return;
    }
    let Some(after) = finished(editor, text, &format!("in {text:?} with {value:?}")) else {
        return;
    };
    check_value(judges, text, tree, target, value, read_as, &after);
    other_lines_stay(tree, target.node, &after, &describe(0, text, target, value, &after));
}

/// A new value keeps the lines above and below the old one.
pub fn other_lines_stay(tree: &Tree, old: NodeId, after: &str, what: &str) {
    let (text, node) = (tree.text(), tree.node(old));
    let is_empty = node.outer().is_empty();
    // the first value of a document goes below its comments and empty lines
    if is_empty && tree.parent(old).is_none() && is_only_longer(text, after) {
        return;
    }
    let end = node.span.end as usize;
    // an action can make a comment longer than its line
    let comment = tree.comments().map(|comment| comment.span).find(|span| {
        let gap = text.get(end..span.start as usize);
        gap.is_some_and(|gap| !gap.contains(['\n', '\r']))
    });
    let end = comment.map_or(end, |span| span.end as usize);
    let (before, behind) = lines_around(text, end_before(tree, old), end);
    // a value for an empty one can go before or after the blank lines
    let behind = if is_empty {
        behind.trim_start_matches(['\n', '\r', ' ', '\t'])
    } else {
        behind
    };
    Around { before, behind }.check(after, what);
}

/// True if something was added at one place and nothing else changed.
fn is_only_longer(text: &str, after: &str) -> bool {
    let same = text.bytes().zip(after.bytes()).take_while(|(old, new)| old == new);
    after.len() >= text.len() && after.ends_with(&text[text.floor_char_boundary(same.count())..])
}

fn check_value(judges: &[Judge], text: &str, tree: &Tree, target: &Target, value: &str, read_as: ReadAs, after: &str) {
    let after_tree = parse_whole(after, text);
    for (number, (judge, old)) in fair_for(judges, text, value, read_as).into_iter().enumerate() {
        let what = describe(number, text, target, value, after);
        let Some(new) = documents(judge, after) else {
            // if this judge cannot read the value, it cannot read the result either
            assert!(
                !can_read(judge, value, read_as),
                "a judge cannot read the new text, {what}"
            );
            continue;
        };
        assert_eq!(old.len(), new.len(), "{what}");
        for (document, (old, new)) in old.iter().zip(&new).enumerate() {
            let at = (document == target.document).then_some(target.place.as_slice());
            let mut seen = false;
            same(old, new, at, &what, &mut |before, now| {
                seen = true;
                if let Some(wanted) = wanted(text, Some(before), value, read_as, judge) {
                    wanted.check(now, &what);
                }
            });
            assert_eq!(seen, at.is_some(), "{what}");
            // an alias in the place of another one leads somewhere else
            let is_replaced = |old: &Value| at.and_then(|at| old.at(at)).is_some_and(|old| old.kind == Kind::Alias);
            if !is_replaced(old) {
                aliases_stay(old, new, |place| Some(place.to_vec()), &what);
            }
        }
    }
    let span = tree.node(target.node).outer();
    let found = comments(&after_tree);
    let value_tree = yaml(value);
    let new_root = value_tree.documents().first().and_then(|document| document.root);
    let new = new_root.and_then(|root| comment_behind(&value_tree, value_tree.node(root).span));
    // the comment behind the new value can replace the one behind the old value
    let can_be_replaced = |comment: Span| {
        comment_behind(tree, span).is_some_and(|(old, _)| old == comment)
            && new.as_ref().is_some_and(|(_, new)| found.contains(new))
    };
    let outside: Vec<String> = tree
        .comments()
        .filter(|comment| !span.contains(comment.span) && !can_be_replaced(comment.span))
        .map(|comment| tree.raw(comment.span).trim_end().to_string())
        .collect();
    none_is_lost(&outside, &found, &describe(0, text, target, value, after));
}

/// The comment on the last line of a value.
fn comment_behind(tree: &Tree, value: Span) -> Option<(Span, String)> {
    let mut spans = tree.comments().map(|comment| comment.span);
    let found = spans.find(|span| span.start >= value.end)?;
    let gap = tree.raw(Span {
        start: value.end,
        end: found.start,
    });
    let is_beside = gap.trim_matches([' ', '\t']).is_empty();
    is_beside.then(|| (found, tree.raw(found).trim_end().to_string()))
}

fn add_entry(judges: &[Judge], text: &str, tree: &Tree, target: &Target, value: &str, read_as: ReadAs) {
    let node = tree.node(target.node);
    let is_list = node.kind == Kind::List;
    let key = ["new", "no", "a b", "1.10"][value.len() % 4];
    let step = if is_list {
        PathStep::NewItem
    } else {
        PathStep::Key(key.into())
    };
    if tree.entries(target.node).any(|(one, _)| tree.value(one) == key) {
        return;
    }
    let path = target.path.join(step);
    let mut editor = Editor::new(tree).unwrap();
    let options = SetOptions {
        read_as,
        creates_path: false,
    };
    if editor.set(target.document, &path, value, options).is_err() {
        assert_eq!(editor.text(), text, "a refused step has changed something");
        return;
    }
    let Some(after) = finished(editor, text, &format!("in {text:?} with {value:?}")) else {
        return;
    };
    let after_tree = parse_whole(&after, text);
    let added = if is_list { 1 } else { 2 };
    for (number, (judge, old)) in fair_for(judges, text, value, read_as).into_iter().enumerate() {
        let what = format!("{path} is new, {}", describe(number, text, target, value, &after));
        let Some(new) = documents(judge, &after) else {
            assert!(
                !can_read(judge, value, read_as),
                "a judge cannot read the new text, {what}"
            );
            continue;
        };
        assert_eq!(old.len(), new.len(), "{what}");
        for (document, old) in old.iter().enumerate() {
            let at = (document == target.document).then_some(target.place.as_slice());
            same(old, &new[document], at, &what, &mut |before, now| {
                let left = now.below.len() - added;
                assert_eq!(before.below.len(), left, "{what}");
                assert_eq!((&before.anchor, &before.tag), (&now.anchor, &now.tag), "{what}");
                before
                    .below
                    .iter()
                    .zip(&now.below)
                    .for_each(|(old, new)| same(old, new, None, &what, &mut |_, _| {}));
                if !is_list {
                    assert_eq!(now.below[left].data(), text_data(key), "{what}");
                }
                if let Some(wanted) = wanted(text, None, value, read_as, judge) {
                    wanted.check(now.below.last().unwrap(), &what);
                }
            });
            aliases_stay(old, &new[document], |place| Some(place.to_vec()), &what);
        }
    }
    none_is_lost(
        &comments(tree),
        &comments(&after_tree),
        &format!("{path} is new in {text:?}, {after:?}"),
    );
    // up to the last line of the collection everything stays, only a | at the end can need another indicator
    let start = if tree.children(target.node).next().is_some() && node.style == Style::Block {
        tree.children(target.node)
            .last()
            .map_or(0, |last| tree.node(last).outer_start as usize)
    } else {
        end_before(tree, target.node)
    };
    let (before, _) = lines_around(text, start, start);
    let behind = match start_behind(tree, target.node) {
        Some(next) => {
            let line = text[..next].rfind(['\n', '\r']).map_or(0, |at| at + 1);
            let is_first = text[line..next].trim_matches([' ', '\t', '-', '?', ':']).is_empty();
            if is_first && line >= node.span.end as usize {
                &text[line..]
            } else {
                lines_around(text, next, next).1
            }
        }
        None => "",
    };
    let around = Around { before, behind };
    around.check(&after, &format!("{path} is new in {text:?}, {after:?}"));
}

fn edit_part(judges: &[Judge], text: &str, tree: &Tree, target: &Target, value: &str) {
    let Ok(shown) = tree.edit_text(target.document, &target.path) else {
        return;
    };
    let mut editor = Editor::new(tree).unwrap();
    editor
        .replace(target.document, &target.path, &shown)
        .unwrap_or_else(|problem| panic!("the same text does not go back: {problem}, {} in {text:?}", target.path));
    assert_eq!(
        editor.text(),
        text,
        "an edit without a change has changed something: {}",
        target.path
    );
    // `+` before the value makes a small edit, anything else replaces the text
    let edited = match value.strip_prefix('+') {
        Some(more) => format!("{shown}{more}"),
        None => value.to_string(),
    };
    if editor.replace(target.document, &target.path, &edited).is_err() {
        assert_eq!(editor.text(), text, "a refused step has changed something");
        return;
    }
    let Some(after) = finished(editor, text, &format!("in {text:?} with {edited:?}")) else {
        return;
    };
    let after_tree = parse_whole(&after, text);
    let edited_tree = yaml(&edited);
    let mut roots = edited_tree.documents().iter().filter_map(|document| document.root);
    let is_emptied = roots.all(|root| edited_tree.node(root).outer().is_empty());
    for (number, (judge, old)) in fair_for(judges, text, &edited, ReadAs::Yaml).into_iter().enumerate() {
        let what = format!("edited, {}", describe(number, text, target, &edited, &after));
        let Some(new) = documents(judge, &after) else {
            assert!(
                !can_read(judge, &edited, ReadAs::Yaml),
                "a judge cannot read the new text, {what}"
            );
            continue;
        };
        if new.is_empty() && is_emptied {
            assert_eq!(old.len(), 1, "a document is gone, {what}");
            continue;
        }
        assert_eq!(old.len(), new.len(), "{what}");
        for (document, (old, new)) in old.iter().zip(&new).enumerate() {
            let at = (document == target.document).then_some(target.place.as_slice());
            same(old, new, at, &what, &mut |_, now| {
                if let Some(wanted) = wanted(text, None, &edited, ReadAs::Yaml, judge) {
                    wanted.check(now, &what);
                }
            });
        }
    }
    none_is_lost(
        &comments(&yaml(&edited)),
        &comments(&after_tree),
        &format!("{edited:?} in {text:?}, {after:?}"),
    );
}

pub fn delete(judges: &[Judge], input: &[u8]) {
    let Some(([which], [text])) = parts::<1, 1>(input) else {
        return;
    };
    let tree = yaml(text);
    let Ok(mut editor) = Editor::new(&tree) else { return };
    let all: Vec<Target> = targets(&tree)
        .into_iter()
        .filter(|target| !target.place.is_empty())
        .collect();
    let Some(target) = all.get(which % all.len().max(1)) else {
        return;
    };
    if editor.delete(target.document, &target.path).is_err() {
        assert_eq!(editor.text(), text, "a refused step has changed something");
        return;
    }
    let Some(after) = finished(editor, text, &format!("in {text:?}")) else {
        return;
    };
    let after_tree = parse_whole(&after, text);
    let around = tree.parent(target.node).unwrap();
    let is_map = tree.node(around).kind == Kind::Map;
    let (last, place) = target.place.split_last().unwrap();
    let gone = if is_map { last - 1..last + 1 } else { *last..last + 1 };
    let what = |number: usize| {
        format!(
            "{} deleted in\n{text:?}\nbecame\n{after:?}\njudge {number}",
            target.path
        )
    };
    for (number, (judge, mut old)) in fair(judges, text).into_iter().enumerate() {
        let what = what(number);
        let new = documents(judge, &after).unwrap_or_else(|| panic!("a judge cannot read the new text, {what}"));
        assert_eq!(old.len(), new.len(), "{what}");
        aliases_stay(
            &old[target.document],
            &new[target.document],
            |other| moved(other, place, gone.clone()),
            &what,
        );
        let mut collection = &mut old[target.document];
        for number in place {
            collection = &mut collection.below[*number];
        }
        collection.below.drain(gone.clone());
        let is_empty = collection.below.is_empty();
        for (document, (old, new)) in old.iter().zip(&new).enumerate() {
            let at = (document == target.document && is_empty).then_some(place);
            same(old, new, at, &what, &mut |old, now| {
                assert_eq!(
                    (old.kind, &old.anchor, &old.tag),
                    (now.kind, &now.anchor, &now.tag),
                    "{what}"
                );
                assert!(now.below.is_empty(), "{what}");
            });
        }
    }
    // comments outside the brackets are about the whole collection
    let owner = tree.node(around);
    if owner.style == Style::Flow {
        let outside = tree.comments().filter(|comment| !owner.span.contains(comment.span));
        let outside: Vec<String> = outside
            .map(|comment| tree.raw(comment.span).trim_end().to_string())
            .collect();
        none_is_lost(&outside, &comments(&after_tree), &what(0));
    }
    // comments in other entries stay
    let others: Vec<String> = tree
        .children(around)
        .enumerate()
        .filter(|(number, _)| !gone.contains(number))
        .flat_map(|(_, id)| {
            let outer = tree.node(id).outer();
            let inside = tree.comments().filter(move |comment| outer.contains(comment.span));
            inside.map(|comment| tree.raw(comment.span).trim_end().to_string())
        })
        .collect();
    none_is_lost(&others, &comments(&after_tree), &what(0));
    let start = end_before(&tree, target.node);
    let (before, _) = lines_around(text, start, start);
    let behind = match start_behind(&tree, target.node) {
        Some(next) => lines_around(text, next, next).1,
        None => "",
    };
    Around { before, behind }.check(&after, &what(0));
}
