//! Explains a broken file: the cause in plain words and a possible repair, which only `ymlio lint --repair` writes.

use crate::command_line::shell_word;
use crate::input::json_of;
use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;
use ymlio_core::compare::{Data, compare};
use ymlio_core::lint::{Rule, lint_all};
use ymlio_core::preview::{Preview, Side};
use ymlio_core::text::visible;
use ymlio_core::{
    Comment, Json, LARGEST_FOR_REPAIRS, Problem, Repair, Tree, first_ruby_action, is_yaml_name, parse_as,
    parse_only_json,
};

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Broken {
    /// Such as `web.yml:3: a colon is missing after "ports"`.
    pub(crate) message: String,
    /// Such as `web.yml:3`, or `line 3` for a text without a name.
    pub(crate) place: String,
    pub(crate) line: usize,
    pub(crate) rows: Vec<Row>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Row {
    Text(String),
    /// Where reading stopped, if the cause is in another line.
    Stop(String),
    Tip(String),
    /// A line of the file.
    Old(String),
    /// The same line after the repair.
    New(String),
}

const MOST_CHANGES: usize = 4;
/// Lines of one change.
const MOST_LINES: usize = 2;

/// `None` if the text is valid.
pub(crate) fn explain(name: &str, tree: &Tree) -> Option<Broken> {
    explain_as(name, tree, false)
}

/// The same after the best repair was written.
pub(crate) fn explain_written(name: &str, tree: &Tree) -> Option<Broken> {
    explain_as(name, tree, true)
}

/// A merge conflict has two sides, and a repair loses one of them.
pub(crate) fn is_conflict(tree: &Tree) -> bool {
    tree.problems().iter().any(|problem| problem.code == "merge-conflict")
}

/// The tree with the mistake that `lint` names. A `.json` file has to be JSON, also if YAML could read it.
pub(crate) fn as_lint_reads(text: &str, json: Json) -> Tree<'_> {
    let tree = parse_as(text, json);
    if tree.problems().is_empty() && json != Json::Lines && is_broken(text, json) {
        return parse_only_json(text);
    }
    tree
}

/// The same question as the rule `syntax`.
fn is_broken(text: &str, json: Json) -> bool {
    let findings = lint_all(text.as_bytes(), json, &[]).findings;
    findings.iter().any(|finding| finding.rule == Rule::Syntax)
}

/// The best repair, if it takes no side of a merge conflict and changes nothing else.
pub(crate) fn safe_repair(tree: &Tree, json: Json) -> Option<Repair> {
    let best = tree.repairs().into_iter().next()?;
    (!is_conflict(tree) && is_safe(tree, &best, json)).then_some(best)
}

/// True if the file can be read after this repair, and a `.json` file as JSON.
fn is_enough(tree: &Tree, repair: &Repair, json: Json) -> bool {
    let after = tree.read_again(&repair.text);
    let is_json = tree.is_json() || json.is_named();
    // lint lets {{ x }} pass in a .json file, also with YAML around it
    after.problems().is_empty() && !(is_json && (!after.is_json() || is_broken(&repair.text, json)))
}

/// True if the file can be read then, and in JSON no text goes, no text becomes a comment and no comment a text.
pub(crate) fn is_safe(tree: &Tree, repair: &Repair, json: Json) -> bool {
    if !is_enough(tree, repair, json) {
        return false;
    }
    let quotes = |text: &str| text.matches('"').count();
    let has_cause = |code: &str| repair.causes.iter().any(|cause| cause.code == code);
    // the rest of a .json file is more than the end of a command
    if json.is_named() && has_cause("text-around") && quotes(&repair.text) < quotes(tree.text()) {
        return false;
    }
    if !tree.is_json() {
        return true;
    }
    let after = tree.read_again(&repair.text);
    // a broken text is only read up to the mistake
    let mut comments = after.comments().map(|comment| after.raw(comment.span));
    let is_same = |comment: Comment| comments.next() == Some(tree.raw(comment.span));
    let mut lines = tree.text().lines().zip(repair.text.lines());
    // nobody can say if the missing quote belongs before or behind the //
    let has_comments = after.comments().next().is_some();
    let is_address = |line: &str| !has_comments && line.matches("//").count() == line.matches("://").count();
    let has_mark = |line: &str| line.contains("/*") || line.contains("//") && !is_address(line);
    let is_unclear = |(old, new): (&str, &str)| quotes(old) != quotes(new) && has_mark(new);
    tree.comments().all(is_same) && (has_cause("merge-conflict") || !lines.any(is_unclear))
}

fn explain_as(name: &str, tree: &Tree, is_written: bool) -> Option<Broken> {
    let mut broken = with_values(name, tree, is_written)?;
    let repairs = tree.repairs();
    let causes = repairs.iter().flat_map(|repair| &repair.causes);
    let causes = tree.problems().first().into_iter().chain(causes);
    let mut places: BTreeSet<(&str, usize)> = causes
        .filter_map(|cause| Some((tree.text(), cause.place?.line)))
        .collect();
    // what is left after the best repair is named too, with its line there
    if let Some(best) = repairs.first() {
        let left = tree.read_again(&best.text).unknown_aliases();
        places.extend(
            left.iter()
                .filter_map(|left| Some((best.text.as_str(), left.place?.line))),
        );
    }
    for (text, line) in places.into_iter().filter(|(text, line)| is_secret(text, *line)) {
        let secret = value_of(text, line);
        broken.message = without(&broken.message, secret);
        for row in &mut broken.rows {
            if let Row::Text(text) | Row::Stop(text) | Row::Tip(text) = row {
                *text = without(text, secret);
            }
        }
    }
    Some(broken)
}

/// True if this line, the one above it or a key around it is called like a password, as in `- name: DB_PASSWORD` above `value: x`.
fn is_secret(text: &str, line: usize) -> bool {
    const WORDS: [&str; 9] = [
        "password",
        "passwd",
        "passphrase",
        "secret",
        "token",
        "credential",
        "apikey",
        "api_key",
        "private",
    ];
    let has_word = |line: &str| {
        let line = line.to_lowercase().replace('-', "_");
        WORDS.iter().any(|word| line.contains(word))
    };
    let column = |line: &str| line.len() - line.trim_start().len();
    let mut above = text.lines().take(line).collect::<Vec<_>>().into_iter().rev();
    let Some(own) = above.next() else { return false };
    let mut above = above.filter(|line| !line.trim().is_empty()).peekable();
    if has_word(own) || above.peek().is_some_and(|line| has_word(line)) {
        return true;
    }
    let mut start = column(own);
    above.any(|line| {
        let is_around = column(line) < start;
        start = start.min(column(line));
        is_around && has_word(line)
    })
}

/// What stands behind the key of a line.
fn value_of(text: &str, line: usize) -> &str {
    let line = text.lines().nth(line.saturating_sub(1)).unwrap_or_default();
    let value = line.split_once([':', '=']).or_else(|| line.trim().split_once(' '));
    value
        .map_or(line, |(_, value)| value)
        .trim_matches([' ', '\t', '"', '\''])
}

/// A message without a value, also if it shows only the start of it.
fn without(message: &str, secret: &str) -> String {
    const SHORTEST: usize = 4;
    let ends = secret.char_indices().map(|(at, sign)| at + sign.len_utf8());
    let starts = ends.filter_map(|end| secret.get(..end));
    let mut long = starts.filter(|start| *start == secret || start.chars().count() >= SHORTEST);
    // a longer start is only there if the shorter one is
    let mut shown = long.next().filter(|start| message.contains(*start));
    if shown.is_some() {
        shown = long.take_while(|start| message.contains(*start)).last().or(shown);
    }
    shown.map_or(message.to_string(), |shown| message.replace(shown, "..."))
}

fn with_values(name: &str, tree: &Tree, is_written: bool) -> Option<Broken> {
    let problem = tree.problems().first()?;
    if let Some(words) = tree.looks_like() {
        let what = format!("this is not YAML, it looks like {words}");
        return Some(broken(name, problem, &what, Vec::new()));
    }
    if tree.needs_to_run() {
        return Some(template(name, tree, problem));
    }
    let repairs = tree.repairs();
    let Some((best, others)) = repairs.split_first() else {
        return Some(without_repair(name, tree, problem));
    };
    let named = json_of(name);
    let json = if named.is_named() { named } else { tree.json() };
    let first = best.causes.first().unwrap_or(problem);
    let mut rows = Vec::new();
    let word = if is_written { "repair" } else { "possible repair" };
    if best.causes.len() == 1 {
        rows.push(text(format!("{word}: {}", first.hint)));
    } else {
        rows.push(text(format!("{word} of {} mistakes:", best.causes.len())));
        rows.extend(
            best.causes
                .iter()
                .map(|cause| text(format!("{}: {}", sentence(cause), cause.hint))),
        );
    }
    show_changes(&mut rows, tree.text(), best);
    rows.push(text(""));
    let end = if is_written {
        "A repair is a guess, so look at it.".into()
    } else {
        nothing_written(name, tree, best, json)
    };
    rows.push(text(match tree.read_again(&best.text).unknown_aliases().first() {
        _ if !is_enough(tree, best, json) => format!("After this change the file still has a mistake. {end}"),
        None => format!("With this change the file can be read. {end}"),
        Some(next) => format!("After this change one thing is left: {}. {end}", sentence(next)),
    }));
    let line = |problem: &Problem| problem.place.map_or(1, |place| place.line);
    if best.causes.iter().all(|cause| line(cause) != line(problem)) {
        let stop = format!("Reading stopped at line {}: {}.", line(problem), problem.message);
        rows.push(Row::Stop(visible(&stop).into_owned()));
    }
    let mut known = vec![advice(best)];
    for other in others {
        let advice = advice(other);
        if known.contains(&advice) || says_the_same(tree, &other.text, &best.text) {
            continue;
        }
        // the cause is already there, so only what to do is new
        let sentences = |repair: &Repair| repair.causes.iter().map(sentence).collect::<Vec<_>>();
        rows.push(text(
            if sentences(other) == sentences(best) && other.causes.len() == 1 {
                let hint = other
                    .causes
                    .first()
                    .map(|cause| cause.hint.as_str())
                    .unwrap_or_default();
                format!("Another possible repair: {hint}")
            } else {
                format!("Another possible repair, {advice}")
            },
        ));
        known.push(advice);
    }
    if first.code == "merge-conflict" && is_yaml_name(name) {
        let command = format!("ymlio merge --install && git checkout -m {}", shell_word(name));
        rows.push(Row::Tip(format!(
            "if you have repaired nothing in it yet, this can take both changes: {command}"
        )));
    }
    Some(broken(name, first, &first.message, rows))
}

/// With the command that writes the repair, if the text is a file.
fn nothing_written(name: &str, tree: &Tree, best: &Repair, json: Json) -> String {
    let is_file = !name.starts_with('-') && Path::new(name).is_file();
    if !is_file || is_conflict(tree) || !is_safe(tree, best, json) {
        return "Nothing was written.".into();
    }
    format!(
        "Nothing was written, ymlio lint {} --repair writes it.",
        shell_word(name)
    )
}

fn says_the_same(tree: &Tree, one: &str, two: &str) -> bool {
    let (one, two) = (tree.read_again(one), tree.read_again(two));
    match (Data::read(&one), Data::read(&two)) {
        (Ok(one), Ok(two)) => compare(&one, &two).differences.is_empty(),
        _ => false,
    }
}

fn advice(repair: &Repair) -> String {
    let causes = repair.causes.iter();
    let causes: Vec<String> = causes
        .map(|cause| format!("{}: {}", sentence(cause), cause.hint))
        .collect();
    causes.join(", then ")
}

fn broken(name: &str, problem: &Problem, what: &str, rows: Vec<Row>) -> Broken {
    let line = problem.place.map_or(1, |place| place.line);
    let place = if name.is_empty() {
        format!("line {line}")
    } else {
        visible(&format!("{name}:{line}")).into_owned()
    };
    let message = format!("{place}: {}", visible(what));
    Broken {
        message,
        place,
        line,
        rows,
    }
}

/// No repair is shown, because it could break what the template produces.
fn template(name: &str, tree: &Tree, problem: &Problem) -> Broken {
    if first_ruby_action(tree.text()).is_some() {
        let what = "this template with <% %> is not YAML before it has run";
        return broken(name, problem, what, Vec::new());
    }
    let what = format!("this template cannot be read: {}", problem.message);
    let sentence = "Its text is perhaps only right after the template has run, so no repair is shown.";
    broken(name, problem, &what, vec![text(sentence)])
}

pub(crate) fn not_valid(tree: &Tree) -> &'static str {
    match tree.json() {
        Json::Json5 if tree.is_json() => "this JSON5 cannot be read",
        _ if tree.is_json() => "this is not valid JSON",
        _ => "this is not valid YAML",
    }
}

fn without_repair(name: &str, tree: &Tree, problem: &Problem) -> Broken {
    let what = not_valid(tree);
    let mut rows = Vec::new();
    if !problem.hint.is_empty() {
        rows.push(Row::Tip(visible(&problem.hint).into_owned()));
    }
    if tree.text().len() > LARGEST_FOR_REPAIRS {
        let size = LARGEST_FOR_REPAIRS >> 20;
        rows.push(text(format!(
            "No repair was looked for, because the file is larger than {size} MB."
        )));
    }
    let what = if name.is_empty() {
        problem.message.clone()
    } else {
        format!("{what}: {}", problem.message)
    };
    broken(name, problem, &what, rows)
}

fn text(line: impl AsRef<str>) -> Row {
    Row::Text(visible(line.as_ref()).into_owned())
}

fn sentence(cause: &Problem) -> String {
    match cause.place {
        Some(place) => format!("line {}, {}", place.line, cause.message),
        None => cause.message.clone(),
    }
}

fn show_changes(rows: &mut Vec<Row>, old: &str, repair: &Repair) {
    let preview = Preview::new(old, &repair.text, 0);
    let width = old.lines().count().to_string().len();
    for hunk in preview.hunks.iter().take(MOST_CHANGES) {
        let mut lines = hunk.old.start + 1..=hunk.old.end.max(hunk.old.start + 1);
        if let Some(line) = lines.find(|line| is_secret(old, *line)) {
            rows.push(text(format!(
                "line {line} is not shown, because it could be a password"
            )));
            continue;
        }
        for side in [Side::Old, Side::New] {
            for row in hunk.rows.iter().filter(|row| row.side == side).take(MOST_LINES) {
                let number = row.old_line.or(row.new_line).unwrap_or_default();
                let shown = format!(
                    "{number:width$} | {}",
                    shown_line(row.pieces.iter().map(|piece| (piece.text, piece.is_changed)))
                );
                match side {
                    Side::Old => rows.push(Row::Old(shown)),
                    // the repair takes this line out
                    _ if row.pieces.iter().all(|piece| piece.text.trim().is_empty()) => {}
                    _ => rows.push(Row::New(shown)),
                }
            }
        }
        let hidden = hunk.old.len().max(hunk.new.len()).saturating_sub(MOST_LINES);
        if hidden > 0 {
            rows.push(text(format!("and {hidden} more below in the same way")));
        }
    }
    let hidden = preview.hunks.len().saturating_sub(MOST_CHANGES);
    if hidden > 0 {
        rows.push(text(format!("and {hidden} more places in the file")));
    }
}

/// A line, or the part around the change if it is too long for the screen.
fn shown_line<'text>(pieces: impl Iterator<Item = (&'text str, bool)>) -> String {
    const LONGEST: usize = 100;
    const BEFORE: usize = 40;
    let pieces: Vec<(&str, bool)> = pieces.collect();
    let whole: String = pieces.iter().map(|(text, _)| *text).collect();
    let length = whole.chars().count();
    if length <= LONGEST {
        return visible(&whole).into_owned();
    }
    let unchanged = pieces.iter().take_while(|(_, is_changed)| !is_changed);
    let change = unchanged.map(|(text, _)| text.chars().count()).sum::<usize>();
    let start = change.saturating_sub(BEFORE).min(length - LONGEST);
    let part: String = whole.chars().skip(start).take(LONGEST).collect();
    let (before, behind) = (
        if start > 0 { "\u{2026}" } else { "" },
        if start + LONGEST < length { "\u{2026}" } else { "" },
    );
    format!("{before}{}{behind}", visible(&part))
}

impl fmt::Display for Row {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Row::Text(text) if text.is_empty() => Ok(()),
            Row::Text(text) | Row::Stop(text) => write!(formatter, "  {text}"),
            Row::Tip(tip) => write!(formatter, "  tip: {tip}"),
            Row::Old(line) => write!(formatter, "  - {line}"),
            Row::New(line) => write!(formatter, "  + {line}"),
        }
    }
}

impl fmt::Display for Broken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)?;
        if !self.rows.is_empty() {
            formatter.write_str("\n")?;
        }
        self.rows.iter().try_for_each(|row| write!(formatter, "\n{row}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ymlio_core::parse;

    fn said(text: &str) -> String {
        explain("web.yml", &parse(text)).unwrap().to_string()
    }

    #[test]
    fn the_cause_comes_first_and_the_repair_is_only_possible() {
        let text = "steps:\n  - task: Publish\n    inputs:\n      path: \"webpart.sppkg\n      name: Apps\n  - task: \"Scripts\"\n";
        assert_eq!(
            said(text),
            "web.yml:4: the quote \" that opens here is never closed\n\
             \n  possible repair: write \" at the end of the value\
             \n  - 4 |       path: \"webpart.sppkg\
             \n  + 4 |       path: \"webpart.sppkg\"\
             \n\
             \n  With this change the file can be read. Nothing was written."
        );
    }

    #[test]
    fn several_mistakes_and_other_repairs_are_listed() {
        let two = said("a: \"x\nb: 1\nc: - 80\n");
        assert!(
            two.contains("possible repair of 2 mistakes:\n  line 1, the quote"),
            "{two}"
        );
        assert!(
            two.contains("\n  line 3, a list cannot start on the line of its key: start the list"),
            "{two}"
        );
        let space = said("web:\n  image: nginx\n   port: 80\n  name: web\n");
        assert!(
            space.starts_with("web.yml:3: this line has 1 space too many at the start\n"),
            "{space}"
        );
    }

    #[test]
    fn a_line_that_goes_is_not_shown_as_a_new_one() {
        let said = said("web:\n  image: nginx\n  ...\n  port: 80\n");
        assert!(said.contains("  - 3 |   ...\n\n"), "{said}");
    }

    #[test]
    fn a_line_that_could_be_a_password_is_not_shown() {
        for text in [
            "a: 1\npassword: \"hunter2\nb: 1\n",
            "a: 1\npassword hunter2\nb: 1\n",
            "a: 1\npassword: @hunter2\nb: 1\n",
            "a: 1\npassword: x: hunter2\nb: 1\n",
            "- name: API_KEY\n  value: %hunter2\n",
            "a: - 1\nb: 1\npassword: *hunter2\ntoken: @hunter2\n",
            "a_token: - x\nb: 1\nc: 1\nd: 1\npassword: *hunter2\n",
            "tokens:\n  a: 1\n  b: @hunter2\n",
            "stringData:\n  db-password: 'hunter2\nb: 1\n",
            "password hunter2 hunter2 hunter2 hunter2 hunter2\nb: 1\n",
        ] {
            let said = said(text);
            assert!(!said.contains("hunt"), "{said}");
            assert!(said.contains("is not shown, because it could be a password"), "{said}");
        }
        let other = said("password: x\na: 1\nb: @hunter2\n");
        assert!(other.contains("+ 3 | b: \"@hunter2\""), "{other}");
    }

    #[test]
    fn many_lines_and_places_are_cut() {
        let keys: String = (0..10).map(|number| format!("  key-{number}: 1\n")).collect();
        let text = format!("version: 1\n{keys}");
        let cut = said(&text);
        assert!(cut.contains("  and 8 more below in the same way"), "{cut}");
        let long = format!("a: {}: {}\n", "x".repeat(300), "y".repeat(300));
        assert!(said(&long).lines().all(|line| line.chars().count() < 120));
    }

    #[test]
    fn without_a_repair_the_parser_has_the_word() {
        let said = said("a: [{]}\n  b: ?x\n c\n- d: ]\n");
        assert!(said.starts_with("web.yml:1: this is not valid YAML: "), "{said}");
        assert!(
            said.contains("\n  tip: ") && !said.contains("possible repair"),
            "{said}"
        );
        let template = "{{ if x }}\na: [{]}\n  b: ?x\n c\n- d: ]\n{{ end }}\n";
        let broken = explain("web.yml", &parse(template)).unwrap();
        assert!(broken.message.contains("this template cannot be read: "), "{broken}");
    }

    #[test]
    fn the_same_sentence_is_said_once() {
        let said = said("a:\n\tb: 1\n\tc: 2\n");
        assert_eq!(said.matches("a tab is used").count(), 1, "{said}");
        assert!(!said.contains("Another possible repair"), "{said}");
    }

    #[test]
    fn a_foreign_text_gets_one_sentence() {
        let said = said("import yaml\nx = {'a': 1}\nprint(x[\n");
        assert!(said.ends_with("this is not YAML, it looks like program code"), "{said}");
        assert_eq!(said.lines().count(), 1);
    }

    #[test]
    fn a_text_without_a_name_starts_with_its_line() {
        let broken = explain("", &parse("a: [\n")).unwrap();
        assert!(broken.message.starts_with("line 1: "), "{broken}");
    }

    #[test]
    fn a_huge_file_says_that_nobody_looked_for_a_repair() {
        let text = format!("a: \"x\nb: 1\n# {}\n", "x".repeat(LARGEST_FOR_REPAIRS));
        let broken = explain("web.yml", &parse(&text)).unwrap();
        let last = broken.rows.last().unwrap().to_string();
        assert_eq!(
            last,
            "  No repair was looked for, because the file is larger than 8 MB."
        );
    }

    #[test]
    fn nothing_from_a_file_reaches_the_terminal_as_it_is() {
        let broken = explain("a\u{1b}[31m.yml", &parse("a: \"\u{1b}[31mred\nb: 1\n")).unwrap();
        assert!(!broken.to_string().contains('\u{1b}'), "{broken}");
    }

    #[test]
    fn a_valid_file_needs_no_explanation() {
        assert_eq!(explain("web.yml", &parse("a: 1\n")), None);
    }
}
