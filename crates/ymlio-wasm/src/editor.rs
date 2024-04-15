//! What an editor asks while somebody works on a file.

use crate::Given;
use crate::answers::{folder_of, has_several_documents, plan, refused, sentence, split_options, usual_place};
use crate::edits::{between, show, without_emptied_lines};
use crate::json::{list, object, optional, raw, shown};
use crate::lines::lines_of;
use crate::units::Units;
use std::collections::HashMap;
use ymlio_core::json::string;
use ymlio_core::lint::{self, Finding, Rule, lint};
use ymlio_core::reader::read;
use ymlio_core::text::{Lines, line_start};
use ymlio_core::{
    Edit, File, NodeId, PartAction, Path, Plan, PlannedFile, Problem, PutBackOptions, SplitBy, SplitOptions, Step,
    Tree, apply, parse,
};

/// More marks in one file help nobody and make the editor slow.
const MOST_FINDINGS: usize = 1000;

/// The findings of a text without the ignored rules, and the number of parts that a split would give.
pub fn check(text: &str, ignored: &str) -> String {
    let (tree, units) = (parse(text), Units::new(text));
    let rules: Vec<Rule> = ignored
        .split_whitespace()
        .filter_map(|name| name.parse().ok())
        .collect();
    let (findings, is_template) = match lint(text.as_bytes(), &rules) {
        Ok(report) => {
            // a later mistake is mostly a consequence of the first one
            let mut has_mistake = false;
            let is_first =
                |finding: &&Finding| finding.rule != Rule::Syntax || !std::mem::replace(&mut has_mistake, true);
            let findings = report.findings.iter().filter(is_first).enumerate();
            let findings = findings.filter(|(number, finding)| *number < MOST_FINDINGS || finding.rule == Rule::Syntax);
            let doubles = tree.double_keys().into_iter();
            let doubles = doubles.map(|double| (tree.node(double.second).span.start as usize, double.first));
            let doubles: HashMap<usize, NodeId> = doubles.collect();
            let findings = findings.map(|(_, finding)| show_finding(&tree, &units, finding, &doubles));
            (list(findings), report.template.is_some())
        }
        Err(problem) => (list([wrong_exception(text, &units, &problem)]), false),
    };
    let parts = if tree.problems().is_empty() {
        count_parts(&tree)
    } else {
        0
    };
    object(&[
        ("findings", findings),
        ("template", is_template.to_string()),
        ("parts", parts.to_string()),
    ])
}

fn show_finding(tree: &Tree, units: &Units, finding: &Finding, doubles: &HashMap<usize, NodeId>) -> String {
    let start = finding.place.offset;
    let is_unreadable = tree
        .problems()
        .iter()
        .any(|problem| problem.place == Some(finding.place));
    let (start, end) = match finding.rule {
        Rule::Syntax => rest_of_line(tree.text(), start),
        _ => (start, finding.end.offset),
    };
    let first = doubles.get(&start).filter(|_| finding.rule == Rule::DuplicateKey);
    let first = first.map(|first| {
        let span = tree.node(*first).span;
        list([span.start, span.end].map(|at| units.at(at as usize).to_string()))
    });
    object(&[
        ("rule", raw(finding.rule.name())),
        ("start", units.at(start).to_string()),
        ("end", units.at(end).to_string()),
        ("message", shown(&format!("{} {}", finding.message, finding.fix))),
        ("error", (finding.rule.is_error() || is_unreadable).to_string()),
        ("first", optional(first)),
    ])
}

/// A comment with the name of a rule that does not exist.
fn wrong_exception(text: &str, units: &Units, problem: &Problem) -> String {
    let start = problem.place.map_or(0, |place| place.offset);
    let (start, end) = rest_of_line(text, start);
    object(&[
        ("rule", optional(None)),
        ("start", units.at(start).to_string()),
        ("end", units.at(end).to_string()),
        ("message", shown(&without_place(problem))),
        ("error", "false".into()),
        ("first", optional(None)),
    ])
}

/// From a place to the end of its line, or the last word before it if nothing follows.
fn rest_of_line(text: &str, at: usize) -> (usize, usize) {
    let line = line_start(text, at);
    let whole = text
        .get(line..)
        .unwrap_or_default()
        .split(['\n', '\r'])
        .next()
        .unwrap_or_default();
    let end = line + whole.trim_end().len();
    if at < end {
        return (at, end);
    }
    let words = text.get(line..end).unwrap_or_default();
    let word = words.rfind(char::is_whitespace).map_or(0, |space| space + 1);
    (line + word, end)
}

fn count_parts(tree: &Tree) -> usize {
    if has_several_documents(tree) {
        return tree
            .documents()
            .iter()
            .filter(|document| document.root.is_some())
            .count();
    }
    let found = tree.find(0, &usual_place(tree)).ok();
    found.map_or(0, |found| children(tree, found.value).len())
}

/// The repairs of a trap, and the comment that allows it.
pub fn fixes(text: &str, rule: &str, start: &str) -> String {
    let (tree, units) = (parse(text), Units::new(text));
    let is_wanted =
        |finding: &Finding| finding.rule.name() == rule && units.at(finding.place.offset).to_string() == start;
    let findings = lint(text.as_bytes(), &[])
        .map(|report| report.findings)
        .unwrap_or_default();
    let Some(finding) = findings.into_iter().find(is_wanted) else {
        return object(&[("fixes", list([])), ("allow", optional(None))]);
    };
    let fixes = lint::fixes(&tree, &finding).into_iter();
    let fixes = fixes.map(|fix| object(&[("title", shown(&fix.title)), ("edits", show(&fix.edits, &units))]));
    let allow = lint::exception(&tree, &finding).map(|edit| show(&[edit], &units));
    object(&[("fixes", list(fixes)), ("allow", optional(allow))])
}

/// The possible repairs of a broken text, the best one first, with a line and a sentence for each step. Can take seconds for a large text.
pub fn repairs(text: &str) -> String {
    let units = Units::new(text);
    let mut known = Vec::new();
    let mut found = Vec::new();
    for repair in parse(text).repairs() {
        let step = |cause: &Problem| {
            let line = cause.place.map_or(1, |place| place.line);
            object(&[("line", line.to_string()), ("hint", shown(&cause.hint))])
        };
        let steps = list(repair.causes.iter().map(step));
        if known.contains(&steps) {
            continue;
        }
        let edits = show(&between(text, &without_emptied_lines(text, &repair.text)), &units);
        found.push(object(&[("steps", steps.clone()), ("edits", edits)]));
        known.push(steps);
    }
    list(found)
}

fn without_place(problem: &Problem) -> String {
    sentence(&Problem {
        place: None,
        ..for_editor(problem.clone())
    })
}

/// Without the options of the program for the terminal.
fn for_editor(mut problem: Problem) -> Problem {
    for option in [" or use a name pattern", ", or choose another pattern"] {
        if let Some((hint, _)) = problem.hint.split_once(option) {
            problem.hint = hint.into();
        }
    }
    problem
}

/// Limits for the places offered.
const DEEPEST: usize = 3;
const MOST_PLACES: usize = 8;
/// A place is offered from this part of all lines on.
const SMALLEST_PART: usize = 10;

/// The places where a text can be split with the names of the files, the most likely place first.
pub fn places(text: &str) -> String {
    let tree = parse(text);
    let mut found = Vec::new();
    let mut problem = None;
    for at in likely_places(&tree) {
        match plan(&tree, &at) {
            Ok(plan) => found.push((at, names(&plan))),
            Err(refused) => problem = problem.or(Some(refused)),
        }
    }
    // files called item-1.yml help nobody if there is something better
    let has_names = |names: &[String]| names.iter().any(|name| !name.starts_with("item-"));
    if found.iter().any(|(_, names)| has_names(names)) {
        found.retain(|(_, names)| has_names(names));
    }
    let refused = problem
        .filter(|_| found.is_empty())
        .map(|problem| shown(&without_place(&problem)));
    let places = found.iter().map(|(at, names)| {
        object(&[
            ("at", raw(&at.to_string())),
            ("shown", shown(&at.to_string())),
            ("folder", optional(folder_of(at).map(raw))),
            ("names", list(names.iter().map(|name| raw(name)))),
        ])
    });
    object(&[("places", list(places)), ("refused", optional(refused))])
}

fn names(plan: &Plan) -> Vec<String> {
    let files = plan.files().iter().map(|file| file.name.clone());
    files.chain(plan.folders().iter().cloned()).collect()
}

/// Where most of the file is, the whole file, then the other maps with maps in them, the largest first.
fn likely_places(tree: &Tree) -> Vec<Path> {
    let usual = usual_place(tree);
    let mut places = vec![usual.clone()];
    if !usual.is_empty() {
        places.push(Path::default());
    }
    let root = tree.documents().iter().find_map(|document| document.root);
    if let Some(root) = root.filter(|_| !has_several_documents(tree)) {
        let mut others = Vec::new();
        add_places(tree, &Lines::new(tree.text()), root, &Path::default(), &mut others);
        let count = tree.text().lines().count();
        others.retain(|(lines, _)| lines * SMALLEST_PART >= count);
        others.sort_by_key(|(lines, _)| std::cmp::Reverse(*lines));
        places.extend(others.into_iter().map(|(_, path)| path).filter(|path| *path != usual));
    }
    places.truncate(MOST_PLACES);
    places
}

fn children(tree: &Tree, id: NodeId) -> Vec<(Option<NodeId>, NodeId)> {
    let entries: Vec<_> = tree.entries(id).map(|(key, value)| (Some(key), value)).collect();
    if entries.is_empty() {
        tree.children(id).map(|item| (None, item)).collect()
    } else {
        entries
    }
}

fn add_places(tree: &Tree, starts: &Lines, id: NodeId, path: &Path, found: &mut Vec<(usize, Path)>) {
    let children = children(tree, id);
    let maps = children
        .iter()
        .filter(|(_, value)| tree.entries(*value).next().is_some())
        .count();
    if !path.is_empty() && children.len() > 1 && maps * 2 > children.len() {
        let (first, last) = lines_of(tree, starts, tree.node(id).outer());
        found.push((last - first + 1, path.clone()));
    }
    if path.steps().len() == DEEPEST {
        return;
    }
    for (index, (key, value)) in children.into_iter().enumerate() {
        let step = match key {
            Some(key) if tree.node(key).is_collection() => continue,
            Some(key) => Step::Key(tree.value(key).into_owned()),
            None => Step::Index(index),
        };
        if tree.node(value).is_collection() {
            add_places(tree, starts, value, &path.join(step), found);
        }
    }
}

/// The files of a split.
pub fn split(text: &str, at: &str) -> String {
    let tree = parse(text);
    let plan = at.parse().and_then(|at: Path| plan(&tree, &at));
    let plan = match plan {
        Ok(plan) => plan,
        Err(problem) => return object(&[("refused", shown(&without_place(&problem)))]),
    };
    let file =
        |kind: &str, name: &str, text: &str| object(&[("kind", raw(kind)), ("name", raw(name)), ("text", raw(text))]);
    let files = plan.files().iter().map(|part| {
        let kind = if part.mark.is_some() { "text" } else { "yaml" };
        file(kind, &part.name, &part.part.text)
    });
    let folders = plan.folders().iter().map(|name| file("folder", name, ""));
    let is_key = |step: &Step| step.as_key().is_some();
    let mut last_steps = plan.files().iter().filter_map(|file| file.part.path.steps().last());
    object(&[
        ("files", list(files.chain(folders))),
        ("byKey", last_steps.any(is_key).to_string()),
        ("notes", list(plan.notes().map(|note| shown(&note.to_string())))),
    ])
}

/// The file name that a split gives a Kubernetes object, `null` for anything else.
pub fn object_name(text: &str) -> String {
    let options = SplitOptions {
        by: SplitBy::Document,
        ..SplitOptions::default()
    };
    let plan = parse(text).plan_split(&options).ok();
    let name = plan.as_ref().and_then(|plan| match plan.files() {
        [file] => Some(&file.name).filter(|name| *name != "document-1.yml"),
        _ => None,
    });
    optional(name.map(|name| raw(name)))
}

/// The text with another key for a part whose file has a new name. `None` if no key gives this name.
fn rename(text: &str, at: &Path, old: &str, new: &str) -> Option<String> {
    let tree = parse(text);
    let before = plan(&tree, at).ok()?;
    let part = &before.files().iter().find(|file| file.name == old)?.part;
    let key = tree.find(part.document, &part.path).ok()?.key?;
    let fits = |after: &Plan| {
        let pairs = before.files().iter().zip(after.files());
        let is_same = |(one, two): (&PlannedFile, &PlannedFile)| {
            two.name == if one.name == old { new } else { &one.name } && one.part.text == two.part.text
        };
        before.files().len() == after.files().len() && pairs.map(is_same).all(|is_same| is_same)
    };
    let last = new.rsplit('/').next()?;
    let names = [last, new].map(|name| [name.strip_suffix(".yml").unwrap_or(name), name]);
    let start = if tree.value(key).starts_with('/') { "/" } else { "" };
    let mut names = names.iter().flatten().map(|name| format!("{start}{name}"));
    names.find_map(|name| {
        let is_simple = name
            .chars()
            .all(|letter| letter.is_alphanumeric() || "_-./".contains(letter));
        let is_plain = is_simple && !name.starts_with('-') && !read(&name).needs_quotes();
        let edit = Edit {
            span: tree.node(key).span,
            text: if is_plain { name } else { string(&name) },
        };
        let changed = apply(text, &[edit]).ok()?;
        plan(&parse(&changed), at)
            .is_ok_and(|after| fits(&after))
            .then_some(changed)
    })
}

/// The edits that put parts back. Entries without a part are an error or deleted. The text of the kind `renamed` is a new file name.
pub fn put_back(text: &str, at: &str, deletes_missing: bool, parts: &[Given]) -> String {
    let at: Path = match at.parse() {
        Ok(at) => at,
        Err(problem) => return refused(&problem, text, parts),
    };
    let (renamed, parts): (Vec<Given>, Vec<Given>) = parts.iter().partition(|part| part.kind == "renamed");
    let parts = parts.as_slice();
    let start = renamed.iter().fold(text.to_string(), |text, part| {
        rename(&text, &at, part.name, part.text).unwrap_or(text)
    });
    let (folders, files): (Vec<&Given>, Vec<&Given>) = parts.iter().partition(|part| part.kind == "folder");
    let folders: Vec<String> = folders.iter().map(|folder| folder.name.to_string()).collect();
    let files = files.iter().map(|part| File {
        is_text: part.kind == "text",
        ..File::yaml(part.name, part.text)
    });
    let options = PutBackOptions {
        split: split_options(&at),
        folders: &folders,
        deletes_missing,
    };
    let back = match parse(&start).put_back(&files.collect::<Vec<_>>(), &options) {
        Ok(back) => back,
        Err(problem) => return refused(&for_editor(without_unknown_lines(problem, text)), text, parts),
    };
    let names = |is_removed: bool| {
        let parts = back.parts.iter();
        let parts = parts.filter(move |part| (part.action == PartAction::Removed) == is_removed);
        list(parts.map(|part| raw(&part.name)))
    };
    // the extension finds the new names itself and offers to rename the files
    let is_about_names = |note: &str| note.contains("would get the name") || note.contains("have other numbers");
    let notes = back.changed.notes.iter().map(ToString::to_string);
    object(&[
        ("edits", show(&between(text, &back.changed.text), &Units::new(text))),
        ("changed", names(false)),
        ("deleted", names(true)),
        (
            "notes",
            list(notes.filter(|note| !is_about_names(note)).map(|note| shown(&note))),
        ),
    ])
}

/// The core also checks the text with the parts in it, which nobody has seen yet.
fn without_unknown_lines(problem: Problem, text: &str) -> Problem {
    if let Some((_, name)) = problem.message.split_once(" give the same file ") {
        let message = format!("two parts would have the name {name}");
        return Problem::new(problem.code, message, "change the name in one of them");
    }
    let place = problem.place.filter(|place| place.offset < text.len());
    Problem { place, ..problem }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOP: &str =
        "name: shop\nservices:\n  web:\n    image: nginx # ü\n    debug: no\n  db:\n    image: postgres\n";

    fn has(answer: &str, piece: &str) {
        assert!(answer.contains(piece), "{piece} is missing in {answer}");
    }

    fn yaml<'g>(name: &'g str, text: &'g str) -> Given<'g> {
        Given {
            kind: "yaml",
            name,
            text,
        }
    }

    #[test]
    fn a_trap_has_its_rule_and_its_place() {
        let answer = check(SHOP, "");
        has(
            &answer,
            r#"{"rule":"boolean-word","start":60,"end":62,"message":"Programs"#,
        );
        has(&answer, r#""error":false,"first":null}],"template":false,"parts":2}"#);
        has(&check(SHOP, "lost-zero nonsense boolean-word"), r#"{"findings":[],"#);
        has(&check("a: *b\n", ""), r#""error":true"#);
    }

    #[test]
    fn a_double_key_names_the_first_one() {
        has(
            &check("ü: 1\nb: 2\nb: 3\n", ""),
            r#""rule":"duplicate-key","start":10,"end":11,"#,
        );
        has(&check("ü: 1\nb: 2\nb: 3\n", ""), r#""first":[5,6]"#);
    }

    #[test]
    fn a_broken_text_has_one_mistake_up_to_the_end_of_its_line() {
        let place = |text: &str| {
            let answer = check(text, "");
            assert_eq!(answer.matches(r#""rule":"syntax""#).count(), 1, "{answer}");
            let (_, behind) = answer.split_once(r#""start":"#).unwrap();
            behind.split_once(r#","message""#).unwrap().0.to_string()
        };
        assert_eq!(place("a: 1\nb: [1, 2  \nc: 3\n"), r#"8,"end":13"#);
        assert_eq!(place("a: 1\nb: \"x\nc: }\nd: [\n"), r#"8,"end":10"#);
        assert_eq!(place("a:\n  b\n  c: 1\n"), r#"5,"end":6"#);
        has(&check("a: 1\nb 2\n", ""), r#""parts":0"#);
    }

    #[test]
    fn a_template_has_no_findings() {
        has(
            &check("a: 1\n{{ if x }}\nb: no\n{{ end }}\n", ""),
            r#"{"findings":[],"template":true"#,
        );
    }

    #[test]
    fn an_exception_with_a_wrong_name_is_marked() {
        let answer = check("a: no # ymlio: ignore nonsense\n", "");
        has(
            &answer,
            r#"{"rule":null,"start":6,"end":30,"message":"there is no rule"#,
        );
    }

    #[test]
    fn a_trap_comes_with_edits() {
        assert_eq!(
            fixes(SHOP, "boolean-word", "60"),
            r##"{"fixes":[{"title":"Write \"no\" in quotes","edits":[[60,62,"\"no\""]]},{"title":"Write false","edits":[[60,62,"false"]]}],"allow":[[62,62," # ymlio: ignore boolean-word"]]}"##
        );
        assert_eq!(fixes(SHOP, "boolean-word", "59"), r#"{"fixes":[],"allow":null}"#);
    }

    #[test]
    fn a_mistake_comes_with_edits() {
        has(
            &repairs("ü: 1\nb 2\n"),
            r#"[{"steps":[{"line":2,"hint":"write a colon after the key"}],"edits":[[6,6,":"]]}"#,
        );
        assert_eq!(repairs("a: 1\n"), "[]");
    }

    #[test]
    fn places_have_the_names_of_their_files() {
        assert_eq!(
            places(SHOP),
            r#"{"places":[{"at":"services","shown":"services","folder":"services","names":["web.yml","db.yml"]},{"at":"","shown":"","folder":null,"names":["name.yml","services.yml"]}],"refused":null}"#
        );
        has(
            &places("just a text\n"),
            r#"{"places":[],"refused":"there is nothing to take apart"#,
        );
        has(&places("a: {__IMPORT: b.txt}\n"), "__IMPORT cannot be read here");
    }

    #[test]
    fn small_maps_and_lists_without_names_are_no_places() {
        let text = format!(
            "a:\n  b: {{c: {{d: 1}}, e: {{f: 1}}}}\n  g:\n{}",
            "    - h: 1\n".repeat(20)
        );
        assert_eq!(places(&text).matches(r#""at""#).count(), 1, "{}", places(&text));
        has(&places("- a: 1\n- b: 2\n"), r#""names":["item-1.yml","item-2.yml"]"#);
    }

    #[test]
    fn parts_that_did_not_change_give_no_edits() {
        let answer = split(SHOP, "services");
        has(
            &answer,
            r#"{"kind":"yaml","name":"web.yml","text":"image: nginx # ü\ndebug: no\n"}"#,
        );
        has(&answer, r#""notes":[]"#);
        let parts = [
            yaml("web.yml", "image: nginx # ü\ndebug: no\n"),
            yaml("db.yml", "image: postgres\n"),
        ];
        assert_eq!(
            put_back(SHOP, "services", false, &parts),
            r#"{"edits":[],"changed":[],"deleted":[],"notes":[]}"#
        );
    }

    #[test]
    fn a_file_with_thousands_of_traps_has_a_limit_and_still_its_mistake() {
        let answer = check(&("a: no\n".repeat(3000) + "b 1\nc: 1\n"), "duplicate-key");
        assert_eq!(answer.matches(r#""rule":"boolean-word""#).count(), MOST_FINDINGS);
        assert_eq!(answer.matches(r#""rule":"syntax""#).count(), 1);
    }

    #[test]
    fn only_an_object_has_a_name_of_its_own() {
        let object = "apiVersion: v1\nkind: Service\nmetadata:\n  name: web\n";
        assert_eq!(object_name(object), r#""service-web.yml""#);
        for text in ["a: 1\n", "", "a: [\n", &format!("{object}---\n{object}")] {
            assert_eq!(object_name(text), "null", "{text}");
        }
    }

    #[test]
    fn a_new_file_name_changes_the_key() {
        let renamed = |old, new| Given {
            kind: "renamed",
            name: old,
            text: new,
        };
        let web = "image: nginx # ü\ndebug: no\n";
        let parts = [
            renamed("web.yml", "page.yml"),
            yaml("page.yml", web),
            yaml("db.yml", "image: postgres\n"),
        ];
        assert_eq!(
            put_back(SHOP, "services", true, &parts),
            r#"{"edits":[[23,26,"page"]],"changed":[],"deleted":[],"notes":[]}"#
        );
        for (text, new, expected) in [
            ("web: {a: 1}\n", "no.yml", "\"no\": {a: 1}\n"),
            ("web: {a: 1}\n", "a b.yml", "\"a b\": {a: 1}\n"),
            ("/web: {a: 1}\n", "a/{id}.yml", "\"/a/{id}\": {a: 1}\n"),
            ("x/: {web: {a: 1}}\n", "x/b.yml", "x/: {b: {a: 1}}\n"),
            ("x/web: {a: 1}\n", "x/b.yml", "x/b: {a: 1}\n"),
        ] {
            let old = format!("{}web.yml", if text.starts_with('x') { "x/" } else { "" });
            assert_eq!(rename(text, &Path::default(), &old, new).as_deref(), Some(expected));
        }
        assert_eq!(rename("web: {a: 1}\n", &Path::default(), "web.yml", "../b.yml"), None);
        assert_eq!(
            rename("web: {a: 1}\nb: 1\n", &Path::default(), "web.yml", "b.yml"),
            None
        );
    }

    #[test]
    fn no_message_names_a_line_that_is_not_there() {
        let object = |name: &str| format!("apiVersion: v1\nkind: Service\nmetadata:\n  name: {name}\n");
        let (one, two) = (object("one"), object("two"));
        let text = format!("{one}---\n{two}");
        let parts = [yaml("service-one.yml", &two), yaml("service-two.yml", &two)];
        has(
            &put_back(&text, "", false, &parts),
            r#""line":null,"start":null,"end":null,"message":"two parts would have the name service-two.yml","hint":"change the name in one of them""#,
        );
        let answer = split(&format!("{one}---\n{one}"), "");
        has(
            &answer,
            "line 1 and line 6 give the same file service-one.yml: change one of the keys\"",
        );
    }

    #[test]
    fn the_extension_finds_new_file_names_itself() {
        let object = |kind: &str, name: &str| format!("apiVersion: v1\nkind: {kind}\nmetadata:\n  name: {name}\n");
        let text = format!("{}---\n{}", object("Service", "web"), object("Secret", "key"));
        let (page, key) = (object("Service", "page"), object("Secret", "key"));
        let parts = [yaml("service-web.yml", &page), yaml("secret-key.yml", &key)];
        has(
            &put_back(&text, "", false, &parts),
            r#""changed":["service-web.yml"],"deleted":[],"notes":[]}"#,
        );
        assert_eq!(object_name(&page), r#""service-page.yml""#);
    }

    #[test]
    fn a_changed_part_and_a_missing_one() {
        let parts = [yaml("web.yml", "image: caddy # ü\ndebug: no\n")];
        has(&put_back(SHOP, "services", false, &parts), r#"{"refused":"#);
        assert_eq!(
            put_back(SHOP, "services", true, &parts),
            r#"{"edits":[[39,44,"caddy"],[63,89,""]],"changed":["web.yml"],"deleted":["db.yml"],"notes":[]}"#
        );
        let broken = [yaml("web.yml", "image: \"caddy\n"), yaml("db.yml", "image: postgres\n")];
        has(&put_back(SHOP, "services", false, &broken), r#""part":"web.yml""#);
    }
}
