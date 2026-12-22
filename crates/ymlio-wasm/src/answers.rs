//! The answers to the requests of the page.

use crate::broken::{explain, rows};
use crate::json::{list, object, optional, raw, shown};
use crate::units::Units;
use ymlio_core::lint::{Rule, lint};
use ymlio_core::preview::{Preview, Side};
use ymlio_core::{
    File, NodeId, Note, Path, Plan, Problem, PutBackOptions, SplitOptions, Step, Tree, is_yaml_name, parse,
};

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

/// Everything the page shows for a file: colours, findings, the mistake, places to split, and parts.
pub fn look(text: &str, name: &str, at: &str) -> String {
    let (tree, units) = (parse(text), Units::new(text));
    let broken = explain(&tree, &units);
    let at: Path = at.parse().unwrap_or_default();
    let is_there = tree.find(0, &at).is_ok() && !has_several_documents(&tree);
    let at = if is_there { at } else { Path::default() };
    let plan = broken.is_none().then(|| plan(&tree, &at));
    let refused = plan.as_ref().and_then(|plan| plan.as_ref().err());
    let plan = plan.as_ref().and_then(|plan| plan.as_ref().ok());
    let (findings, remark) = findings(text, &units);
    let folder = folder_for(&at);
    object(&[
        ("colours", crate::colours::numbers(&tree, &units)),
        ("findings", findings),
        ("remark", optional(remark.map(|remark| shown(&remark)))),
        ("broken", optional(broken)),
        (
            "refused",
            optional(refused.map(|problem| problem_for_people(problem, &units))),
        ),
        ("places", places(&tree)),
        ("at", raw(&at.to_string())),
        ("folder", raw(&folder)),
        ("files", optional(plan.map(files))),
        ("notes", notes(plan.into_iter().flat_map(Plan::notes))),
        ("apart", raw(&command("split", name, &at, &folder))),
        ("back", raw(&command("combine", name, &at, &folder))),
    ])
}

/// The colours of one part, and its mistake.
pub fn colours(text: &str) -> String {
    let (tree, units) = (parse(text), Units::new(text));
    object(&[
        ("colours", crate::colours::numbers(&tree, &units)),
        ("broken", optional(explain(&tree, &units))),
    ])
}

/// Puts parts back into the text and compares the result with the original.
pub fn put_back(text: &str, at: &str, parts: &[Given]) -> String {
    let refuse = |problem: &Problem| object(&[("refused", problem_for_people(problem, &Units::new(text)))]);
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
    let tree = parse(text);
    let back = match tree.put_back(&files.collect::<Vec<_>>(), &options) {
        Ok(back) => back.changed,
        Err(problem) => return refuse(&problem),
    };
    let units = Units::new(&back.text);
    let preview = Preview::new(text, &back.text, 1);
    object(&[
        ("text", raw(&back.text)),
        ("colours", crate::colours::numbers(&parse(&back.text), &units)),
        ("findings", findings(&back.text, &units).0),
        ("summary", raw(&preview.summary())),
        ("rows", rows(&preview)),
        ("changed", changed(&back.text, &preview, &units)),
        ("notes", notes(&back.notes)),
    ])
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
    let plan = tree.plan_split(&split_options(at))?;
    if plan.files().is_empty() && plan.folders().is_empty() {
        let message = "there is nothing to split, the map or the list is empty";
        return Err(Problem::new("nothing-to-split", message, ""));
    }
    Ok(plan)
}

fn files(plan: &Plan) -> String {
    let files = plan.files().iter().map(|file| {
        let path = file.part.path.to_string();
        object(&[
            ("kind", raw(if file.mark.is_some() { "text" } else { "yaml" })),
            ("name", raw(&file.name)),
            ("shown", shown(&file.name)),
            ("text", raw(&file.part.text)),
            ("path", shown(&path)),
            ("line", file.part.place.line.to_string()),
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

/// The findings, and why nothing was checked if that is the case.
fn findings(text: &str, units: &Units) -> (String, Option<String>) {
    let report = match lint(text.as_bytes(), &[]) {
        Ok(report) => report,
        Err(problem) => return (list([]), Some(sentence(&problem))),
    };
    let remark = report.template.map(|place| {
        let line = place.line;
        format!("Traps are not looked for in this template: line {line} only becomes YAML when the template runs.")
    });
    let traps = report.findings.iter().filter(|finding| finding.rule != Rule::Syntax);
    let traps = traps.map(|finding| {
        object(&[
            ("rule", raw(finding.rule.name())),
            ("line", finding.place.line.to_string()),
            ("start", units.at(finding.place.offset).to_string()),
            ("end", units.at(finding.end.offset).to_string()),
            ("message", shown(&finding.message)),
            ("fix", shown(&finding.fix)),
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

fn problem_for_people(problem: &Problem, units: &Units) -> String {
    object(&[
        ("message", shown(&problem.message)),
        ("hint", shown(&problem.hint)),
        ("line", optional(problem.place.map(|place| place.line.to_string()))),
        (
            "start",
            optional(problem.place.map(|place| units.at(place.offset).to_string())),
        ),
    ])
}

fn notes<'n>(notes: impl IntoIterator<Item = &'n Note>) -> String {
    list(notes.into_iter().map(|note| shown(&note.to_string())))
}

/// The start and end of every new line, with its changed pieces.
fn changed(text: &str, preview: &Preview, units: &Units) -> String {
    let mut starts = vec![0];
    let bytes = text.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let length = ymlio_core::text::break_length(bytes, at);
        at += length.max(1);
        if length > 0 {
            starts.push(at);
        }
    }
    let rows = preview.hunks.iter().flat_map(|hunk| &hunk.rows);
    let new = rows.filter(|row| row.side == Side::New);
    list(new.filter_map(|row| {
        let line = row.new_line?;
        let mut at = *starts.get(line - 1)?;
        let mut pieces = Vec::new();
        for piece in &row.pieces {
            let end = at + piece.text.len();
            if piece.is_changed {
                pieces.push(list([units.at(at).to_string(), units.at(end).to_string()]));
            }
            at = end;
        }
        Some(list([line.to_string(), list(pieces)]))
    }))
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
        ("entries", children.len().to_string()),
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

/// The same split as a command for the terminal.
fn command(name: &str, file: &str, at: &Path, folder: &str) -> String {
    let file = if file.starts_with('-') {
        format!("./{file}")
    } else {
        file.to_string()
    };
    let file = shell_word(&file);
    let at = if at.is_empty() {
        String::new()
    } else {
        format!(" --at {}", shell_word(&at.to_string()))
    };
    match name {
        "split" => format!("ymlio split {file}{at} -o {folder}"),
        _ => format!("ymlio combine {folder} --into {file}{at}"),
    }
}

fn shell_word(word: &str) -> String {
    let is_simple =
        |letter: char| letter.is_ascii_alphanumeric() || "._-/:@%+=,".contains(letter) || !letter.is_ascii();
    if !word.is_empty() && word.chars().all(is_simple) {
        word.to_string()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repairs;

    const SHOP: &str =
        "name: shop\nservices:\n  web:\n    image: nginx # ü\n    debug: no\n  db:\n    image: postgres\n";

    fn has(answer: &str, piece: &str) {
        assert!(answer.contains(piece), "{piece} is missing in {answer}");
    }

    #[test]
    fn a_file_comes_with_its_parts_and_the_command_for_them() {
        let answer = look(SHOP, "compose.yml", "services");
        has(
            &answer,
            r#""name":"web.yml","shown":"web.yml","text":"image: nginx # ü\ndebug: no\n","path":"services.web","line":4"#,
        );
        has(
            &answer,
            r#""apart":"ymlio split compose.yml --at services -o services""#,
        );
        has(
            &answer,
            r#""back":"ymlio combine services --into compose.yml --at services""#,
        );
        has(
            &answer,
            r#""places":[{"path":"","shown":"","entries":2},{"path":"services","shown":"services","entries":2},{"path":"services.web","#,
        );
    }

    #[test]
    fn traps_have_the_place_where_javascript_finds_them() {
        let answer = look(SHOP, "compose.yml", "");
        let at = SHOP.encode_utf16().collect::<Vec<_>>();
        let word: Vec<u16> = "no\n".encode_utf16().collect();
        let start = at.windows(3).rposition(|piece| piece == word).unwrap();
        has(
            &answer,
            &format!(r#""rule":"boolean-word","line":5,"start":{start},"end":{}"#, start + 2),
        );
    }

    #[test]
    fn a_path_that_leads_nowhere_counts_as_none() {
        for at in ["gone", "services.web.image.x", "[", "a..b"] {
            let answer = look(SHOP, "a.yml", at);
            has(&answer, r#""at":"","folder":"parts""#);
            has(&answer, r#""name":"services.yml""#);
        }
    }

    #[test]
    fn several_documents_leave_no_choice() {
        let answer = look(
            "apiVersion: v1\nkind: Service\nmetadata: {name: web}\n---\napiVersion: batch/v1\nkind: Job\nmetadata: {name: web}\n",
            "k8s.yml",
            "metadata",
        );
        has(&answer, r#""places":[],"at":"","folder":"parts""#);
        has(&answer, r#""name":"service-web.yml""#);
        has(&answer, r#""apart":"ymlio split k8s.yml -o parts""#);
    }

    #[test]
    fn a_broken_file_has_a_cause_and_a_repair_and_no_parts() {
        let text = "name: \"web\nport: no\n";
        let answer = look(text, "web.yml", "");
        has(
            &answer,
            r#""broken":{"line":1,"start":6,"message":"the quote \" is never closed""#,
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
    fn a_text_that_is_no_yaml_gets_one_sentence() {
        let text = "public void start() {\n  log(\"web: \" + port);\n  run(\"a: b\");\n}\n";
        has(
            &look(text, "a.yml", ""),
            r#""message":"this is not YAML, it looks like program code","hint":"""#,
        );
        assert_eq!(repairs(text), "[]");
    }

    #[test]
    fn what_cannot_be_taken_apart_says_why() {
        has(
            &look("just a text\n", "a.yml", ""),
            r#""refused":{"message":"there is nothing to take apart, this is a single value"#,
        );
        has(&look("{}\n", "a.yml", ""), "the map or the list is empty");
        has(
            &look("a: {__IMPORT: b.txt}\n", "a.yml", ""),
            "__IMPORT cannot be read here",
        );
    }

    #[test]
    fn a_changed_part_changes_its_lines_and_no_others() {
        let parts = [
            Given {
                kind: "yaml",
                name: "web.yml",
                text: "image: nginx # ü\ndebug: yes\n",
            },
            Given {
                kind: "yaml",
                name: "db.yml",
                text: "image: postgres\n",
            },
        ];
        let answer = put_back(SHOP, "services", &parts);
        has(&answer, r#""summary":"1 line changed, 6 stay exactly as they are""#);
        has(&answer, r#"debug: yes\n  db:"#);
        let place = SHOP.find("debug").unwrap() - 1 + "debug: ".len();
        has(&answer, &format!(r#""changed":[[5,[[{place},{}]]]]"#, place + 3));
    }

    #[test]
    fn a_part_with_an_alias_without_an_anchor_changes_nothing() {
        let parts = [Given {
            kind: "yaml",
            name: "a.yml",
            text: "*.example.com\n",
        }];
        let answer = put_back("a: 1\n", "", &parts);
        has(&answer, r#"{"refused":{"message":""#);
        has(&answer, r#"the alias \"*.example.com\" has no anchor before it"#);
        assert!(!answer.contains("summary"));
    }

    #[test]
    fn a_broken_part_changes_nothing() {
        let parts = [
            Given {
                kind: "yaml",
                name: "web.yml",
                text: "image: \"nginx\n",
            },
            Given {
                kind: "yaml",
                name: "db.yml",
                text: "image: postgres\n",
            },
        ];
        let answer = put_back(SHOP, "services", &parts);
        has(&answer, r#"{"refused":{"message":""#);
        assert!(!answer.contains("summary"));
        has(&colours("image: \"nginx\n"), r#""broken":{"line":1"#);
    }

    #[test]
    fn folders_without_files_are_kept() {
        let text = "empty/: {}\na: 1\n";
        has(&look(text, "a.yml", ""), r#"{"kind":"folder","name":"empty""#);
        let parts = [
            Given {
                kind: "yaml",
                name: "a.yml",
                text: "2\n",
            },
            Given {
                kind: "folder",
                name: "empty",
                text: "",
            },
        ];
        has(&put_back(text, "", &parts), r#""text":"empty/: {}\na: 2\n""#);
    }

    #[test]
    fn a_template_says_why_it_has_no_traps() {
        let answer = look("a: 1\n{{ if x }}\nb: no\n{{ end }}\n", "a.yml", "");
        has(
            &answer,
            r#""remark":"Traps are not looked for in this template: line 2 "#,
        );
        has(
            &look("a: no # ymlio: ignore nonsense\n", "a.yml", ""),
            r#""remark":"line 1, "#,
        );
    }

    #[test]
    fn commands_can_be_pasted() {
        let command = |file, at: &str| command("split", file, &at.parse().unwrap(), &folder_for(&at.parse().unwrap()));
        assert_eq!(
            command("my file.yml", "a[0]"),
            "ymlio split 'my file.yml' --at 'a[0]' -o parts"
        );
        assert_eq!(command("-x.yml", "a.b"), "ymlio split ./-x.yml --at a.b -o b");
        assert_eq!(command("it's.yml", ""), r"ymlio split 'it'\''s.yml' -o parts");
        assert_eq!(folder_for(&r#""a.yml""#.parse().unwrap()), "parts");
    }

    #[test]
    fn nothing_unseen_is_hidden_from_people() {
        let answer = look("\"a\\u202Eb\": 1\nc: 2\n", "a.yml", "");
        assert!(!answer.contains('\u{202e}'), "{answer}");
    }
}
