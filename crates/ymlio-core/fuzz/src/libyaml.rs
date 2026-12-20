//! The C library libyaml, translated to Rust, as a judge.

use std::ffi::CStr;
use std::mem::MaybeUninit;
use unsafe_libyaml as yaml;
use ymlio_core::{Kind, Style, Tree, Visit};

/// What a node or the end of a collection holds.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Step {
    pub kind: Option<Kind>,
    pub value: String,
    pub style: Option<Style>,
    pub anchor: Option<String>,
    pub tag: Option<String>,
    /// The first byte, with anchor and tag.
    pub start: usize,
}

const LEAVE: Step = Step { kind: None, value: String::new(), style: None, anchor: None, tag: None, start: 0 };

/// All documents as libyaml reads them, or `None` if it refuses the text.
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
        // without an encoding it skips the mark at the start, but does not count it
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
    Step { kind: Some(kind), value: String::new(), style, anchor, tag, start }
}

/// The documents as our parser reads them, in the form of libyaml.
pub fn ours(tree: &Tree) -> Vec<Vec<Step>> {
    let steps = |root| tree.walk(root).map(|visit| {
        let Visit::Enter(id) = visit else { return LEAVE };
        let node = tree.node(id);
        Step {
            kind: Some(node.kind),
            value: tree.value(id).into_owned(),
            style: Some(if node.style == Style::Empty { Style::Plain } else { node.style }),
            anchor: tree.anchor(id).map(String::from),
            // a text of C ends at a zero byte, which a tag can only have as %00
            tag: tree.explicit_tag(id).map(|tag| tag.split('\0').next().unwrap_or_default().into()),
            start: node.outer_start as usize,
        }
    });
    tree.documents().iter().map(|document| document.root.into_iter().flat_map(steps).collect()).collect()
}

/// The first thing that both read differently, `None` if libyaml refuses the text.
pub fn difference(tree: &Tree) -> Option<String> {
    let theirs = read(tree.text())?;
    let ours = ours(tree);
    if ours.len() != theirs.len() {
        return Some(format!("{} documents, libyaml has {}", ours.len(), theirs.len()));
    }
    for (ours, theirs) in ours.into_iter().flatten().zip(theirs.into_iter().flatten()) {
        // both have their own rule for the place of a value that is not there
        let is_empty = ours.value.is_empty() && ours.style == Some(Style::Plain);
        let start = if is_empty { theirs.start } else { ours.start };
        if (Step { start, ..ours.clone() }) != theirs {
            return Some(format!("{ours:?}, libyaml has {theirs:?}"));
        }
    }
    None
}
