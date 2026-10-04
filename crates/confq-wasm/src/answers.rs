//! The answers to the requests of the page.

use crate::broken::{explain, first_mistake};
use crate::json::{list, object, optional, raw, shown};
use crate::lines::{lines, lines_of};
use crate::units::Units;
use confq_core::lint::{Rule, lint};
use confq_core::preview::{Preview, Row, Side};
use confq_core::text::{Lines, visible};
use confq_core::{
    File, Json, NodeId, Note, Path, Place, Plan, Problem, PutBackOptions, SplitOptions, Step, TokenKind, Tree,
    is_yaml_name, parse, parse_as,
};
use std::collections::HashMap;

/// A file or a folder from the page.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Given<'g> {
    /// `yaml`, `text` or `folder`.
    pub kind: &'g str,
    /// Its name in the plan.
    pub name: &'g str,
    /// Its current content.
    pub text: &'g str,
}

/// Everything the page shows for a file. Without a path, the file is split where most of it is.
pub fn look(text: &str, name: &str, before: &str, at: Option<&str>) -> String {
    let (tree, units) = (parse(text), Units::new(text));
    let broken = first_mistake(&tree, &units);
    let wanted = at.and_then(|at| at.parse().ok());
    let wanted = wanted.filter(|at| tree.find(0, at).is_ok() && !has_several_documents(&tree));
    let at = wanted.unwrap_or_else(|| usual_place(&tree));
    // the parts are YAML files here, and they cannot hold comments with //
    let comments = parse_as(text, Json::of_name(name)).for_yaml_parts().err();
    let plan = broken.is_none().then(|| comments.map_or_else(|| plan(&tree, &at), Err));
    let refused = plan.as_ref().and_then(|plan| plan.as_ref().err());
    let plan = plan.as_ref().and_then(|plan| plan.as_ref().ok());
    let (findings, remark) = findings(text, &units);
    let folder = folder_for(&at);
    let earlier = (before != text).then(|| parts_of(before, &at)).flatten();
    object(&[
        ("colours", crate::colours::numbers(&tree, &units)),
        ("findings", findings),
        ("remark", optional(remark)),
        ("broken", optional(broken)),
        (
            "refused",
            optional(refused.map(|problem| explain(text, &units, problem))),
        ),
        ("places", places(&tree)),
        ("at", raw(&at.to_string())),
        ("folder", raw(&folder)),
        ("files", optional(plan.map(|plan| files(&tree, plan, earlier.as_ref())))),
        ("change", optional(plan.and_then(|_| change(before, text, &units)))),
        ("notes", notes(plan.into_iter().flat_map(Plan::notes))),
        (
            "apart",
            optional(command("split", name, &at, &folder).as_deref().map(raw)),
        ),
        (
            "back",
            optional(command("combine", name, &at, &folder).as_deref().map(raw)),
        ),
    ])
}

/// What the page shows for one part.
pub fn part(text: &str, before: &str) -> String {
    let (tree, units) = (parse(text), Units::new(text));
    object(&[
        ("colours", crate::colours::numbers(&tree, &units)),
        ("findings", findings(text, &units).0),
        ("broken", optional(first_mistake(&tree, &units))),
        ("change", optional(change(before, text, &units))),
    ])
}

/// Puts parts back into the text and compares the result with an earlier text.
pub fn put_back(text: &str, before: &str, at: &str, parts: &[Given]) -> String {
    let refuse = |problem: &Problem| refused(problem, text, parts);
    let at: Path = match at.parse() {
        Ok(at) => at,
        Err(problem) => return refuse(&problem),
    };
    let (folders, files): (Vec<&Given>, Vec<&Given>) = parts.iter().partition(|part| part.kind == "folder");
    let folders: Vec<String> = folders.iter().map(|folder| folder.name.to_string()).collect();
    let files = files.iter().map(|part| File {
        is_text: part.kind == "text",
        ..File::yaml(part.name, part.text)
    });
    let options = PutBackOptions {
        split: split_options(&at),
        folders: &folders,
        ..PutBackOptions::default()
    };
    let back = match parse(text).put_back(&files.collect::<Vec<_>>(), &options) {
        Ok(back) => back.changed,
        Err(problem) => return refuse(&problem),
    };
    let units = Units::new(&back.text);
    object(&[
        ("text", raw(&back.text)),
        ("colours", crate::colours::numbers(&parse(&back.text), &units)),
        ("findings", findings(&back.text, &units).0),
        ("change", optional(change(before, &back.text, &units))),
    ])
}

/// With the part it is about, if the message starts with its name.
fn refused(problem: &Problem, text: &str, parts: &[Given]) -> String {
    let message = |part: &Given| {
        problem
            .message
            .strip_prefix(part.name)?
            .strip_prefix(": ")
            .map(str::to_string)
    };
    let Some((part, message)) = parts.iter().find_map(|part| Some((part, message(part)?))) else {
        return object(&[("refused", explain(text, &Units::new(text), problem))]);
    };
    let is_second = problem.code == "several-documents";
    let place = problem
        .place
        .or_else(|| second_document(part.text).filter(|_| is_second));
    let problem = Problem {
        message,
        place,
        ..problem.clone()
    };
    let refused = explain(part.text, &Units::new(part.text), &problem);
    object(&[("refused", refused), ("part", raw(part.name))])
}

/// The place of the `---` between the first two documents.
fn second_document(text: &str) -> Option<Place> {
    let tree = parse(text);
    let end = tree.node(tree.documents().first()?.root?).outer().end;
    let mut marks = tree
        .tokens()
        .iter()
        .filter(|token| token.kind == TokenKind::DocumentStart);
    marks
        .find(|mark| mark.span.start >= end)
        .map(|mark| tree.place(mark.span.start))
}

fn split_options(at: &Path) -> SplitOptions<'_> {
    SplitOptions {
        at: Some(at).filter(|at| !at.is_empty()),
        ..SplitOptions::default()
    }
}

/// Each document becomes a file then, and a path cannot say which one it means.
fn has_several_documents(tree: &Tree) -> bool {
    tree.documents()
        .iter()
        .filter(|document| document.root.is_some())
        .count()
        > 1
}

fn plan(tree: &Tree, at: &Path) -> Result<Plan, Problem> {
    let plan = tree.plan_split(&split_options(at));
    // the sentence says it all
    let plan = plan.map_err(|problem| Problem { place: None, ..problem })?;
    if plan.files().is_empty() && plan.folders().is_empty() {
        let message = "there is nothing to split, the map or the list is empty";
        return Err(Problem::new("nothing-to-split", message, ""));
    }
    crate::names::check(tree, &plan)?;
    Ok(plan)
}

fn files(tree: &Tree, plan: &Plan, earlier: Option<&HashMap<String, String>>) -> String {
    let files = plan.files().iter().zip(lines(tree, plan)).map(|(file, (first, last))| {
        let before = earlier.map(|earlier| earlier.get(&file.name).map_or("", String::as_str));

        object(&[
            ("kind", raw(if file.mark.is_some() { "text" } else { "yaml" })),
            ("name", raw(&file.name)),
            ("shown", shown(&file.name)),
            ("text", raw(&file.part.text)),
            ("before", optional(before.map(raw))),
            ("lines", list([first.to_string(), last.to_string()])),
        ])
    });
    let folders = plan.folders().iter().map(|name| {
        object(&[
            ("kind", raw("folder")),
            ("name", raw(name)),
            ("shown", shown(name)),
            ("text", raw("")),
        ])
    });
    list(files.chain(folders))
}

/// The parts of an earlier text by their name.
fn parts_of(text: &str, at: &Path) -> Option<HashMap<String, String>> {
    let plan = plan(&parse(text), at).ok()?;
    let files = plan.files().iter();
    Some(files.map(|file| (file.name.clone(), file.part.text.clone())).collect())
}

/// The findings, and why nothing was checked if that is the case.
fn findings(text: &str, units: &Units) -> (String, Option<String>) {
    let report = match lint(text.as_bytes(), &[]) {
        Ok(report) => report,
        Err(problem) => {
            let line = problem.place.map(|place| place.line);
            return (list([]), Some(note(line, &sentence(&problem))));
        }
    };
    let remark = report.template.map(|place| {
        let words = "Traps are not looked for in this template, because this line only becomes YAML when it runs.";
        note(Some(place.line), words)
    });
    let traps = report.findings.iter().filter(|finding| finding.rule != Rule::Syntax);
    let traps = traps.map(|finding| {
        object(&[
            ("line", finding.place.line.to_string()),
            ("start", units.at(finding.place.offset).to_string()),
            ("end", units.at(finding.end.offset).to_string()),
            ("message", shown(&format!("{} {}", finding.message, finding.fix))),
        ])
    });
    (list(traps), remark)
}

fn sentence(problem: &Problem) -> String {
    if problem.hint.is_empty() {
        problem.to_string()
    } else {
        format!("{problem}: {}", problem.hint)
    }
}

fn note(line: Option<usize>, message: &str) -> String {
    let line = optional(line.map(|line| line.to_string()));
    object(&[("line", line), ("message", shown(message))])
}

fn notes<'n>(notes: impl IntoIterator<Item = &'n Note>) -> String {
    let notes = notes.into_iter();
    list(notes.map(|found| note(found.place.map(|place| place.line), &found.message)))
}

const MOST_OLD_LINES: usize = 12;

/// The new lines, and the old ones that have no line in their place now. `None` if both texts are the same.
fn change(before: &str, text: &str, units: &Units) -> Option<String> {
    let preview = Preview::new(before, text, 1);
    let starts = line_starts(text);
    let (mut new_lines, mut old_lines) = (Vec::new(), Vec::new());
    for hunk in &preview.hunks {
        let mut line = hunk.new.start;
        let is_same = |row: &Row| row.side == Side::Same;
        for run in hunk.rows.chunk_by(|one, two| is_same(one) == is_same(two)) {
            if run.iter().any(is_same) {
                line += run.len();
                continue;
            }
            let (old, new): (Vec<&Row>, Vec<&Row>) = run.iter().partition(|row| row.side == Side::Old);
            let has_partners = old.len() == new.len();
            if !has_partners && !old.is_empty() {
                let texts = old.iter().take(MOST_OLD_LINES).map(|row| shown(&words(row)));
                let hidden = old.len().saturating_sub(MOST_OLD_LINES);
                old_lines.push(list([(line + 1).to_string(), list(texts), hidden.to_string()]));
            }
            for (index, row) in new.iter().enumerate() {
                let old = old.get(index).filter(|_| has_partners);
                let before = old.map_or_else(String::new, |old| words_before(old, row));
                let start = starts.get(line).copied().unwrap_or_default();
                line += 1;
                new_lines.push(list([
                    line.to_string(),
                    changed_pieces(row, start, units),
                    shown(&before),
                ]));
            }
        }
    }
    (!preview.hunks.is_empty()).then(|| {
        object(&[
            ("summary", raw(&preview.summary())),
            ("new", list(new_lines)),
            ("old", list(old_lines)),
        ])
    })
}

fn changed_pieces(row: &Row, start: usize, units: &Units) -> String {
    let mut at = start;
    list(row.pieces.iter().filter_map(|piece| {
        let start = at;
        at += piece.text.len();
        let range = || list([units.at(start).to_string(), units.at(at).to_string()]);
        piece.is_changed.then(range)
    }))
}

fn words(row: &Row) -> String {
    row.pieces.iter().map(|piece| piece.text).collect()
}

/// The changed words of an old line, empty if the new line only has more of them.
fn words_before(old: &Row, new: &Row) -> String {
    let line = words(old);
    let (mut at, mut changed) = (0, None);
    for piece in &old.pieces {
        let start = at;
        at += piece.text.len();
        if piece.is_changed {
            changed = Some((changed.map_or(start, |(first, _)| first), at));
        }
    }
    let Some((start, end)) = changed else {
        let has_more = new.pieces.iter().any(|piece| piece.is_changed);
        return if has_more { String::new() } else { line.trim().into() };
    };
    let (before, behind) = (line.get(..start), line.get(end..));
    let start = before.and_then(|before| before.rfind(' ')).map_or(0, |at| at + 1);
    let end = behind
        .and_then(|behind| behind.find(' '))
        .map_or(line.len(), |at| end + at);
    line.get(start..end).unwrap_or_default().trim().into()
}

fn line_starts(text: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let (mut starts, mut at) = (vec![0], 0);
    while at < bytes.len() {
        let length = confq_core::text::break_length(bytes, at);
        at += length.max(1);
        if length > 0 {
            starts.push(at);
        }
    }
    starts
}

/// The entry that is most of the text and has maps in it, such as `services` or `jobs`. Otherwise the top.
fn usual_place(tree: &Tree) -> Path {
    let root = tree.documents().iter().find_map(|document| document.root);
    let entries = root.filter(|_| !has_several_documents(tree)).into_iter();
    let count = tree.text().lines().count();
    let starts = Lines::new(tree.text());
    let found = entries.flat_map(|root| tree.entries(root)).find(|(key, value)| {
        let (first, last) = lines_of(tree, &starts, tree.node(*value).outer());
        let (maps, others): (Vec<_>, Vec<_>) = tree
            .entries(*value)
            .partition(|(_, value)| tree.entries(*value).next().is_some());
        !tree.node(*key).is_collection() && maps.len() > others.len() && (last - first + 1) * 2 > count
    });
    found.map_or_else(Path::default, |(key, _)| {
        Path::default().join(Step::Key(tree.value(key).into_owned()))
    })
}

/// Limits for the places offered.
const DEEPEST: usize = 3;
const MOST_PLACES: usize = 60;

/// The collections that can be split, the whole document first.
fn places(tree: &Tree) -> String {
    let root = tree.documents().iter().find_map(|document| document.root);
    let Some(root) = root.filter(|_| !has_several_documents(tree)) else {
        return list([]);
    };
    let mut found = Vec::new();
    add_places(tree, root, &Path::default(), &mut found);
    list(found)
}

fn add_places(tree: &Tree, id: NodeId, path: &Path, found: &mut Vec<String>) {
    let children: Vec<(Option<NodeId>, NodeId)> = if tree.entries(id).next().is_some() {
        tree.entries(id).map(|(key, value)| (Some(key), value)).collect()
    } else {
        tree.children(id).map(|item| (None, item)).collect()
    };
    if children.is_empty() || found.len() == MOST_PLACES {
        return;
    }
    found.push(object(&[
        ("path", raw(&path.to_string())),
        ("shown", shown(&path.to_string())),
    ]));
    if path.steps().len() == DEEPEST {
        return;
    }
    for (index, (key, value)) in children.into_iter().enumerate() {
        let step = match key {
            Some(key) if tree.node(key).is_collection() => continue,
            Some(key) => Step::Key(tree.value(key).into_owned()),
            None => Step::Index(index),
        };
        add_places(tree, value, &path.join(step), found);
    }
}

/// The folder for the parts: the last key if it is a simple word.
fn folder_for(at: &Path) -> String {
    let is_simple = |key: &&str| {
        let is_word = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '-');
        key.starts_with(|first: char| first.is_ascii_alphabetic()) && key.chars().all(is_word)
    };
    let key = at.steps().last().and_then(Step::as_key).filter(is_simple);
    key.filter(|key| !is_yaml_name(key)).unwrap_or("parts").to_string()
}

/// The same split as a command for the terminal, if every shell reads it the same way.
fn command(name: &str, file: &str, at: &Path, folder: &str) -> Option<String> {
    let file = if file.starts_with('-') {
        format!("./{file}")
    } else {
        file.to_string()
    };
    let file = shell_word(&file)?;
    let at = if at.is_empty() {
        String::new()
    } else {
        format!(" --at {}", shell_word(&at.to_string())?)
    };
    Some(match name {
        "split" => format!("confq split {file}{at} -o {folder}"),
        _ => format!("confq combine {folder} --into {file}{at}"),
    })
}

/// `None` if PowerShell, `cmd.exe` or fish would read something else than bash. The word can come from a stranger's link.
fn shell_word(word: &str) -> Option<String> {
    let is_special = |letter: char| letter.is_control() || r"'‘’‚‛“”„`$;&|<>^%\".contains(letter);
    let is_simple = |letter: char| letter.is_alphanumeric() || "._-/:@+=,".contains(letter);
    if word.contains(is_special) || visible(word) != word {
        None
    } else if !word.is_empty() && word.chars().all(is_simple) {
        Some(word.to_string())
    } else {
        Some(format!("'{word}'"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repairs;

    const SHOP: &str =
        "name: shop\nservices:\n  web:\n    image: nginx # ü\n    debug: no\n  db:\n    image: postgres\n";

    fn look_at(text: &str, name: &str, at: &str) -> String {
        look(text, name, text, Some(at))
    }

    fn yaml<'g>(name: &'g str, text: &'g str) -> Given<'g> {
        Given {
            kind: "yaml",
            name,
            text,
        }
    }

    fn has(answer: &str, piece: &str) {
        assert!(answer.contains(piece), "{piece} is missing in {answer}");
    }

    #[test]
    fn a_file_comes_with_its_parts_and_the_command_for_them() {
        let answer = look_at(SHOP, "compose.yml", "services");
        has(
            &answer,
            r#""name":"web.yml","shown":"web.yml","text":"image: nginx # ü\ndebug: no\n","before":null,"lines":[3,5]"#,
        );
        has(
            &answer,
            r#""apart":"confq split compose.yml --at services -o services""#,
        );
        has(
            &answer,
            r#""back":"confq combine services --into compose.yml --at services""#,
        );
        has(
            &answer,
            r#""places":[{"path":"","shown":""},{"path":"services","shown":"services"},{"path":"services.web","#,
        );
    }

    #[test]
    fn traps_have_the_place_where_javascript_finds_them() {
        let answer = look_at(SHOP, "compose.yml", "");
        let at = SHOP.encode_utf16().collect::<Vec<_>>();
        let word: Vec<u16> = "no\n".encode_utf16().collect();
        let start = at.windows(3).rposition(|piece| piece == word).unwrap();
        has(&answer, &format!(r#"{{"line":5,"start":{start},"end":{}"#, start + 2));
    }

    #[test]
    fn a_name_that_a_shell_could_run_has_no_command() {
        for name in [
            "compose.yml';New-Item PROOF;#.yml",
            "compose.yml\u{15}touch PROOF\n",
            "compose.yml&calc.exe&rem ",
            "compose.yml’;New-Item PROOF;#",
            "compose\\",
            "compose\u{202E}lmy.exe",
        ] {
            has(&look_at(SHOP, name, ""), r#""apart":null,"back":null"#);
        }
        let key = "\"a';New-Item PROOF;#\": {b: {c: 1}, d: {e: 2}}\n";
        has(&look(key, "a.yml", key, None), r#""apart":null,"back":null"#);
        has(
            &look_at("\"a.b\": {c: 1}\n", "my file.yml", "\"a.b\""),
            r#""apart":"confq split 'my file.yml' --at '\"a.b\"' -o parts""#,
        );
    }

    #[test]
    fn a_path_that_leads_nowhere_counts_as_none() {
        for at in ["gone", "services.web.image.x", "[", "a..b"] {
            has(&look_at(SHOP, "a.yml", at), r#""at":"services","folder":"services""#);
        }
        has(&look_at(SHOP, "a.yml", ""), r#""at":"","folder":"parts""#);
    }

    #[test]
    fn several_documents_leave_no_choice() {
        let answer = look_at(
            "apiVersion: v1\nkind: Service\nmetadata: {name: web}\n---\napiVersion: batch/v1\nkind: Job\nmetadata: {name: web}\n",
            "k8s.yml",
            "metadata",
        );
        has(&answer, r#""places":[],"at":"","folder":"parts""#);
        has(&answer, r#""name":"service-web.yml""#);
        has(&answer, r#""apart":"confq split k8s.yml -o parts""#);
    }

    #[test]
    fn a_broken_file_has_a_cause_and_a_repair_and_no_parts() {
        let text = "name: \"web\nport: no\n";
        let answer = look_at(text, "web.yml", "");
        has(
            &answer,
            r#""broken":{"line":1,"start":6,"end":10,"message":"the quote \" is never closed""#,
        );
        has(&answer, r#""files":null"#);
        assert!(!answer.contains(r#""rule":"syntax""#), "{answer}");
        let repairs = repairs(text);
        has(&repairs, r#""message":"the quote \" that opens here is never closed""#);
        has(&repairs, r#""text":"name: \"web\"\nport: no\n""#);
        has(
            &repairs,
            r#"["-",1,[["name: \"web",false]]],["+",1,[["name: \"web",false],["\"",true]]],[" ",2,"#,
        );
    }

    #[test]
    fn the_same_repair_is_said_once() {
        let repairs = repairs("a:\n\tb: 1\n\tc: 2\n");
        assert_eq!(repairs.matches(r#""causes""#).count(), 1, "{repairs}");
        assert_eq!(crate::repairs("a: 1\n"), "[]");
    }

    #[test]
    fn a_long_repair_is_cut() {
        let text = format!("a:\n  b: 1\n   c: 2\n{}", "   d: x\n".repeat(9));
        let repairs = repairs(&text);
        has(&repairs, r#"["d: x",false]]],7,["+",3,"#);
    }

    #[test]
    fn a_text_that_is_no_yaml_gets_one_sentence() {
        let text = "public void start() {\n  log(\"web: \" + port);\n  run(\"a: b\");\n}\n";
        has(
            &look_at(text, "a.yml", ""),
            r#""message":"this is not YAML, it looks like program code","hint":"""#,
        );
        assert_eq!(repairs(text), "[]");
    }

    #[test]
    fn what_cannot_be_taken_apart_says_why() {
        has(
            &look_at("just a text\n", "a.yml", ""),
            r#""refused":{"line":null,"start":null,"end":null,"message":"there is nothing to take apart, this is a single value"#,
        );
        has(&look_at("{}\n", "a.yml", ""), "the map or the list is empty");
        has(
            &look_at("a: {__IMPORT: b.txt}\n", "a.yml", ""),
            "__IMPORT cannot be read here",
        );
    }

    #[test]
    fn a_changed_part_changes_its_lines_and_no_others() {
        let parts = [
            yaml("web.yml", "image: nginx # ü\ndebug: yes\n"),
            yaml("db.yml", "image: postgres\n"),
        ];
        let answer = put_back(SHOP, SHOP, "services", &parts);
        has(&answer, r#""summary":"1 line changed, 6 stay exactly as they are""#);
        has(&answer, r#"debug: yes\n  db:"#);
        let place = SHOP.find("debug").unwrap() - 1 + "debug: ".len();
        has(
            &answer,
            &format!(r#""new":[[5,[[{place},{}]],"no"]],"old":[]"#, place + 3),
        );
    }

    #[test]
    fn a_part_with_an_alias_without_an_anchor_changes_nothing() {
        let parts = [yaml("a.yml", "*.example.com\n")];
        let answer = put_back("a: 1\n", "a: 1\n", "", &parts);
        has(
            &answer,
            r#"{"refused":{"line":1,"start":0,"end":13,"message":"the alias \"*...\" has no anchor before it"#,
        );
        has(&answer, r#""part":"a.yml""#);
        assert!(!answer.contains("summary"));
    }

    #[test]
    fn a_part_with_two_documents_says_where_the_second_one_starts() {
        let parts = [yaml("a.yml", "---\n# ü\nx: 1\n---\ny: 2\n")];
        let answer = put_back("a: 1\n", "a: 1\n", "", &parts);
        has(
            &answer,
            r#"{"refused":{"line":4,"start":13,"end":16,"message":"the text has several documents"#,
        );
        has(&answer, r#""part":"a.yml""#);
    }

    #[test]
    fn a_name_that_the_program_refuses_gives_no_parts() {
        let answer = look_at("a: 1\n\"b\\\\c\":\n  d: 1\n", "a.yml", "");
        has(
            &answer,
            r#""refused":{"line":2,"start":5,"end":12,"message":"the file name \"b\\c.yml\" contains a backslash""#,
        );
        has(&answer, r#""files":null"#);
    }

    #[test]
    fn a_broken_part_changes_nothing() {
        let parts = [yaml("web.yml", "image: \"nginx\n"), yaml("db.yml", "image: postgres\n")];
        let answer = put_back(SHOP, SHOP, "services", &parts);
        has(&answer, r#"{"refused":{"line":1,"start":7,"#);
        assert!(!answer.contains("summary"));
        has(&part("image: \"nginx\n", ""), r#""broken":{"line":1"#);
    }

    #[test]
    fn folders_without_files_are_kept() {
        let text = "empty/: {}\na: 1\n";
        has(&look_at(text, "a.yml", ""), r#"{"kind":"folder","name":"empty""#);
        let parts = [
            yaml("a.yml", "2\n"),
            Given {
                kind: "folder",
                name: "empty",
                text: "",
            },
        ];
        has(&put_back(text, text, "", &parts), r#""text":"empty/: {}\na: 2\n""#);
    }

    #[test]
    fn a_template_says_why_it_has_no_traps() {
        let answer = look_at("a: 1\n{{ if x }}\nb: no\n{{ end }}\n", "a.yml", "");
        has(
            &answer,
            r#""remark":{"line":2,"message":"Traps are not looked for in this template"#,
        );
        has(
            &look_at("a: no # confq: ignore nonsense\n", "a.yml", ""),
            r#""remark":{"line":1,"message":"#,
        );
    }

    #[test]
    fn commands_can_be_pasted() {
        let command = |file, at: &str| command("split", file, &at.parse().unwrap(), &folder_for(&at.parse().unwrap()));
        assert_eq!(
            command("my file.yml", "a[0]"),
            Some("confq split 'my file.yml' --at 'a[0]' -o parts".into())
        );
        assert_eq!(
            command("-x.yml", "a.b"),
            Some("confq split ./-x.yml --at a.b -o b".into())
        );
        assert_eq!(command("it's.yml", ""), None);
        assert_eq!(folder_for(&r#""a.yml""#.parse().unwrap()), "parts");
    }

    #[test]
    fn nothing_unseen_is_hidden_from_people() {
        let answer = look_at("\"a\\u202Eb\": 1\nc: 2\n", "a.yml", "");
        assert!(!answer.contains('\u{202e}'), "{answer}");
    }

    #[test]
    fn json_with_comments_is_refused_as_in_the_program() {
        for text in [
            "{\n  // x\n  \"a\": {\"b\": 1}\n}\n",
            "{\n  \"a\": {\"b\": 1, // x\n  \"c\": 2}\n}\n",
        ] {
            let answer = look(text, "tsconfig.json", text, None);
            assert!(
                answer.contains("this is JSON with comments, and its parts would be YAML"),
                "{answer}"
            );
        }
        let plain = look("{\"a\": {\"b\": 1}}", "a.json", "", None);
        assert!(!plain.contains("JSON with comments"), "{plain}");
    }

    #[test]
    fn a_file_is_split_where_most_of_it_is() {
        let at = |text: &str| {
            let answer = look(text, "a.yml", text, None);
            let (_, behind) = answer.split_once(r#""at":""#).unwrap();
            behind.split_once('"').unwrap().0.to_string()
        };
        assert_eq!(at(SHOP), "services");
        assert_eq!(
            at("on: push\njobs:\n  build:\n    runs-on: ubuntu-latest\n    steps: []\n"),
            "jobs"
        );
        assert_eq!(at("name: a\nscripts:\n  test: x\n  build: y\n  lint: z\n"), "");
        assert_eq!(at("a: {b: {c: 1}}\nd: 1\ne: 2\nf: 3\n"), "");
        assert_eq!(at("- a: {b: 1}\n"), "");
        assert_eq!(at("a:\n  b:\n    c: 1\n---\na: 1\n"), "");
    }

    #[test]
    fn earlier_changes_are_shown_too() {
        let now = SHOP.replace("nginx", "caddy");
        let answer = look(&now, "a.yml", SHOP, Some("services"));
        has(&answer, r#""before":"image: nginx # ü\ndebug: no\n""#);
        has(&answer, r#""before":"image: postgres\n""#);
        has(&look("a: 1\nb: 2\n", "a.yml", "a: 1\n", None), r#""before":"""#);
        has(&look("a: 1\n", "a.yml", "a: '1\n", None), r#""before":null"#);
        has(
            &answer,
            r#""change":{"summary":"1 line changed, 6 stay exactly as they are""#,
        );
        has(&look_at(SHOP, "a.yml", ""), r#""change":null"#);
        has(&part("a: 2\n", "a: 1\n"), r#""new":[[1,[[3,4]],"1"]]"#);
    }

    #[test]
    fn a_changed_line_has_the_words_that_were_there_before() {
        let before = |old: &str, new: &str| change(old, new, &Units::new(new)).unwrap();
        has(
            &before("a: nginx:1.27 # b\n", "a: nginx:1.29 # b\n"),
            r#","nginx:1.27"]"#,
        );
        has(&before("a: b\n", "a: b # c\n"), r#",""]"#);
        has(&before("a: b # c\n", "a: b\n"), r#","b # c"]"#);
        has(&before("image: nginx\n", "build: .\n"), r#","image: nginx"]"#);
    }

    #[test]
    fn lines_that_are_gone_come_with_their_text() {
        let old = "a: 1\nb: 2\nc: 3\nd: 4\n";
        let changed = |new: &str| change(old, new, &Units::new(new)).unwrap();
        has(&changed("a: 1\nd: 4\n"), r#""new":[],"old":[[2,["b: 2","c: 3"],0]]"#);
        has(
            &changed("a: 1\nx: 5\nd: 4\n"),
            r#""new":[[2,[],""]],"old":[[2,["b: 2","c: 3"],0]]"#,
        );
        has(&changed("a: 1\nb: 2\nc: 3\n"), r#""old":[[4,["d: 4"],0]]"#);
    }
}
