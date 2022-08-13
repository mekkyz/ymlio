//! `locate [--strict] [--template] [--events] FILE...` writes one line of JSON per file with all nodes, comments, anchors
//! and aliases and their places, so that other parsers can be compared with this one. `@LIST` reads the names from a
//! file, `-` is the standard input, and `--events` writes the form of the official test suite.

use std::fmt::Write as _;
use std::io::{Read, Write};
use std::process::ExitCode;
use ymlio_core::{Kind, NodeId, Options, Problem, Style, Templates, Tree, Visit, parse_with, text};

fn main() -> std::io::Result<ExitCode> {
    let mut options = Options::default();
    let mut wants_events = false;
    let mut names = Vec::new();
    for argument in std::env::args().skip(1) {
        match argument.as_str() {
            "--strict" => options.is_strict = true,
            "--template" => options.templates = Templates::Always,
            "--events" => wants_events = true,
            _ => match argument.strip_prefix('@') {
                Some(list) => names.extend(std::fs::read_to_string(list)?.lines().map(String::from)),
                None => names.push(argument),
            },
        }
    }
    let mut output = std::io::BufWriter::new(std::io::stdout().lock());
    let mut has_problem = false;
    for name in &names {
        let mut data = Vec::new();
        let result = match name.as_str() {
            "-" => std::io::stdin().read_to_end(&mut data).map(drop),
            _ => std::fs::read(name).map(|content| data = content),
        };
        let unreadable = |error: std::io::Error| Problem::new("unreadable", error.to_string(), "");
        match result.map_err(unreadable).and_then(|()| text::decode(&data)) {
            Ok(text) => {
                let tree = parse_with(text, options);
                has_problem |= !tree.problems().is_empty();
                output.write_all(
                    if wants_events {
                        events(&tree)
                    } else {
                        report(name, &tree)
                    }
                    .as_bytes(),
                )?;
            }
            Err(problem) => {
                has_problem = true;
                let (name, message) = (json(name), json(&problem.to_string()));
                writeln!(
                    output,
                    "{{\"file\":{name},\"errors\":[{{\"code\":\"unreadable\",\"message\":{message}}}]}}"
                )?;
            }
        }
    }
    output.flush()?;
    Ok(ExitCode::from(u8::from(has_problem)))
}

fn json(text: &str) -> String {
    let mut json = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => json.push_str("\\\""),
            '\\' => json.push_str("\\\\"),
            '\n' => json.push_str("\\n"),
            '\t' => json.push_str("\\t"),
            '\r' => json.push_str("\\r"),
            '\0'..='\x1F' | '\x7F' => json.push_str(&format!("\\u{:04x}", u32::from(character))),
            _ => json.push(character),
        }
    }
    json.push('"');
    json
}

fn report(name: &str, tree: &Tree) -> String {
    let problems: Vec<_> = tree
        .problems()
        .iter()
        .cloned()
        .chain(tree.unknown_aliases())
        .map(problem)
        .collect();
    let remarks: Vec<_> = tree.remarks().iter().cloned().map(problem).collect();
    let comments: Vec<_> = tree
        .comments()
        .map(|comment| format!("[{},{}]", comment.span.start, comment.span.end))
        .collect();
    let mut nodes = Vec::new();
    for (number, root) in tree
        .documents()
        .iter()
        .enumerate()
        .filter_map(|(number, document)| Some((number, document.root?)))
    {
        let mut depth = 0;
        for visit in tree.walk(root) {
            match visit {
                Visit::Enter(id) => {
                    nodes.push(node(tree, id, number, depth));
                    depth += usize::from(tree.node(id).is_collection());
                }
                Visit::Leave(_) => depth -= 1,
            }
        }
    }
    format!(
        "{{\"file\":{},\"documents\":{},\"template\":{},\"tokens\":{},\"covered\":{},\"expanded\":{},\"errors\":[{}],\
         \"remarks\":[{}],\"comments\":[{}],\"nodes\":[{}]}}\n",
        json(name),
        tree.documents().len(),
        tree.is_template(),
        tree.tokens().len(),
        tree.is_covered(),
        tree.anchors().expanded(),
        problems.join(","),
        remarks.join(","),
        comments.join(","),
        nodes.join(",")
    )
}

fn problem(problem: Problem) -> String {
    let (line, column, offset) = problem
        .place
        .map_or((0, 0, 0), |place| (place.line, place.column, place.offset));
    format!(
        "{{\"line\":{line},\"column\":{column},\"offset\":{offset},\"code\":\"{}\",\"message\":{},\"hint\":{}}}",
        problem.code,
        json(&problem.message),
        json(&problem.hint)
    )
}

fn node(tree: &Tree, id: NodeId, document: usize, depth: usize) -> String {
    let node = tree.node(id);
    let kind = match node.kind {
        Kind::Map => "map",
        Kind::List => "seq",
        Kind::Scalar => "scalar",
        Kind::Alias => "alias",
    };
    let style = match node.style {
        Style::Block => "block",
        Style::Flow => "flow",
        Style::Plain => "plain",
        Style::Single => "single",
        Style::Double => "double",
        Style::Literal => "literal",
        Style::Folded => "folded",
        Style::Empty => "empty",
    };
    let mut json_text = format!(
        "{{\"document\":{document},\"depth\":{depth},\"kind\":\"{kind}\",\"style\":\"{style}\",\
         \"outer\":{},\"start\":{},\"end\":{}",
        node.outer_start, node.span.start, node.span.end
    );
    // writing into a String cannot fail
    if node.kind != Kind::Alias {
        let _ = write!(json_text, ",\"tag\":{}", json(&tree.tag(id)));
    }
    if !node.is_collection() {
        let _ = write!(json_text, ",\"value\":{}", json(&tree.value(id)));
    }
    if let Some(name) = tree.anchor(id) {
        let _ = write!(json_text, ",\"anchor\":{}", json(name));
    }
    json_text.push_str(if node.has_action { ",\"template\":true}" } else { "}" });
    json_text
}

/// The events in the form of the official test suite, with the mistakes below them.
fn events(tree: &Tree) -> String {
    let mut lines = vec!["+STR".to_string()];
    for document in tree.documents() {
        lines.push(if document.has_start_mark { "+DOC ---" } else { "+DOC" }.into());
        for visit in document.root.iter().flat_map(|root| tree.walk(*root)) {
            lines.push(event(tree, visit));
        }
        lines.push(if document.has_end_mark { "-DOC ..." } else { "-DOC" }.into());
    }
    lines.push("-STR".into());
    for problem in tree.problems() {
        let (line, column) = problem.place.map_or((0, 0), |place| (place.line, place.column));
        lines.push(format!("ERROR {line}:{column} {}: {}", problem.code, problem.message));
    }
    lines.join("\n") + "\n"
}

fn event(tree: &Tree, visit: Visit) -> String {
    let (Visit::Enter(id) | Visit::Leave(id)) = visit;
    let node = tree.node(id);
    let mut line = match (visit, node.kind, node.style) {
        (Visit::Leave(_), Kind::Map, _) => return "-MAP".into(),
        (Visit::Leave(_), ..) => return "-SEQ".into(),
        (_, Kind::Alias, _) => return format!("=ALI *{}", tree.alias(id)),
        (_, Kind::Map, Style::Flow) => "+MAP {}".to_string(),
        (_, Kind::List, Style::Flow) => "+SEQ []".to_string(),
        (_, Kind::Map, _) => "+MAP".to_string(),
        (_, Kind::List, _) => "+SEQ".to_string(),
        (_, Kind::Scalar, _) => "=VAL".to_string(),
    };
    if let Some(anchor) = tree.anchor(id) {
        line.push_str(&format!(" &{anchor}"));
    }
    if let Some(tag) = tree.explicit_tag(id) {
        line.push_str(&format!(" <{tag}>"));
    }
    if node.kind == Kind::Scalar {
        let mark = match node.style {
            Style::Single => '\'',
            Style::Double => '"',
            Style::Literal => '|',
            Style::Folded => '>',
            _ => ':',
        };
        let value = tree
            .value(id)
            .replace('\\', "\\\\")
            .replace('\n', "\\n")
            .replace('\t', "\\t");
        line.push_str(&format!(" {mark}{}", value.replace('\r', "\\r").replace('\x08', "\\b")));
    }
    line
}
