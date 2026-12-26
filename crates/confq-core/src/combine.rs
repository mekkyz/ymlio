//! Combines files into one map or into one stream of documents.

use crate::change::{Action, Change, Changed, apply};
use crate::cut::{Above, Cutter};
use crate::editor::{adapted_breaks, common_break, entry_text};
use crate::entries::Places;
use crate::expected::{Checked, Expected, Item};
use crate::lines::{lines, move_right, next_line, slice, spaces};
use crate::names::{clean, key_for};
use crate::parser::parse;
use crate::path::{Path, Step};
use crate::plan::{Plan, PlannedFile};
use crate::problem::{Note, Problem, Result};
use crate::proof::{Proof, mistake, same_value};
use crate::put::{Site, Way, first_possible, starts_at_first_column, with_value};
use crate::split::{RAW_MARK, filled_documents, mark_of};
use crate::template;
use crate::text::BYTE_ORDER_MARK;
use crate::tree::{Comment, Kind, NodeId, Syntax, TokenKind, Tree};
use crate::write::{double_quoted_lines, literal, parse_plain};
use std::collections::{HashMap, HashSet};

/// A file to combine or to put back.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct File {
    /// The name, with `/` between folders.
    pub name: String,
    /// The content.
    pub text: String,
    /// Plain text, stored below `__RAW`. Otherwise it is YAML.
    pub is_text: bool,
    /// The key to use instead of the name.
    pub key: Option<String>,
}

impl File {
    /// A YAML file.
    pub fn yaml(name: impl Into<String>, text: impl Into<String>) -> File {
        File {
            name: name.into(),
            text: text.into(),
            ..File::default()
        }
    }

    /// A file that is not YAML.
    pub fn text(name: impl Into<String>, text: impl Into<String>) -> File {
        File {
            is_text: true,
            ..File::yaml(name, text)
        }
    }
}

/// Combines files into one map with a key per file. Files that are not YAML go below `__RAW`.
pub fn combine(files: &[File]) -> Result<Changed> {
    extend("", files)
}

/// Adds files at the end of an existing map.
pub fn extend(existing: &str, files: &[File]) -> Result<Changed> {
    let tree = parse(existing);
    let base = Places::new(&tree);
    let column = check_base(&base)?;
    let others = files.iter().filter(|file| !file.is_text).map(|file| file.text.as_str());
    let newline = common_break(existing, others);
    let mut work = Combiner {
        newline,
        column,
        names: HashMap::new(),
        anchors: tree.anchor_names().map(str::to_string).collect(),
        notes: Vec::new(),
    };
    let old = base.root(0).filter(|root| !base.is_absent(*root));
    for (key, _) in old.into_iter().flat_map(|root| tree.entries(root)) {
        work.names.insert(tree.value(key).into_owned(), None);
    }
    let mut text = match base.closing(0) {
        Some(change) => apply(existing, &[change])?,
        None => existing.to_string(),
    };
    if !text.trim_start_matches(BYTE_ORDER_MARK).is_empty() && !text.ends_with(['\n', '\r']) {
        text.push_str(newline);
    }
    if old.is_some() && ends_with_comment(&base, column) && !files.is_empty() {
        // directly above a new key the comment would belong to that key
        text.push_str(newline);
    }
    let mut added = Vec::new();
    for file in files {
        let new = work.entry(file).map_err(|problem| problem.during(&file.name))?;
        let above: Option<&Added> = added.last();
        if above.is_some_and(|above| ends_at_key_column(&above.written, column)) {
            text.push_str(newline);
        }
        text.push_str(&new.written);
        added.push(new);
    }
    let after = parse_plain(&text);
    let checked = check_combined(&base, old, &added, &after)?;
    let mut proof = Proof::of(checked, &[&tree], &after)?;
    for new in added.iter().filter(|new| !new.is_text) {
        proof = proof.with(&parse_plain(&new.value))?;
    }
    let mut notes = work.notes;
    notes.extend(proof.note());
    let changes = added.into_iter().map(|new| Change {
        document: 0,
        path: Path::from_iter([Step::Key(new.key)]),
        action: Action::Add(new.value),
    });
    Ok(Changed {
        changes: changes.collect(),
        text,
        notes,
        proof,
    })
}

fn ends_with_comment(base: &Places, column: usize) -> bool {
    let is_last = |comment: &&Comment| base.text.trim_end().len() <= comment.span.end as usize;
    let last = base.comments.last().filter(is_last);
    let is_followed_by_gap =
        last.is_some_and(|comment| base.has_blank_line(comment.span.end as usize, base.text.len()));
    !is_followed_by_gap
        && last.is_some_and(|comment| comment.has_own_line && base.column(comment.span.start as usize) <= column)
}

/// Block text cannot end with such a comment further right.
fn ends_at_key_column(written: &str, column: usize) -> bool {
    lines(written).last().is_some_and(|line| {
        let comment = line.trim_start_matches(' ');
        comment.starts_with('#') && line.len() - comment.len() <= column
    })
}

/// Returns the column of the keys.
fn check_base(base: &Places) -> Result<usize> {
    base.tree.check()?;
    template::check_whole(base)?;
    let Some(document) = base.tree.documents().first() else {
        return Ok(0);
    };
    if base.tree.documents().len() > 1 {
        let message = "the text has several documents, only one is possible here";
        return Err(Problem::new("several-documents", message, "remove the lines with ---"));
    }
    if document.has_end_mark {
        let message = "nothing can be added after the line with ...";
        return Err(Problem::new("end-mark", message, "remove it first"));
    }
    let Some(root) = document.root.filter(|root| !base.is_absent(*root)) else {
        return Ok(0);
    };
    if base.node(root).kind != Kind::Map || !base.is_block_collection(root) {
        let message = "files can only be added to a map with one key on each line";
        let hint = "write the map without the brackets first";
        return Err(Problem::new("not-a-map", message, hint).at(base.tree.place_of(root)));
    }
    Ok(base.node(root).indent as usize)
}

struct Combiner<'n> {
    newline: &'n str,
    column: usize,
    /// The file of each used key, `None` for the keys of the old text.
    names: HashMap<String, Option<String>>,
    /// A file may use the anchors above it.
    anchors: HashSet<String>,
    notes: Vec<Note>,
}

struct Added {
    key: String,
    value: String,
    /// The entry as it is written into the result.
    written: String,
    is_text: bool,
}

impl Combiner<'_> {
    fn entry(&mut self, file: &File) -> Result<Added> {
        if file.name.is_empty() {
            return Err(Problem::new("wrong-name", "a file without a name cannot be added", ""));
        }
        let key = file.key.clone().unwrap_or_else(|| key_for(&file.name, file.is_text));
        if key.ends_with('/') || clean(&file.name) == "." {
            let message = "this is the name of a folder, only files can be added";
            return Err(Problem::new("wrong-name", message, "name the files in it"));
        }
        if let Some(other) = self.names.insert(key.clone(), Some(file.name.clone())) {
            let key = Path::from_iter([Step::Key(key)]);
            let (message, hint) = match other {
                Some(other) => (
                    format!("the name is already there ({other})"),
                    "every file needs its own name",
                ),
                None => (
                    format!("the key {key} is already there"),
                    "only new files can be added, leave this one out",
                ),
            };
            return Err(Problem::new("same-file", message, hint));
        }
        let (value, is_text) = if file.is_text {
            (raw_value(&file.text)?, true)
        } else {
            self.yaml_value(file)?
        };
        let written = self.written(&key, &value)?;
        Ok(Added {
            key,
            value,
            written,
            is_text,
        })
    }

    fn yaml_value(&mut self, file: &File) -> Result<(String, bool)> {
        let text = adapted_breaks(
            file.text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(&file.text),
            self.newline,
        );
        let tree = parse(&text);
        let places = Places::new(&tree);
        tree.check()?;
        let filled = if tree.is_template() {
            Vec::new()
        } else {
            filled_documents(&places)
        };
        let root = filled.first().and_then(|number| places.root(*number));
        let reason = if tree.is_template() {
            Some("it is a template".to_string())
        } else if filled.len() > 1 {
            Some("it has several documents".to_string())
        } else {
            root.and_then(|root| mark_of(&tree, root))
                .map(|mark| format!("its only key is {mark}"))
        };
        if let Some(reason) = reason {
            let message = format!("{} is kept as a text below {RAW_MARK}, because {reason}", file.name);
            self.notes.push(Note::new(message));
            return Ok((raw_value(&file.text)?, true));
        }
        self.check_aliases(&tree, &file.name)?;
        if tree.documents().len() > filled.len().max(1) {
            self.notes
                .push(Note::new(format!("an empty document of {} is left out", file.name)));
        }
        let directives = tree.tokens().iter().filter(|token| token.kind == TokenKind::Directive);
        if directives
            .map(|token| tree.raw(token.span))
            .any(|line| line.starts_with("%YAML"))
        {
            let message = format!("the line %YAML of {} is left out, it cannot be inside a map", file.name);
            self.notes.push(Note::new(message));
        }
        let Some(number) = filled.first() else {
            return Ok((String::new(), false));
        };
        Ok((
            Cutter::new(&places).document_with(*number, Above::Comments)?.text,
            false,
        ))
    }

    fn check_aliases(&mut self, tree: &Tree, file_name: &str) -> Result<()> {
        let mut unknown = tree.anchors().unknown().iter().zip(tree.unknown_aliases());
        if let Some((_, problem)) = unknown.find(|(alias, _)| !self.anchors.contains(tree.alias(**alias))) {
            return Err(problem);
        }
        if let Some(name) = tree.anchor_names().find(|name| self.anchors.contains(*name)) {
            let message = format!(
                "the anchor &{name} of {file_name} is above it too, programs with PyYAML such as Ansible refuse that"
            );
            self.notes.push(Note::new(message));
        }
        self.anchors.extend(tree.anchor_names().map(str::to_string));
        Ok(())
    }

    /// Uses the nicest way in which the entry stays separate from what follows.
    fn written(&self, key: &str, value: &str) -> Result<String> {
        let written = first_possible(|way| {
            let site = Site {
                parent_column: Some(self.column),
                indent: self.column + 2,
                is_in_list: false,
                key_comment: String::new(),
                newline: self.newline,
            };
            let written = with_value((value, Syntax::Yaml), way, false, |value| {
                Ok(entry_text(Some(key), value, site) + self.newline)
            })?;
            self.check_entry(&written, key, value)?;
            Ok(written)
        });
        written.map_err(|problem| problem.during("the file cannot be added without a change"))
    }

    /// Parses the entry with one more key below it.
    fn check_entry(&self, written: &str, key: &str, value: &str) -> Result<()> {
        let gap = if ends_at_key_column(written, self.column) {
            self.newline
        } else {
            ""
        };
        let text = format!("{written}{gap}{}confq-end: 1\n", spaces(self.column));
        let (tree, value_tree) = (parse_plain(&text), parse_plain(value));
        tree.check()?;
        let places = Places::new(&tree);
        let entries = places.root(0).map(|root| places.entries(root)).unwrap_or_default();
        let wrong = || Problem::new("other-data", "the value would not stay below its name", "");
        let [entry, last] = &*entries else {
            return Err(wrong());
        };
        let is_key = |id: Option<NodeId>, wanted: &str| id.is_some_and(|id| tree.value(id) == wanted);
        if !is_key(entry.key, key) || !is_key(last.key, "confq-end") {
            return Err(wrong());
        }
        check_value(&value_tree, &places, entry.value)?;
        let own = places.comment_range(&entries, 0);
        let own = places.comments_between(own.start as usize, own.end as usize).len();
        if own != value_tree.comments().count() || own != places.comments.len() {
            return Err(wrong());
        }
        Ok(())
    }
}

fn check_value(expected: &Tree, places: &Places, found: NodeId) -> Result<usize> {
    match Item::whole(expected) {
        Item::Value(source) if !expected.node(source.node).outer().is_empty() => {
            same_value(expected, source.node, places.tree, found)
        }
        _ if places.is_absent(found) => Ok(1),
        _ => Err(Problem::new(
            "other-data",
            "an empty value would become something else",
            "",
        )),
    }
}

pub(crate) fn raw_value(text: &str) -> Result<String> {
    for written in [literal(text), double_quoted_lines(text)] {
        let value = format!("{RAW_MARK}: {written}");
        let tree = parse_plain(&value);
        let root = tree.first_root();
        let content = root
            .and_then(|root| tree.entries(root).next())
            .map(|(_, content)| content);
        let holds =
            |id: NodeId| tree.value(id) == text && tree.is_tagged(id, "str") && !tree.reading(id).needs_quotes();
        if tree.problems().is_empty() && tree.comments().next().is_none() && content.is_some_and(holds) {
            return Ok(value);
        }
    }
    let message = "this text has characters that YAML cannot hold";
    Err(Problem::new("wrong-character", message, "leave them out"))
}

fn check_combined(base: &Places, old: Option<NodeId>, added: &[Added], after: &Tree) -> Result<Checked> {
    after.check()?;
    let places = Places::new(after);
    let wrong = || {
        Problem::new(
            "other-data",
            "the combined text would not have one key for each file",
            mistake(),
        )
    };
    let old_entries = old.map(|old| base.entries(old)).unwrap_or_default();
    let entries = places.root(0).map(|root| places.entries(root)).unwrap_or_default();
    if entries.len() != old_entries.len() + added.len() || after.documents().len() > 1 {
        return Err(wrong());
    }
    let mut checked = Checked::default();
    let (kept, new) = entries.split_at_checked(old_entries.len()).ok_or_else(wrong)?;
    for (old, found) in old_entries.iter().zip(kept) {
        for (old, found) in old.key.into_iter().zip(found.key).chain([(old.value, found.value)]) {
            checked.nodes += same_value(base.tree, old, after, found)?;
        }
    }
    let mut comments: Vec<String> = base.tree.comment_texts().map(str::to_string).collect();
    for (new, found) in added.iter().zip(new) {
        let key = found
            .key
            .filter(|key| after.value(*key) == new.key && after.is_tagged(*key, "str"));
        if key.is_none_or(|key| after.reading(key).needs_quotes()) {
            return Err(Problem::new(
                "other-data",
                format!("the name {} would change", new.key),
                mistake(),
            ));
        }
        let value = parse_plain(&new.value);
        checked.nodes += 1 + check_value(&value, &places, found.value)?;
        comments.extend(value.comment_texts().map(str::to_string));
    }
    let mut found: Vec<_> = places.tree.comment_texts().collect();
    found.sort_unstable();
    comments.sort_unstable();
    if comments != found {
        return Err(Problem::new(
            "other-comment",
            "a comment would be lost or new",
            mistake(),
        ));
    }
    checked.comments = found.len();
    Ok(checked)
}

/// Combines files into one stream of documents, separated by `---`.
pub fn combine_documents(files: &[File]) -> Result<Changed> {
    stream(files, false)
}

impl Plan {
    /// All files as one stream of documents, each with its name in a comment. They must all be YAML.
    pub fn stream(&self) -> Result<Changed> {
        let with_name = |file: &PlannedFile| {
            let text = file.part.text.trim_start_matches(BYTE_ORDER_MARK);
            let text = format!("# {}\n{text}", file.name);
            File {
                is_text: file.mark.is_some(),
                ..File::yaml(&file.name, text)
            }
        };
        stream(&self.files().iter().map(with_name).collect::<Vec<_>>(), true)
    }
}

/// The files of a split may have an alias without an anchor, because the source has it too.
fn stream(files: &[File], is_split: bool) -> Result<Changed> {
    let newline = common_break("", files.iter().map(|file| file.text.as_str()));
    let mut values: Vec<(String, &File)> = Vec::new();
    let mut proofs = Checked::default();
    for file in files {
        let wrong = |code, message: &str| Err(Problem::new(code, message, "").during(&file.name));
        if file.is_text {
            return wrong("not-yaml", "only YAML files can be documents of a stream");
        }
        let text = adapted_breaks(file.text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(&file.text), newline);
        let tree = parse(&text);
        if tree.is_template() {
            return wrong(
                "template",
                "this is a template, only what it produces can be a document of a stream",
            );
        }
        tree.check().map_err(|problem| problem.during(&file.name))?;
        if let Some(problem) = tree.unknown_aliases().into_iter().next().filter(|_| !is_split) {
            return Err(problem.during(&file.name));
        }
        let places = Places::new(&tree);
        let mut cutter = Cutter::new(&places);
        for number in filled_documents(&places) {
            let cut = cutter.document(number).map_err(|problem| problem.during(&file.name))?;
            proofs += cut.checked;
            values.push((cut.text, file));
        }
    }
    let mut text = String::new();
    let mut trees = Vec::new();
    for (value, file) in &values {
        push_document(&mut text, value, newline).map_err(|problem| problem.during(&file.name))?;
        trees.push(parse_plain(value));
    }
    let mut expected = Expected::documents(trees.iter().map(Item::whole).collect());
    expected.comments = trees.iter().flat_map(|tree| tree.comment_texts()).collect();
    let after = parse_plain(&text);
    proofs += expected.check(&after)?;
    let proof = Proof::of(proofs, &trees.iter().collect::<Vec<_>>(), &after)?;
    let changes = values.iter().enumerate().map(|(document, (value, _))| Change {
        document,
        path: Path::default(),
        action: Action::Add(value.clone()),
    });
    Ok(Changed {
        changes: changes.collect(),
        notes: proof.note().into_iter().collect(),
        text,
        proof,
    })
}

/// The stream must end with a line break.
pub(crate) fn push_document(stream: &mut String, value: &str, newline: &str) -> Result<()> {
    with_value((value, Syntax::Yaml), Way::AsItIs, false, |value| {
        let places = value.places;
        if places.has_directives(0) {
            if !stream.is_empty() {
                stream.push_str(&format!("...{newline}"));
            }
        } else if !stream.is_empty() || value.root.is_none() {
            // a first document with only comments does not count without its ---
            stream.push_str(&format!("---{newline}"));
        }
        let text = places.text;
        let body = value
            .root
            .filter(|root| places.is_block_text(*root))
            .map(|root| next_line(text, places.header_end(root)));
        match body.filter(|start| starts_at_first_column(slice(text, *start, text.len()))) {
            Some(start) => {
                // unindented text would run on past the next ---
                stream.push_str(slice(text, 0, start));
                stream.push_str(&move_right(slice(text, start, text.len()), 2, true));
            }
            None => stream.push_str(text),
        }
        if !stream.ends_with(['\n', '\r']) {
            stream.push_str(newline);
        }
        Ok(())
    })
}

/// Drops blank lines at both ends if that keeps the data.
pub(crate) fn without_blank_ends(text: &str, newline: &str) -> String {
    let lines: Vec<&str> = lines(text).collect();
    let is_blank = |line: &&&str| line.trim_matches([' ', '\t', '\n', '\r']).is_empty();
    let start = lines.iter().take_while(is_blank).count();
    let kept = lines.get(start..).unwrap_or_default();
    let end = kept.len() - kept.iter().rev().take_while(is_blank).count();
    let mut short = kept.get(..end).unwrap_or_default().concat();
    if !short.is_empty() && !short.ends_with(['\n', '\r']) {
        short.push_str(newline);
    }
    let tree = parse_plain(text);
    let places = Places::new(&tree);
    let expected = Expected::like(&places);
    let candidates = [short, kept.concat()];
    let fits = |candidate: &String| expected.check(&parse_plain(candidate)).is_ok();
    candidates.into_iter().find(fits).unwrap_or_else(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SplitBy, SplitOptions};

    fn files_back(text: &str) -> Vec<(String, String)> {
        let tree = parse(text).valid().unwrap();
        let options = SplitOptions {
            by: SplitBy::Key,
            ..SplitOptions::default()
        };
        let plan = tree.plan_split(&options).unwrap();
        plan.files()
            .iter()
            .map(|file| (file.name.clone(), file.part.text.clone()))
            .collect()
    }

    #[test]
    fn an_alias_needs_an_anchor_in_its_file_or_above_it() {
        let (alias, anchor) = (File::yaml("b.yml", "k: *x\n"), File::yaml("a.yml", "&x 1\n"));
        let expected = "b.yml: the alias \"*x\" has no anchor before it";
        for (existing, files) in [
            ("", vec![alias.clone()]),
            ("", vec![alias.clone(), anchor.clone()]),
            ("c: 1\n", vec![alias.clone()]),
            ("c: *x\n", vec![alias.clone()]),
        ] {
            let problem = extend(existing, &files).unwrap_err();
            assert_eq!((problem.code, problem.message.as_str()), ("unknown-alias", expected));
        }
        let combined = combine(&[anchor.clone(), alias.clone()]).unwrap().text;
        assert_eq!(combined, "a.yml: &x 1\nb.yml:\n  k: *x\n");
        let extended = extend("c: &x 1\n", std::slice::from_ref(&alias)).unwrap().text;
        assert_eq!(extended, "c: &x 1\nb.yml:\n  k: *x\n");
        let extended = extend("c: *x\n", std::slice::from_ref(&anchor)).unwrap().text;
        assert_eq!(extended, "c: *x\na.yml: &x 1\n");
        for files in [vec![alias.clone()], vec![anchor, alias]] {
            let problem = combine_documents(&files).unwrap_err();
            assert_eq!(problem.code, "unknown-alias");
            assert!(problem.message.starts_with(expected), "{problem}");
        }
    }

    #[test]
    fn an_anchor_in_two_files_is_named() {
        let file = |name: &str| File::yaml(name, "a: &x 1\nb: *x\n");
        let combined = combine(&[file("one.yml"), file("two.yml")]).unwrap();
        let message = "the anchor &x of two.yml is above it too, programs with PyYAML such as Ansible refuse that";
        assert_eq!(combined.notes, [Note::new(message)]);
        assert_eq!(combine(&[file("one.yml")]).unwrap().notes, []);
    }

    #[test]
    fn a_split_keeps_an_old_alias_without_an_anchor() {
        let tree = parse("a: *x\nb: 1\n").valid().unwrap();
        let plan = tree.plan_split(&SplitOptions::default()).unwrap();
        assert_eq!(plan.stream().unwrap().text, "# a.yml\n*x\n---\n# b.yml\n1\n");
    }

    #[test]
    fn files_stand_below_their_names() {
        use File as F;
        for (name, files, expected) in [
            (
                "two files",
                vec![
                    F::yaml("a.yml", "# head\nx: 1 # one\n\ny:\n  - 2\n"),
                    F::yaml("b.yml", "- 1\n- 2"),
                ],
                "a.yml:\n  # head\n  x: 1 # one\n\n  y:\n    - 2\nb.yml:\n  - 1\n  - 2\n",
            ),
            (
                "single values",
                vec![F::yaml("a.yml", "5 # five\n"), F::yaml("b.yml", "# c\n'x'\n")],
                "a.yml: 5 # five\nb.yml:\n  # c\n  'x'\n",
            ),
            (
                "empty files",
                vec![
                    F::yaml("a.yml", ""),
                    F::yaml("b.yml", "# only\n"),
                    F::yaml("c.yml", "\n\n"),
                ],
                "a.yml:\nb.yml: # only\nc.yml:\n",
            ),
            (
                "literal",
                vec![
                    F::yaml("a.yml", "|\n  x\n   y\n"),
                    F::yaml("b.yml", "k: |+\n  x\n\n\n"),
                    F::yaml("c.yml", "|2\n    x"),
                ],
                "a.yml: |\n  x\n   y\nb.yml:\n  k: |+\n    x\n\n\nc.yml: |2-\n    x\n",
            ),
            (
                "anchor",
                vec![F::yaml("a.yml", "&x\na: 1\n"), F::yaml("b.yml", "b: &x 2\nc: *x\n")],
                "a.yml: &x\n  a: 1\nb.yml:\n  b: &x 2\n  c: *x\n",
            ),
            (
                "marks of a document",
                vec![F::yaml("a.yml", "# c\n---\na: 1\n...\n")],
                "a.yml:\n  # c\n  a: 1\n",
            ),
            (
                "only comments and a mark",
                vec![
                    F::yaml("a.yml", "# off\n... # two\n# end\n"),
                    F::yaml("b.yml", "b: 1\n"),
                ],
                "a.yml:\n  # off\n  # two\n  # end\nb.yml:\n  b: 1\n",
            ),
            (
                "tag line",
                vec![F::yaml("a.yml", "%TAG !e! tag:e.com,2000:\n---\na: !e!x 1\n")],
                "a.yml:\n  a: !<tag:e.com,2000:x> 1\n",
            ),
            (
                "names",
                vec![
                    F::text("Makefile", "all:\n\techo\n"),
                    F::text(".env", "A=1"),
                    F::yaml("a: b.yml", "1"),
                ],
                "Makefile:\n  __RAW: |\n    all:\n    \techo\n.env:\n  __RAW: |-\n    A=1\n\"a: b.yml\": 1\n",
            ),
            (
                "windows line endings",
                vec![F::yaml("a.yml", "a: 1\r\nb: 2\r\n")],
                "a.yml:\r\n  a: 1\r\n  b: 2\r\n",
            ),
            (
                "mixed line endings",
                vec![F::yaml("a.yml", "a: |\r\n  x\r\n"), F::yaml("b.yml", "b: 2\n")],
                "a.yml:\n  a: |\n    x\nb.yml:\n  b: 2\n",
            ),
            (
                "byte order mark",
                vec![F::yaml("a.yml", "\u{FEFF}a: 1\n")],
                "a.yml:\n  a: 1\n",
            ),
        ] {
            let combined = combine(&files).unwrap_or_else(|problem| panic!("{name}: {problem}"));
            assert_eq!(combined.text, expected, "{name}");
            let names: Vec<_> = files_back(&combined.text).into_iter().map(|(name, _)| name).collect();
            assert_eq!(
                names,
                files.iter().map(|file| file.name.clone()).collect::<Vec<_>>(),
                "{name}"
            );
        }
    }

    #[test]
    fn block_text_at_the_end_stays_a_block() {
        for text in [
            "text: |+\n  first\n  second\n\n\n",
            "text: |\n  first\n  second\n\n\n",
            "text: |-\n  first\n\n",
            "text: >+\n  first\n\n",
            "|+\n  first\n\n",
            "- |+\n  x\n\n\n",
            "a: |\n  x",
            "a: |+\n  x",
        ] {
            let files = [File::yaml("a.yml", text), File::yaml("b.yml", text)];
            for files in [&files[..], &files[..1]] {
                let combined = combine(files).unwrap();
                assert!(!combined.text.contains('"'), "{text:?} becomes {}", combined.text);
                for (_, back) in files_back(&combined.text) {
                    let (old, new) = (parse(text), parse(&back));
                    Expected::like(&Places::new(&old)).check(&new).unwrap();
                }
            }
        }
    }

    #[test]
    fn texts_come_back_byte_for_byte() {
        for text in [
            "",
            "\n",
            "\n\n\n",
            "x",
            "x\n",
            "x\n\n",
            "\nx",
            "  x\n y\n",
            "\tx\n",
            " ",
            "   \n",
            "x \n  \n",
            "x\r\ny\r\n",
            "x\ry",
            "\r",
            "\r\n",
            "a\u{2028}b\u{85}c\u{2029}d\n",
            "\u{FEFF}x\n",
            "\x1b[0m\n",
            "\x7f",
            "# no comment\n",
            "---\n...\n",
            "%YAML 1.2\n",
            "a: [b\n",
            "\\n \"q\" 'r'\r\n  z\r\n",
            "🎉 ä\n",
            "x\n \ty \n\n ",
            "\0\x01",
            "a\r\n\r\n b\r\n",
            "\u{FFFE}",
        ] {
            let combined = combine(&[File::text("x.txt", text), File::text("y.txt", text)]);
            let combined = combined.unwrap_or_else(|problem| panic!("{text:?}: {problem}"));
            for (_, back) in files_back(&combined.text) {
                assert_eq!(back, text);
            }
        }
    }

    #[test]
    fn what_cannot_stand_in_a_map_is_kept_as_text() {
        for (text, reason) in [
            ("a: 1\n---\nb: 2\n", "several documents"),
            ("__RAW: x\n", "__RAW"),
            ("__IMPORT: secret\n", "__IMPORT"),
            ("{{ if x }}\na: 1\n{{ end }}\n", "template"),
        ] {
            let combined = combine(&[File::yaml("a.yml", text)]).unwrap();
            assert!(combined.notes[0].message.contains(reason), "{text:?}");
            assert_eq!(files_back(&combined.text)[0].1, text);
        }
        let combined = combine(&[File::yaml("a.yml", "a: 1\n---\n")]).unwrap();
        assert_eq!(
            (combined.text.as_str(), combined.notes[0].message.as_str()),
            ("a.yml:\n  a: 1\n", "an empty document of a.yml is left out")
        );
    }

    #[test]
    fn wrong_files_are_refused() {
        for (files, expected) in [
            (vec![File::yaml("a.yml", "a: [\n")], "a.yml: "),
            (
                vec![File::yaml("a.yml", ""), File::yaml("a.yml", "")],
                "the name is already there (a.yml)",
            ),
            (vec![File::yaml("", "a")], "without a name"),
            (vec![File::text("folder/", "")], "the name of a folder"),
            (vec![File::text(".", "")], "the name of a folder"),
        ] {
            let problem = combine(&files).unwrap_err().to_string();
            assert!(problem.contains(expected), "{problem}");
        }
    }

    #[test]
    fn files_are_added_to_a_text() {
        let file = [File::yaml("b.yml", "x: 1\n")];
        for (existing, expected) in [
            ("", "b.yml:\n  x: 1\n"),
            ("# c\n", "# c\nb.yml:\n  x: 1\n"),
            // without the empty line the last comment would belong to the new file
            ("a: 1 # c\n# end\n", "a: 1 # c\n# end\n\nb.yml:\n  x: 1\n"),
            ("a: 1\n# end\n\n", "a: 1\n# end\n\nb.yml:\n  x: 1\n"),
            ("a:\n  - 1\n  # end\n", "a:\n  - 1\n  # end\nb.yml:\n  x: 1\n"),
            ("a: 1", "a: 1\nb.yml:\n  x: 1\n"),
            ("a: |\n  x", "a: |-\n  x\nb.yml:\n  x: 1\n"),
            ("---\n  a: 1\n", "---\n  a: 1\n  b.yml:\n    x: 1\n"),
            ("a: 1\r\n", "a: 1\r\nb.yml:\r\n  x: 1\r\n"),
        ] {
            assert_eq!(extend(existing, &file).unwrap().text, expected, "{existing:?}");
        }
        for (existing, expected) in [
            ("b.yml: 1\n", "the key \"b.yml\" is already there"),
            ("- 1\n", "a map with one key on each line"),
            ("{a: 1}\n", "a map with one key on each line"),
            ("a: 1\n---\nb: 1\n", "several documents"),
            ("a: 1\n...\n", "the line with ..."),
            ("{{ if x }}\na: 1\n{{ end }}\n", "template"),
        ] {
            let problem = extend(existing, &file).unwrap_err().to_string();
            assert!(problem.contains(expected), "{existing:?}: {problem}");
        }
    }

    #[test]
    fn the_last_comment_of_a_file_stays_with_it() {
        let next = File::yaml("b.yml", "x: 1\n");
        for (text, expected) in [
            (">\n folded\n# end\n", "a.yml: >\n folded\n# end\n\nb.yml:\n  x: 1\n"),
            (
                ">\n folded\n# end\n\n\n",
                "a.yml: >\n folded\n# end\n\nb.yml:\n  x: 1\n",
            ),
            ("|\n  # text\n", "a.yml: |\n  # text\nb.yml:\n  x: 1\n"),
            ("a: 1\n# end\n", "a.yml:\n  a: 1\n  # end\nb.yml:\n  x: 1\n"),
        ] {
            let combined = combine(&[File::yaml("a.yml", text), next.clone()]).unwrap().text;
            assert_eq!(combined, expected, "{text:?}");
            let tree = parse(&combined);
            let plan = tree.plan_split(&crate::SplitOptions::default()).unwrap();
            let parts: Vec<_> = plan.files().iter().map(|file| file.part.text.trim_end()).collect();
            assert_eq!(parts, [text.trim_end(), "x: 1"], "{text:?}");
        }
    }

    #[test]
    fn a_comment_left_of_its_value_stays_with_it() {
        let next = File::yaml("b.yml", "x: 1\n");
        for (text, expected) in [
            ("  x\n\n# end\n", "a.yml: x\n\n  # end\n"),
            ("  a: 1\n\n# end\n", "a.yml:\n  a: 1\n\n  # end\n"),
            ("  - |\n    x\n\n # end\n", "a.yml:\n  - |\n    x\n\n  # end\n"),
            // there is no place left of this text
            (">\n x\n\n# end\n", "a.yml: \"x\\n\"\n\n  # end\n"),
        ] {
            let combined = combine(&[File::yaml("a.yml", text), next.clone()]).unwrap().text;
            assert_eq!(combined, format!("{expected}b.yml:\n  x: 1\n"), "{text:?}");
            assert!(files_back(&combined)[0].1.ends_with("\n\n# end\n"), "{text:?}");
        }
    }

    #[test]
    fn files_become_documents() {
        let files = [
            File::yaml("a.yml", "# c\na: 1"),
            File::yaml("empty.yml", ""),
            File::yaml("b.yml", "b: 1\n---\nc: |\n  x"),
            File::yaml("c.yml", "%TAG !e! tag:e.com,2000:\n---\nd: !e!x 1\n"),
            File::yaml("d.yml", "|\nx\n"),
            File::yaml("e.yml", "e: 1\n"),
        ];
        assert_eq!(
            combine_documents(&files).unwrap().text,
            "# c\na: 1\n---\nb: 1\n---\nc: |-\n  x\n...\n%TAG !e! tag:e.com,2000:\n---\nd: !e!x 1\n---\n|\n  x\n---\ne: 1\n"
        );
        let files = [File::yaml("a.yml", "# nothing here\n"), File::yaml("b.yml", "b: 1\n")];
        assert_eq!(
            combine_documents(&files).unwrap().text,
            "---\n# nothing here\n---\nb: 1\n"
        );
        let files = [
            File::yaml("a.yml", "# off\n...\n# end\n"),
            File::yaml("b.yml", "b: 1\n"),
        ];
        assert_eq!(
            combine_documents(&files).unwrap().text,
            "---\n# off\n# end\n---\nb: 1\n"
        );
        for (file, expected) in [
            (File::text("a.txt", ""), "only YAML files"),
            (File::yaml("a.yml", "a: ["), "a.yml: "),
            (
                File::yaml("a.yml", "{{ if x }}\na: 1\n{{ end }}\n"),
                "this is a template",
            ),
        ] {
            assert!(combine_documents(&[file]).unwrap_err().to_string().contains(expected));
        }
    }
}
