//! Adds names, blocks and entries to HCL. If neither the file nor Terraform says whether a new name is a block or a map,
//! nothing is added.

use super::data::Data;
use super::edit::{Plan, Value, change, comma_behind, indent_of, root, wrapped};
use super::hcl::{check_keys, comments_end, ends_with_mark, is_calculated, is_name, key_in_path, written};
use super::{Dialect, Hcl, Origin, Statement};
use crate::change::{Action, Edit};
use crate::lines::{first_break, is_blank_line, is_first_on_line, line_start_of_text, next_line, slice, text_start};
use crate::path::{Path, Position, Step};
use crate::problem::{Note, Problem, Result};
use crate::suggest::path_of;
use crate::text::Span;
use crate::tree::{Kind, NodeId, TokenKind, Tree};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shape {
    /// With this many labels.
    Block(usize),
    /// Behind a `=`.
    Value,
}

/// A new part of a block or of the file.
enum New {
    Pair(String, String),
    /// Its type and labels as they are written, and what is in it.
    Block(Vec<String>, Vec<New>),
}

/// What Terraform itself knows. The blocks of a resource are only known to its provider.
fn known(around: Option<&str>, name: &str) -> Option<Shape> {
    use Shape::{Block, Value};
    let shape = match (around, name) {
        (None, "terraform" | "locals" | "moved" | "import" | "removed") => Block(0),
        (None, "variable" | "output" | "provider" | "module" | "check") => Block(1),
        (None, "resource" | "data" | "ephemeral") => Block(2),
        (Some("terraform"), "required_providers" | "cloud") | (Some("cloud"), "workspaces") => Block(0),
        (Some("terraform"), "backend" | "provider_meta") => Block(1),
        (Some("resource" | "data" | "ephemeral"), "lifecycle" | "connection") => Block(0),
        (Some("resource" | "data" | "ephemeral"), "provisioner" | "dynamic") => Block(1),
        (Some("lifecycle"), "precondition" | "postcondition") => Block(0),
        (Some("output"), "precondition") | (Some("variable"), "validation") => Block(0),
        (Some("check"), "assert") | (Some("dynamic"), "content") | (Some("provisioner"), "connection") => Block(0),
        (Some("check"), "data") => Block(2),
        (Some("locals" | "variable" | "output" | "module" | "required_providers"), _) => Value,
        (Some(_), "tags" | "labels" | "annotations" | "triggers" | "keepers") => Value,
        _ => return None,
    };
    Some(shape)
}

/// The names at the top of the files of Terragrunt, Packer, Nomad and Docker Bake.
fn known_in_hcl(name: &str) -> Option<Shape> {
    match name {
        "inputs" => Some(Shape::Value),
        "locals" | "terraform" | "remote_state" | "dependencies" | "packer" | "build" => Some(Shape::Block(0)),
        "include" | "dependency" | "generate" | "feature" | "variable" => Some(Shape::Block(1)),
        "job" | "target" | "group" => Some(Shape::Block(1)),
        "source" | "data" => Some(Shape::Block(2)),
        _ => None,
    }
}

struct Adding<'tree, 'text> {
    tree: &'tree Tree<'text>,
    newline: &'text str,
}

/// Adds what is missing below a block, below the file, or `[+]` behind a block.
pub(super) fn add(tree: &Tree, around: NodeId, missing: &[Step], value: &Value, problem: Problem) -> Result<Plan> {
    let adding = Adding {
        tree,
        newline: first_break(tree.text()),
    };
    let mut expected = Data::of(tree, root(tree)?);
    let is_item = missing.first().and_then(Step::as_position) == Some(Position::End);
    let (container, new, above, path) = if is_item {
        let siblings = |statement: &&Statement| statement.is_header && tree.is_within(statement.node, around);
        let is_direct = |statement: &&Statement| {
            statement.node == around || tree.parent(statement.node) == Some(around) && tree.is_block(statement.node)
        };
        let mut blocks = tree.statements().iter().filter(siblings).filter(is_direct);
        let Some(last) = blocks.next_back() else {
            return Err(problem);
        };
        let names = adding.names(last);
        let first = names.first().map(String::as_str).unwrap_or_default();
        if tree.dialect() == Some(Dialect::Hcl(Hcl::Terraform))
            && matches!(
                first,
                "resource" | "data" | "ephemeral" | "module" | "variable" | "output"
            )
            && adding.container(last.node) == tree.first_root()
        {
            let message = format!("Terraform allows only one block {}", names.join("."));
            return Err(Problem::new("only-one-block", message, "give the new one another name"));
        }
        let rest = missing.get(1..).unwrap_or_default();
        let list = path_of(tree, around);
        let count = match tree.node(around).kind {
            Kind::List => tree.children(around).count(),
            _ => 1,
        };
        let here = list.join(Step::Index(count));
        let (body, steps) = adding.body(&names, &here, rest, value)?;
        let written = last.keys.iter().map(|key| tree.raw(*key).to_string()).collect();
        expected.several_blocks(&list);
        let path: Path = here.steps().iter().chain(&steps).cloned().collect();
        let container = adding.container(last.node).unwrap_or(around);
        (container, New::Block(written, body), Some(last), path)
    } else {
        // a type or a label that other blocks have too
        let mut container = around;
        let mut steps = Vec::new();
        while tree.origin(container) == Some(Origin::Implied)
            && let Some(parent) = tree.parent(container)
        {
            steps.extend(path_of(tree, container).steps().last().cloned());
            container = parent;
        }
        steps.reverse();
        steps.extend_from_slice(missing);
        let here = path_of(tree, container);
        let names = adding.header(container).map(|header| adding.names(header));
        let (new, steps) = adding.build(&names.unwrap_or_default(), &here, &steps, value)?;
        let path: Path = here.steps().iter().chain(&steps).cloned().collect();
        let same = |statement: &&Statement| match (&new, statement.keys.first()) {
            (New::Block(names, _), Some(key)) => {
                statement.is_header && names.first().is_some_and(|name| name == tree.raw(*key))
            }
            _ => false,
        };
        let above = adding.inside(container).rev().find(same);
        (container, new, above, path)
    };
    if !expected.set(&path, value.data.clone()) {
        return Err(problem);
    }
    let edits = match (&new, above) {
        (New::Pair(..), _)
            if tree.parent(container).is_none() && tree.dialect() == Some(Dialect::Hcl(Hcl::Terraform)) =>
        {
            let message = format!("a .tf file has only blocks at its top, and {path} is a single value");
            return Err(Problem::new(
                "no-place",
                message,
                format!("name its block too, such as locals.{path}"),
            ));
        }
        _ => adding.edits(container, &new, above),
    };
    let around = path_of(tree, container).steps().len();
    let (what, count) = match (&new, is_item) {
        // the number of the new block is a step too
        (New::Block(names, _), _) => ("block", names.len() + usize::from(is_item)),
        (New::Pair(..), _) => ("key", 1),
    };
    let shown: Path = path.steps().iter().take(around + count).cloned().collect();
    Ok(Plan {
        edits,
        notes: vec![Note::new(format!("{shown} is a new {what}"))],
        changes: vec![change(&path, Action::Add(value.text.clone()))],
        expected,
    })
}

impl<'tree> Adding<'tree, '_> {
    /// The type and the labels of a block.
    fn names(&self, header: &Statement) -> Vec<String> {
        let name = |key: &Span| {
            let raw = self.tree.raw(*key);
            super::hcl::text_of(raw).into_owned()
        };
        header.keys.iter().map(name).collect()
    }

    fn header(&self, block: NodeId) -> Option<&'tree Statement> {
        let mut statements = self.tree.statements().iter();
        statements.find(|statement| statement.is_header && statement.node == block)
    }

    /// The block or the file around something.
    fn container(&self, id: NodeId) -> Option<NodeId> {
        let tree = self.tree;
        let is_container = |id: &NodeId| tree.origin(*id) == Some(Origin::Header);
        std::iter::successors(tree.parent(id), |id| tree.parent(*id)).find(is_container)
    }

    /// The lines and blocks directly in a block.
    fn inside(&self, container: NodeId) -> impl DoubleEndedIterator<Item = &'tree Statement> {
        let is_inside = move |statement: &&Statement| self.container(statement.node) == Some(container);
        self.tree.statements().iter().filter(is_inside)
    }

    /// What this name is in blocks of the same kind, or else what Terraform says.
    fn shape(&self, around: &[String], name: &str) -> Option<Shape> {
        let dialect = self.tree.dialect();
        if dialect == Some(Dialect::Hcl(Hcl::Variables)) {
            return Some(Shape::Value);
        }
        let mut found: Vec<(bool, Shape)> = Vec::new();
        for statement in self.tree.statements() {
            let names = self.names(statement);
            if names.first().is_none_or(|first| first != name) {
                continue;
            }
            let container = self
                .container(statement.node)
                .and_then(|container| self.header(container));
            let other = container.map(|header| self.names(header)).unwrap_or_default();
            if other.first() == around.first() {
                let shape = if statement.is_header {
                    Shape::Block(names.len() - 1)
                } else {
                    Shape::Value
                };
                found.push((other.get(1) == around.get(1), shape));
            }
        }
        // the same type of resource counts more
        let has_close = found.iter().any(|(is_close, _)| *is_close);
        found.retain(|(is_close, _)| *is_close == has_close);
        found.dedup();
        match found.as_slice() {
            [(_, shape)] => Some(*shape),
            [] if dialect == Some(Dialect::Hcl(Hcl::Terraform)) => known(around.first().map(String::as_str), name),
            [] if around.is_empty() => known_in_hcl(name),
            _ => None,
        }
    }

    /// Makes a line or a block out of the missing steps. Returns them without the `[+]` of a first block.
    fn build(&self, around: &[String], here: &Path, steps: &[Step], value: &Value) -> Result<(New, Vec<Step>)> {
        let keys: Vec<&str> = steps.iter().map_while(Step::as_key).collect();
        let Some((name, labels)) = keys.split_first() else {
            return Err(Problem::new("no-place", format!("{here} needs a name here"), ""));
        };
        let path = here.join(Step::Key((*name).to_string()));
        if !is_name(name) {
            let message = format!("{path} cannot be a name in HCL");
            return Err(Problem::new("wrong-key", message, "use letters, digits, _ and -"));
        }
        let rest = steps.get(keys.len()..).unwrap_or_default();
        let is_item = rest.first().and_then(Step::as_position) == Some(Position::End);
        let is_block_item = is_item && (rest.len() > 1 || value.entries.is_some());
        let count = match self.shape(around, name) {
            Some(Shape::Block(count)) => count,
            None if is_block_item => labels.len(),
            None if steps.len() > 1 && !(is_item && steps.len() == 2) => return Err(unclear(&path, steps)),
            Some(Shape::Value) | None => {
                let rest = steps.get(1..).unwrap_or_default();
                check_keys(rest)?;
                let text = wrapped(rest, &value.text, key_in_path)?;
                return Ok((New::Pair((*name).to_string(), text), steps.to_vec()));
            }
        };
        let Some(labels) = labels.get(..count) else {
            let missing = if count - labels.len() == 1 {
                "a name"
            } else {
                "two names"
            };
            let message = format!("a block {name} needs {missing} behind {path}");
            return Err(Problem::new("missing-label", message, "write it as TYPE.NAME.KEY"));
        };
        let header = steps.get(..=count).unwrap_or_default();
        let rest = steps.get(count + 1..).unwrap_or_default();
        let rest = match rest.first().and_then(Step::as_position) {
            Some(Position::End) => rest.get(1..).unwrap_or_default(),
            _ => rest,
        };
        let names: Vec<String> = std::iter::once(name).chain(labels).map(ToString::to_string).collect();
        let here = here.steps().iter().chain(header).cloned().collect();
        let (body, steps) = self.body(&names, &here, rest, value)?;
        let labels = labels.iter().map(|label| written(label, true));
        let written = std::iter::once((*name).to_string()).chain(labels).collect();
        Ok((New::Block(written, body), header.iter().cloned().chain(steps).collect()))
    }

    /// What is in a new block.
    fn body(&self, names: &[String], here: &Path, rest: &[Step], value: &Value) -> Result<(Vec<New>, Vec<Step>)> {
        if !rest.is_empty() {
            let (new, steps) = self.build(names, here, rest, value)?;
            return Ok((vec![new], steps));
        }
        let Some(entries) = &value.entries else {
            let message = format!("{here} is a block, and the new value is {}", value.kind);
            let hint = "name a key in it, or write all of it as { key = \"value\" }";
            return Err(Problem::new("not-a-map", message, hint));
        };
        Ok((self.entries(names, here, entries)?, Vec::new()))
    }

    fn entries(&self, names: &[String], here: &Path, entries: &[(String, Value)]) -> Result<Vec<New>> {
        let entry = |(key, value): &(String, Value)| {
            let (new, _) = self.build(names, here, &[Step::Key(key.clone())], value)?;
            Ok(new)
        };
        entries.iter().map(entry).collect()
    }

    fn edits(&self, container: NodeId, new: &New, above: Option<&Statement>) -> Vec<Edit> {
        let (tree, text, newline) = (self.tree, self.tree.text(), self.newline);
        let span = tree.node(container).span;
        let is_file = tree.parent(container).is_none();
        let outer = self.header(container).filter(|_| !is_file);
        let outer = outer.map_or("", |header| indent_of(text, header.span.start as usize));
        let is_line = |statement: &&Statement| is_first_on_line(text, statement.span.start as usize);
        let first = self.inside(container).find(is_line);
        let indent = match first {
            Some(first) => indent_of(text, first.span.start as usize).to_string(),
            None if is_file => String::new(),
            None => format!("{outer}{}", self.unit()),
        };
        let shown = |width| self.shown(new, &indent, width);
        let (open, close) = if is_file {
            (text_start(text), text.len())
        } else {
            (span.start as usize + 1, span.end as usize - 1)
        };
        // name { a = 1 }
        if !is_file && !is_first_on_line(text, close) {
            let inside = slice(text, open, close);
            let start = open + inside.len() - inside.trim_start().len();
            let end = close.min(open + inside.trim_end().len()).max(open);
            let line = self.inside(container).rfind(|statement| !statement.is_header);
            let width = line.map_or(0, |line| self.width(line));
            let after = format!("{newline}{}{newline}{outer}", shown(width));
            return if inside.trim().is_empty() {
                vec![edit(open, close, after)]
            } else {
                vec![edit(open, start, format!("{newline}{indent}")), edit(end, close, after)]
            };
        }
        // behind the last thing in the block, with its comments
        let last = open + slice(text, open, close).trim_end().len();
        let is_empty = slice(text, open, last).trim().is_empty();
        let line = self.inside(container).rfind(|statement| !statement.is_header);
        match (new, above, line) {
            (New::Pair(..), _, Some(line)) => {
                let at = comments_end(tree, line.span.end as usize);
                vec![edit(at, at, format!("{newline}{}", shown(self.width(line))))]
            }
            (New::Pair(..), _, None) if !is_file && self.inside(container).next().is_some() => {
                let at = comments_end(tree, open);
                let gap = if is_blank_line(text, next_line(text, at)) {
                    ""
                } else {
                    newline
                };
                vec![edit(at, at, format!("{newline}{}{gap}", shown(0)))]
            }
            (New::Block(..), Some(block), _) => {
                let at = comments_end(tree, block.span.end as usize);
                let gap = if is_file || self.has_gap_above(container, block) {
                    newline
                } else {
                    ""
                };
                vec![edit(at, at, format!("{newline}{gap}{}", shown(0)))]
            }
            _ if is_file && is_empty => vec![edit(last, last, format!("{}{newline}", shown(0)))],
            _ => {
                let is_line = !is_file && matches!(new, New::Pair(..));
                let gap = if is_empty || is_line { "" } else { newline };
                vec![edit(last, last, format!("{newline}{gap}{}", shown(0)))]
            }
        }
    }

    /// True if an empty line is between this block and the same one before it, or if there is none before it.
    fn has_gap_above(&self, container: NodeId, block: &Statement) -> bool {
        let text = self.tree.text();
        let name = |statement: &Statement| statement.keys.first().map(|key| self.tree.raw(*key));
        let before = |other: &&Statement| other.span.start < block.span.start;
        let before = self.inside(container).rfind(before);
        before.is_none_or(|before| {
            let between = slice(text, before.span.end as usize, block.span.start as usize);
            name(before) != name(block)
                || crate::lines::lines(between)
                    .skip(1)
                    .any(|line| line.trim().is_empty() && line.ends_with('\n'))
        })
    }

    /// How far the lines in a block are to the right of its first line.
    fn unit(&self) -> String {
        let text = self.tree.text();
        let indent = |statement: &Statement| indent_of(text, statement.span.start as usize);
        let unit = |statement: &'tree Statement| {
            let around = self
                .container(statement.node)
                .and_then(|container| self.header(container))?;
            let unit = indent(statement).strip_prefix(indent(around))?;
            let is_line = is_first_on_line(text, statement.span.start as usize);
            (is_line && !unit.is_empty()).then(|| unit.to_string())
        };
        self.tree
            .statements()
            .iter()
            .find_map(unit)
            .unwrap_or_else(|| "  ".into())
    }

    /// Where the `=` is in the line above, so that the new one can be below it.
    fn width(&self, line: &Statement) -> usize {
        let tree = self.tree;
        let key = line
            .keys
            .first()
            .filter(|_| is_aligned(tree.raw(tree.node(line.node).span)));
        key.map_or(0, |key| width_of(tree, *key))
    }

    fn shown(&self, new: &New, indent: &str, width: usize) -> String {
        let newline = self.newline;
        match new {
            New::Pair(key, value) => {
                format!("{indent}{key:<width$} = {}", crate::lines::with_breaks(value, newline))
            }
            New::Block(names, body) if body.is_empty() => format!("{indent}{} {{}}", names.join(" ")),
            New::Block(names, body) => {
                let inner = format!("{indent}{}", self.unit());
                let length = |new: &New| match new {
                    New::Pair(key, value) if !value.contains('\n') => key.chars().count(),
                    _ => 0,
                };
                let width = body.iter().map(length).max().unwrap_or_default();
                let mut lines = String::new();
                for (number, new) in body.iter().enumerate() {
                    if number > 0 && matches!(new, New::Block(..)) {
                        lines.push_str(newline);
                    }
                    lines.push_str(&self.shown(new, &inner, width));
                    lines.push_str(newline);
                }
                format!("{indent}{} {{{newline}{lines}{indent}}}", names.join(" "))
            }
        }
    }
}

/// How many labels a block with this new name needs. `None` if it is no block.
pub(super) fn count_labels(tree: &Tree, path: &Path) -> Result<Option<usize>> {
    let adding = Adding {
        tree,
        newline: first_break(tree.text()),
    };
    let Some((around, name)) = path.split_last() else {
        return Ok(None);
    };
    let around = tree.find(0, &around)?.value;
    let names = adding.header(around).map(|header| adding.names(header));
    let shape = name
        .as_key()
        .and_then(|name| adding.shape(&names.unwrap_or_default(), name));
    Ok(match shape {
        Some(Shape::Block(count)) => Some(count),
        _ => None,
    })
}

fn edit(start: usize, end: usize, text: String) -> Edit {
    Edit {
        span: Span::new(start, end),
        text,
    }
}

fn unclear(path: &Path, steps: &[Step]) -> Problem {
    let message = format!("{path} is not there, and it is not clear if it is a block or a map");
    let key = steps.last().and_then(Step::as_key).unwrap_or("key");
    let hint = format!("write {path}[+] for a block, or set {path} to a whole map such as '{{ {key} = ... }}'");
    Problem::new("unclear-name", message, hint)
}

/// `terraform fmt` puts no `=` below the one of a value in brackets with several lines.
fn is_aligned(value: &str) -> bool {
    !value.contains('\n') || value.starts_with("<<")
}

/// The width of a key with the blanks behind it but one.
fn width_of(tree: &Tree, key: Span) -> usize {
    let mark = tree.tokens().partition_point(|token| token.span.start < key.end);
    let mut marks = tree.tokens().iter().skip(mark);
    let mark = marks.find(|token| matches!(token.kind, TokenKind::Equals | TokenKind::Colon));
    let end = mark.map_or(key.end, |mark| mark.span.start);
    let width = slice(tree.text(), key.start as usize, end as usize).chars().count();
    width.saturating_sub(1)
}

/// Adds an entry to a map in braces, in the style of the entry above it.
pub(super) fn in_map(tree: &Tree, map: NodeId, steps: &[Step], value: &Value) -> Result<Vec<Edit>> {
    let (text, newline) = (tree.text(), first_break(tree.text()));
    let span = tree.node(map).span;
    let Some((name, rest)) = steps
        .split_first()
        .and_then(|(first, rest)| Some((first.as_key()?, rest)))
    else {
        return Err(Problem::new("no-place", "a map needs a key here", ""));
    };
    check_keys(steps)?;
    let value = wrapped(rest, &value.text, key_in_path)?;
    let (open, close) = (span.start as usize + 1, span.end as usize - 1);
    let Some((key, last)) = tree.entries(map).last() else {
        let pair = format!("{} = {value}", key_in_path(name));
        let inside = slice(text, open, close);
        if !inside.contains('\n') {
            let gap = if inside.trim().is_empty() { "" } else { " " };
            let at = open + inside.trim_end().len();
            return Ok(vec![edit(at, close, format!("{gap} {pair} "))]);
        }
        let last = open + inside.trim_end().len();
        let indent = format!("{}  ", indent_of(text, line_start_of_text(text, close)));
        return Ok(vec![edit(last, last, format!("{newline}{indent}{pair}"))]);
    };
    let key_span = tree.node(key).span;
    let mut keys = tree.entries(map).map(|(key, _)| tree.raw(tree.node(key).span));
    let name = if keys.all(|key| key.starts_with('"')) && !is_calculated(name) {
        written(name, false)
    } else {
        key_in_path(name)
    };
    let between = slice(text, key_span.end as usize, tree.node(last).span.start as usize);
    let mark = if between.trim_start().starts_with(':') {
        ':'
    } else {
        '='
    };
    let (before, after) = between.split_once(mark).unwrap_or((" ", " "));
    let space = |part: &str| if part.is_empty() { "" } else { " " };
    let (start, end) = (key_span.start as usize, tree.node(last).span.end as usize);
    let comma = comma_behind(tree, end);
    let line = comments_end(tree, comma.unwrap_or(end));
    let is_own_line = is_first_on_line(text, start) && line < close;
    let last = tree.raw(tree.node(last).span);
    let width = if is_own_line && !before.is_empty() && is_aligned(last) {
        width_of(tree, key_span)
    } else {
        0
    };
    let pair = format!("{name:<width$}{}{mark}{}{value}", space(before), space(after));
    if !is_own_line {
        let gap = if ends_with_mark(last) { newline } else { ", " };
        return Ok(vec![edit(end, end, format!("{gap}{pair}"))]);
    }
    let comma = if comma.is_some() { "," } else { "" };
    let indent = indent_of(text, start);
    Ok(vec![edit(line, line, format!("{newline}{indent}{pair}{comma}"))])
}
