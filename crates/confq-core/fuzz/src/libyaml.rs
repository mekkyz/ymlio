//! libyaml, translated to Rust, as a judge.

use crate::held::{Judge, LEAVE, Step, steps, yaml as read_yaml};
use confq_core::reader::has_old_break;
use confq_core::{Kind, NodeId, Style, Tree};
use std::ffi::CStr;
use std::mem::MaybeUninit;
use unsafe_libyaml as yaml;

/// `None` if libyaml refuses the text.
pub fn read(text: &str) -> Option<Vec<Vec<Step>>> {
    let mut documents: Vec<Vec<Step>> = Vec::new();
    let mark = if text.starts_with('\u{FEFF}') { 3 } else { 0 };
    // Safety: the calls follow the manual of libyaml, and every event is deleted after its texts were copied.
    unsafe {
        let mut parser = MaybeUninit::<yaml::yaml_parser_t>::uninit();
        if yaml::yaml_parser_initialize(parser.as_mut_ptr()).fail {
            return None;
        }
        let parser = parser.assume_init_mut();
        // without an encoding it skips the byte order mark but does not count it
        yaml::yaml_parser_set_input_string(parser, text.as_ptr(), text.len() as u64);
        let mut is_fine = true;
        loop {
            let mut event = MaybeUninit::<yaml::yaml_event_t>::uninit();
            if yaml::yaml_parser_parse(parser, event.as_mut_ptr()).fail {
                is_fine = false;
                break;
            }
            let event = event.assume_init_mut();
            let kind = event.type_;
            match kind {
                yaml::YAML_DOCUMENT_START_EVENT => documents.push(Vec::new()),
                yaml::YAML_STREAM_START_EVENT | yaml::YAML_DOCUMENT_END_EVENT | yaml::YAML_STREAM_END_EVENT => {}
                _ => {
                    if let Some(document) = documents.last_mut() {
                        let mut step = step(event);
                        step.start += if step.kind.is_some() { mark } else { 0 };
                        document.push(step);
                    }
                }
            }
            yaml::yaml_event_delete(event);
            if kind == yaml::YAML_STREAM_END_EVENT {
                break;
            }
        }
        yaml::yaml_parser_delete(parser);
        is_fine.then_some(documents)
    }
}

unsafe fn copy(text: *const u8) -> Option<String> {
    // Safety: libyaml ends its names with a zero byte.
    (!text.is_null()).then(|| unsafe { CStr::from_ptr(text.cast()) }.to_string_lossy().into_owned())
}

unsafe fn step(event: &yaml::yaml_event_t) -> Step {
    let start = event.start_mark.index as usize;
    // Safety: the type of the event says which part of the union is filled.
    unsafe {
        match event.type_ {
            yaml::YAML_ALIAS_EVENT => Step {
                kind: Some(Kind::Alias),
                value: copy(event.data.alias.anchor).unwrap_or_default(),
                style: Some(Style::Plain),
                start,
                ..LEAVE
            },
            yaml::YAML_SCALAR_EVENT => {
                let scalar = &event.data.scalar;
                let bytes = std::slice::from_raw_parts(scalar.value, scalar.length as usize);
                Step {
                    kind: Some(Kind::Scalar),
                    value: String::from_utf8_lossy(bytes).into_owned(),
                    style: Some(match scalar.style {
                        yaml::YAML_SINGLE_QUOTED_SCALAR_STYLE => Style::Single,
                        yaml::YAML_DOUBLE_QUOTED_SCALAR_STYLE => Style::Double,
                        yaml::YAML_LITERAL_SCALAR_STYLE => Style::Literal,
                        yaml::YAML_FOLDED_SCALAR_STYLE => Style::Folded,
                        _ => Style::Plain,
                    }),
                    anchor: copy(scalar.anchor),
                    tag: copy(scalar.tag),
                    start,
                }
            }
            yaml::YAML_SEQUENCE_START_EVENT => {
                let list = &event.data.sequence_start;
                let is_flow = list.style == yaml::YAML_FLOW_SEQUENCE_STYLE;
                collection(Kind::List, is_flow, copy(list.anchor), copy(list.tag), start)
            }
            yaml::YAML_MAPPING_START_EVENT => {
                let map = &event.data.mapping_start;
                let is_flow = map.style == yaml::YAML_FLOW_MAPPING_STYLE;
                collection(Kind::Map, is_flow, copy(map.anchor), copy(map.tag), start)
            }
            _ => LEAVE,
        }
    }
}

fn collection(kind: Kind, is_flow: bool, anchor: Option<String>, tag: Option<String>, start: usize) -> Step {
    let style = Some(if is_flow { Style::Flow } else { Style::Block });
    Step {
        kind: Some(kind),
        value: String::new(),
        style,
        anchor,
        tag,
        start,
    }
}

const OTHER_IN_YAML11: [&str; 6] = [
    "unusual-anchor-name",
    "mark-in-brackets",
    "empty-key-in-brackets",
    "no-space-after-colon",
    "late-byte-order-mark",
    "text-without-indentation",
];

/// The parser collects no more, so a later one of another kind is missing.
const MOST_REMARKS: usize = 100;

/// True if libyaml is known to follow other rules for this text. U+0085, U+2028 and U+2029 are not looked at.
pub fn has_other_rules(tree: &Tree) -> bool {
    let has_remark = tree
        .remarks()
        .iter()
        .any(|remark| OTHER_IN_YAML11.contains(&remark.code));
    let is_cut = tree.remarks().len() >= MOST_REMARKS;
    // the official test suite and libyaml disagree on blanks at the very end of block text
    let is_disputed = tree.text().ends_with([' ', '\t']);
    // %00 in a tag ends a C string, and libyaml often refuses lines with only a tab or a comment after one
    let mut lines = tree.text().split(['\n', '\r']);
    let has_tab = lines.any(|line| {
        let rest = line.trim_start_matches([' ', '\t']);
        line[..line.len() - rest.len()].contains('\t') && (rest.is_empty() || rest.starts_with('#'))
    });
    has_remark || is_cut || is_disputed || has_tab || tree.text().contains("%00")
}

/// True for `[a, ? , ]`, an entry in brackets with `?` and an empty key. libyaml reads it, but not `[a, ? : b, ]`.
fn has_question_mark_without_a_key(tree: &Tree) -> bool {
    let is_empty = |key: NodeId| {
        let node = tree.node(key);
        node.style == Style::Empty && node.anchor.is_none() && node.tag.is_none()
    };
    let roots = tree.documents().iter().filter_map(|document| document.root);
    let mut all = roots.flat_map(|root| tree.below(root));
    all.any(|entry| {
        let is_in_list = tree
            .parent(entry)
            .is_some_and(|around| tree.node(around).kind == Kind::List);
        is_in_list
            && tree.node(entry).style == Style::Flow
            && tree.raw(tree.node(entry).span).starts_with('?')
            && tree.entries(entry).any(|(key, _)| is_empty(key))
    })
}

pub const JUDGE: Judge = Judge {
    read,
    has_other_rules: |text| {
        let tree = read_yaml(text);
        has_old_break(text) || has_other_rules(&tree) || has_question_mark_without_a_key(&tree)
    },
};

/// Hides the line breaks that only YAML 1.1 knows behind letters of the same length.
fn read_old_breaks_as_text(text: &str) -> Option<Vec<Vec<Step>>> {
    if !has_old_break(text) {
        return read(text);
    }
    let letters = [
        ('\u{85}', '\u{780}'..='\u{7A5}'),
        ('\u{2028}', '\u{E000}'..='\u{E0FF}'),
        ('\u{2029}', '\u{E100}'..='\u{E1FF}'),
    ];
    let capitals = text.to_ascii_uppercase();
    // an escape can stand for the letter too
    let is_new = |letter: &char| !capitals.contains(*letter) && !capitals.contains(&format!("{:04X}", *letter as u32));
    let mut hidden = text.to_string();
    let mut pairs = Vec::new();
    for (old_break, mut letters) in letters {
        let letter = letters.find(is_new)?;
        hidden = hidden.replace(old_break, &letter.to_string());
        pairs.push((letter, old_break.to_string()));
    }
    let mut documents = read(&hidden)?;
    for step in documents.iter_mut().flatten() {
        for (letter, old_break) in &pairs {
            step.value = step.value.replace(*letter, old_break);
        }
    }
    Some(documents)
}

/// The first difference, `None` if libyaml refuses the text.
pub fn difference(tree: &Tree) -> Option<String> {
    let theirs = read_old_breaks_as_text(tree.text())?;
    let ours = steps(tree);
    if ours.len() != theirs.len() {
        return Some(format!("{} documents, libyaml has {}", ours.len(), theirs.len()));
    }
    for (ours, theirs) in ours.into_iter().flatten().zip(theirs.into_iter().flatten()) {
        // the two place a missing value differently
        let is_empty = ours.value.is_empty() && ours.style == Some(Style::Plain);
        let start = if is_empty { theirs.start } else { ours.start };
        if (Step { start, ..ours.clone() }) != theirs {
            return Some(format!("{ours:?}, libyaml has {theirs:?}"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// More remarks than the parser collects.
    fn many_remarks() -> String {
        format!("a: \"{}\"\n", "\nx".repeat(MOST_REMARKS))
    }

    #[test]
    fn a_line_break_of_yaml_1_1_is_text() {
        for old_break in ['\u{85}', '\u{2028}', '\u{2029}'] {
            for text in [
                format!("a: \"b\n {old_break}\n c\"\n"),
                format!("a: 'b {old_break} c'\n"),
                format!("a: b{old_break}c\n"),
                format!("a: |\n  b{old_break}  c\n"),
                format!("# b{old_break}c\na: \"\\N\\L\\P\\u0780\\uE000\\uE100{old_break}\"\n"),
            ] {
                let tree = read_yaml(&text);
                assert_eq!(tree.problems(), [], "{text:?}");
                assert!(!has_other_rules(&tree), "{text:?}");
                assert!(read_old_breaks_as_text(&text).is_some(), "{text:?}");
                assert_eq!(difference(&tree), None, "{text:?}");
            }
        }
    }

    #[test]
    fn another_difference_beside_a_line_break_of_yaml_1_1_is_found() {
        for text in ["a: \u{85}\nb: [?c]\n", "a: \"\u{2028}\"\nb: [?c]\n"] {
            assert!(difference(&read_yaml(text)).is_some(), "{text:?}");
        }
    }

    #[test]
    fn a_known_difference_behind_many_remarks_is_known() {
        let text = many_remarks() + "b: [?c]\n";
        let tree = read_yaml(&text);
        assert_eq!(tree.problems(), []);
        assert!(difference(&tree).is_some());
        assert!(has_other_rules(&tree));
    }

    #[test]
    fn a_question_mark_without_a_key_can_get_no_value_in_libyaml() {
        for (old, new) in [
            ("[a, ? , ]\n", "[a, ? : b , ]\n"),
            ("[? : , ]\n", "[? : b , ]\n"),
            ("a: [? # c\n , ]\n", "a: [? : b # c\n , ]\n"),
        ] {
            assert!(read(old).is_some() && read(new).is_none(), "{old:?}");
            assert!((JUDGE.has_other_rules)(old), "{old:?}");
        }
        for (old, new) in [
            ("[? a, ]\n", "[? a: b, ]\n"),
            ("[? \"\", ]\n", "[? \"\": b, ]\n"),
            ("[? &a , ]\n", "[? &a : b, ]\n"),
            ("[{? }]\n", "[{? : b }]\n"),
            ("{? , a: 1}\n", "{? : b , a: 1}\n"),
            ("- ? \n", "- ? \n  : b\n"),
        ] {
            assert!(read(old).is_some() && read(new).is_some(), "{old:?}");
            assert!(!(JUDGE.has_other_rules)(old), "{old:?}");
        }
    }

    #[test]
    fn as_a_judge_it_stays_away_from_line_breaks_of_yaml_1_1() {
        assert!((JUDGE.has_other_rules)("a: b\u{85}c\n"));
        assert!((JUDGE.has_other_rules)(&(many_remarks() + "b: \u{2028}\n")));
        assert!(!(JUDGE.has_other_rules)("a: \"\\N\"\n"));
    }
}
