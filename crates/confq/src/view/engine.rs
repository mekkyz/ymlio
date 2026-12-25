//! The thread that reads and changes the text. A change of a long file takes a moment, and typing must not wait for it.

use super::outline::{Holds, Outline};
use confq_core::lint::{Finding, Rule, check, lint_as};
use confq_core::program::PROGRAM;
use confq_core::why::{Why, why};
use confq_core::{
    Changed, Editor, Json, Note, PartFormat, Path, Plan, Problem, ReadAs, Repair, Result, SetOptions, SplitBy,
    SplitOptions, Step, Tree, parse_as,
};
use std::collections::VecDeque;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Action {
    Set {
        value: String,
        read_as: ReadAs,
        /// The key is new and looks like a typo, so a command needs --create.
        is_odd_key: bool,
    },
    Delete,
    /// One of several documents with its comments.
    DeleteDocument,
    Edit {
        before: String,
        after: String,
    },
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Change {
    pub(super) document: usize,
    pub(super) path: Path,
    pub(super) action: Action,
}

impl Change {
    pub(super) fn make(&self, editor: &mut Editor) -> Result<()> {
        let Change { document, path, action } = self;
        match action {
            Action::Set { value, read_as, .. } => {
                let options = SetOptions {
                    read_as: *read_as,
                    creates_path: false,
                };
                editor.set(*document, path, value, options)?
            }
            Action::Delete => editor.delete(*document, path)?,
            Action::DeleteDocument => editor.delete_document(*document)?,
            Action::Edit { after, .. } => editor.replace(*document, path, after)?,
        };
        Ok(())
    }
}

/// What the lines will look like with the value that is typed right now.
#[derive(Clone, Debug)]
pub(super) struct Draft {
    /// The first line that changes, the first one of the file is 0.
    pub(super) first: usize,
    pub(super) old_lines: usize,
    pub(super) new_lines: Vec<String>,
    /// What is new in them: from a place in the first line to a place in the last one.
    pub(super) start: usize,
    pub(super) end: usize,
    /// What the value is now, in words.
    pub(super) words: String,
    /// Not all programs read the value in the same way.
    pub(super) is_trap: bool,
    pub(super) is_same: bool,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct SplitWish {
    /// The parts of a JSON file are .json files, which can hold its comments.
    pub(super) is_json: bool,
    pub(super) by_document: bool,
    pub(super) at: Option<Path>,
    pub(super) names: Option<String>,
}

pub(super) enum Question {
    /// Takes this text from now on.
    Read(String),
    Change(Change),
    /// The number comes back with the answer, so that an old answer is not taken for a new one.
    Draft(u64, Change),
    /// The new text of the part at a place, `None` for the whole text.
    Check(u64, String, Option<(usize, Path)>),
    EditText(usize, Path),
    /// The text of a map without the entry that has its key at this place. The answer is an `EditText`.
    WithoutDouble(usize, Path, Range<usize>),
    Split(SplitWish),
    Why(u64, usize, Path),
    /// Makes these changes to a text and says if the result is the text of today.
    Repeat(String, Vec<Change>),
}

#[derive(Debug)]
pub(super) struct Reading {
    pub(super) outline: Outline,
    pub(super) notes: Vec<Note>,
    pub(super) changes: Vec<confq_core::Change>,
}

pub(super) enum Answer {
    Read(Result<Box<Reading>>),
    /// All traps, and the places of the keys that are there twice.
    Traps(Vec<Finding>, Vec<usize>),
    /// What the text looks like if it is not YAML, and its possible repairs.
    Repairs(Option<&'static str>, Vec<Repair>),
    Draft(u64, Result<Draft>),
    Check(u64, Box<Outline>),
    EditText(Result<String>),
    Split(Result<Box<Plan>>),
    Why(u64, Result<Box<Why>>),
    Repeat(bool),
}

pub(super) struct Engine {
    questions: Sender<Question>,
    answers: Receiver<Answer>,
}

impl Engine {
    /// The first answer is the outline of the text.
    pub(super) fn start(text: String, json: Json) -> Engine {
        let (questions, open) = channel();
        let (ready, answers) = channel();
        std::thread::spawn(move || work(text, json, &open, &ready));
        Engine { questions, answers }
    }

    pub(super) fn ask(&self, question: Question) {
        // without the thread there is no answer, and the one who waits for it finds out
        let _ = self.questions.send(question);
    }

    pub(super) fn answer(&self) -> Option<Answer> {
        self.answers.try_recv().ok()
    }

    pub(super) fn wait(&self) -> Result<Answer> {
        self.answers.recv().map_err(|_| mistake())
    }
}

fn mistake() -> Problem {
    Problem::new(
        "mistake",
        format!("this did not work because of a mistake in {PROGRAM}"),
        "nothing was written, please report it",
    )
}

/// A panic must not take the whole program down.
fn careful<Value>(work: impl FnOnce() -> Result<Value>) -> Result<Value> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| Err(mistake()))
}

enum Next {
    Text(String, Vec<Note>, Vec<confq_core::Change>),
    End,
}

fn work(first: String, json: Json, questions: &Receiver<Question>, answers: &Sender<Answer>) {
    let mut text = first;
    let (mut notes, mut changes) = (Vec::new(), Vec::new());
    let mut open = VecDeque::new();
    loop {
        let tree = parse_as(&text, json);
        let outline = careful(|| Ok(Outline::new(&tree)));
        let reading = outline.map(|outline| {
            Box::new(Reading {
                outline,
                notes: std::mem::take(&mut notes),
                changes: std::mem::take(&mut changes),
            })
        });
        if answers.send(Answer::Read(reading)).is_err() {
            return;
        }
        match serve(&tree, &mut open, questions, answers) {
            Next::Text(new, new_notes, new_changes) => (text, notes, changes) = (new, new_notes, new_changes),
            Next::End => return,
        }
    }
}

fn serve(tree: &Tree, open: &mut VecDeque<Question>, questions: &Receiver<Question>, answers: &Sender<Answer>) -> Next {
    let (mut has_traps, mut has_repairs) = (false, tree.problems().is_empty());
    loop {
        loop {
            match questions.try_recv() {
                Ok(question) => open.push_back(question),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return Next::End,
            }
        }
        let Some(question) = open.pop_front() else {
            if !std::mem::replace(&mut has_traps, true) {
                let traps = careful(|| Ok((find_traps(tree), starts_of_double_keys(tree))));
                let (traps, double_keys) = traps.unwrap_or_default();
                if answers.send(Answer::Traps(traps, double_keys)).is_err() {
                    return Next::End;
                }
            } else if !std::mem::replace(&mut has_repairs, true) {
                let repairs = careful(|| Ok((tree.looks_like(), tree.repairs())));
                let (words, repairs) = repairs.unwrap_or_default();
                if answers.send(Answer::Repairs(words, repairs)).is_err() {
                    return Next::End;
                }
            } else if let Ok(question) = questions.recv() {
                open.push_back(question);
            } else {
                return Next::End;
            }
            continue;
        };
        let answer = match question {
            Question::Read(text) => return Next::Text(text, Vec::new(), Vec::new()),
            Question::Change(change) => match careful(|| make(tree, &change)) {
                Ok(changed) => return Next::Text(changed.text, changed.notes, changed.changes),
                Err(problem) => Answer::Read(Err(problem)),
            },
            // only the newest one counts
            Question::Draft(..) if open.iter().any(|other| matches!(other, Question::Draft(..))) => continue,
            Question::Check(..) if open.iter().any(|other| matches!(other, Question::Check(..))) => continue,
            Question::Why(..) if open.iter().any(|other| matches!(other, Question::Why(..))) => continue,
            Question::Draft(number, change) => Answer::Draft(number, careful(|| draft(tree, &change))),
            Question::Check(number, text, place) => {
                let outline = careful(|| Ok(Outline::new(&tree.read_again(&text))));
                let mut outline = outline.unwrap_or_default();
                // YAML is read there too, but not everything that looks like it
                if let Some((document, path)) = place.filter(|_| tree.is_json() && outline.problem.is_none()) {
                    outline.problem = careful(|| {
                        let mut editor = Editor::new(tree)?;
                        editor.replace(document, &path, &text).map(drop)
                    })
                    .err();
                }
                Answer::Check(number, Box::new(outline))
            }
            Question::EditText(document, path) => Answer::EditText(careful(|| valid(tree)?.edit_text(document, &path))),
            Question::WithoutDouble(document, around, key) => {
                Answer::EditText(careful(|| without_double(tree, document, &around, key)))
            }
            Question::Split(wish) => Answer::Split(careful(|| split(tree, &wish)).map(Box::new)),
            Question::Why(number, document, path) => {
                Answer::Why(number, careful(|| why(tree, document, &path)).map(Box::new))
            }
            Question::Repeat(text, changes) => Answer::Repeat(
                careful(|| repeat(&tree.read_again(&text), &changes)).is_ok_and(|text| text == tree.text()),
            ),
        };
        if answers.send(answer).is_err() {
            return Next::End;
        }
    }
}

fn valid<'tree, 'text>(tree: &'tree Tree<'text>) -> Result<&'tree Tree<'text>> {
    match tree.problems().first() {
        Some(problem) => Err(problem.clone()),
        None => Ok(tree),
    }
}

/// The traps that `confq lint` finds too, so a comment in the file can allow them here as well.
fn find_traps(tree: &Tree) -> Vec<Finding> {
    let report = lint_as(tree.text().as_bytes(), tree.json(), &[]);
    report.map(|report| report.findings).unwrap_or_else(|_| check(tree))
}

/// Where both of two equal keys start. In a template they can be the two sides of an if, so nothing is wrong there.
pub(super) fn starts_of_double_keys(tree: &Tree) -> Vec<usize> {
    if tree.is_template() {
        return Vec::new();
    }
    // below a mistake, two maps can look like one
    let sure = tree.problems().first().map_or(tree.text().len(), |problem| {
        problem.place.map_or(0, |place| place.offset)
    });
    let start = |key| tree.node(key).span.range().start;
    let double = tree
        .double_keys()
        .into_iter()
        .filter(|double| start(double.second) < sure);
    double
        .flat_map(|double| [start(double.first), start(double.second)])
        .collect()
}

/// With the proof and the second opinion.
fn make(tree: &Tree, change: &Change) -> Result<Changed> {
    let mut editor = Editor::new(tree)?;
    change.make(&mut editor)?;
    editor.finish()
}

/// No path can name one of two equal keys, so this one gets another name first.
fn without_double(tree: &Tree, document: usize, around: &Path, key: Range<usize>) -> Result<String> {
    let mut names = (0_u64..).map(|number| format!("x{number}"));
    let name = names.find(|name| !tree.text().contains(name)).unwrap_or_default();
    let mut renamed = tree.text().to_string();
    renamed.replace_range(key, &format!("\"{name}\""));
    let renamed = tree.read_again(&renamed);
    let mut editor = Editor::new(&renamed)?;
    editor.delete(document, &around.join(Step::Key(name)))?;
    let text = editor.text();
    let after = tree.read_again(text).edit_text(document, around)?;
    let mut editor = Editor::new(tree)?;
    editor.replace(document, around, &after)?;
    if editor.text() != text {
        return Err(Problem::new("double-key", "something else would change too", ""));
    }
    Ok(after)
}

fn repeat(tree: &Tree, changes: &[Change]) -> Result<String> {
    let mut editor = Editor::new(tree)?;
    for change in changes {
        change.make(&mut editor)?;
    }
    Ok(editor.text().to_string())
}

fn split(tree: &Tree, wish: &SplitWish) -> Result<Plan> {
    tree.check_single_value()?;
    tree.plan_split(&SplitOptions {
        format: if wish.is_json {
            PartFormat::Json
        } else {
            PartFormat::Yaml
        },
        by: if wish.by_document {
            SplitBy::Document
        } else {
            SplitBy::Key
        },
        at: wish.at.as_ref(),
        name_pattern: wish.names.as_deref(),
        ..SplitOptions::default()
    })
}

/// Without the second parser, which only checks the change that is made in the end.
fn draft(tree: &Tree, change: &Change) -> Result<Draft> {
    let mut editor = Editor::new(tree)?;
    change.make(&mut editor)?;
    let (old, new) = (tree.text(), editor.text());
    let Description { words, is_trap, value } = describe(&tree.read_again(new), change);
    let (mut start, mut end) = different(old, new);
    if let Some(value) = value.as_ref().filter(|_| old == new) {
        (start, end) = (value.start, value.start);
    }
    let old_end = old.len() - (new.len() - end);
    let is_at_line_start = |text: &str, at: usize| at == 0 || text.as_bytes().get(at - 1) == Some(&b'\n');
    let line_start = old
        .get(..start)
        .map_or(0, |before| before.rfind('\n').map_or(0, |at| at + 1));
    // a new line starts like the one below it, so it looks as if only its rest were new
    let same_start = new.get(line_start..start).unwrap_or_default();
    let is_moved = start == old_end && new.get(start..end).is_some_and(|piece| piece.ends_with(same_start));
    if is_moved && is_at_line_start(new, end - same_start.len()) {
        (start, end) = (line_start, end - same_start.len());
    }
    let old_end = old.len() - (new.len() - end);
    // whole new lines leave the one below them as it is
    let adds_lines = start == line_start && is_at_line_start(new, end) && is_at_line_start(old, old_end) && end > start;
    let line_end = |text: &str, at: usize| {
        let rest = text.get(at..).unwrap_or_default();
        at + rest.find('\n').unwrap_or(rest.len())
    };
    let (old_last, new_last) = if adds_lines {
        (old_end, end - 1)
    } else {
        (line_end(old, old_end), line_end(new, end))
    };
    let old_piece = old.get(line_start..old_last).unwrap_or_default();
    let new_piece = new.get(line_start..new_last.max(line_start)).unwrap_or_default();
    let last_line_start = new
        .get(..end.min(new_last))
        .and_then(|before| before.rfind('\n'))
        .map_or(0, |at| at + 1);
    let (mut start, mut end) = (
        start - line_start,
        end.min(new_last).saturating_sub(last_line_start.max(line_start)),
    );
    // the whole new value is marked, and not only the letters that are different
    if let Some(value) = value.filter(|value| !adds_lines && value.start >= line_start && value.end <= new_last)
        && last_line_start <= line_start
    {
        (start, end) = (value.start - line_start, value.end - line_start);
    }
    Ok(Draft {
        first: old.get(..line_start).unwrap_or_default().matches('\n').count(),
        old_lines: if adds_lines {
            old_piece.matches('\n').count()
        } else {
            old_piece.matches('\n').count() + 1
        },
        new_lines: new_piece
            .split('\n')
            .map(|line| line.trim_end_matches('\r').to_string())
            .collect(),
        start,
        end,
        words,
        is_trap,
        is_same: old == new,
    })
}

/// The piece of the new text that is different from the old one.
pub(super) fn different(old: &str, new: &str) -> (usize, usize) {
    let same = old.bytes().zip(new.bytes()).take_while(|(one, two)| one == two).count();
    let start = (0..=same)
        .rev()
        .find(|at| old.is_char_boundary(*at) && new.is_char_boundary(*at))
        .unwrap_or(0);
    let most = old.len().min(new.len()) - start;
    let pairs = old.bytes().rev().zip(new.bytes().rev());
    let same = pairs.take(most).take_while(|(one, two)| one == two).count();
    let behind = (0..=same).rev().find(|count| new.is_char_boundary(new.len() - count));
    (start, new.len() - behind.unwrap_or(0))
}

#[derive(Default)]
struct Description {
    words: String,
    is_trap: bool,
    value: Option<Range<usize>>,
}

fn describe(tree: &Tree, change: &Change) -> Description {
    let is_new_item = change.path.steps().last() == Some(&Step::NewItem);
    let found = if is_new_item {
        let around = change.path.split_last().map(|(around, _)| around).unwrap_or_default();
        let list = tree.find(change.document, &around).ok().map(|found| found.value);
        list.and_then(|list| tree.children(list).last())
    } else {
        tree.find(change.document, &change.path).ok().map(|found| found.value)
    };
    let Some(value) = found else {
        return Description::default();
    };
    let place = tree.node(value).outer().range();
    let description = |words: &str, is_trap| Description {
        words: words.into(),
        is_trap,
        value: Some(place.clone()),
    };
    // the value alone with its key says the same as the whole text, and that does not take long
    let key = change
        .path
        .steps()
        .iter()
        .rev()
        .find_map(Step::as_key)
        .unwrap_or_default();
    let (key, raw) = (confq_core::json::string(key), tree.raw(tree.node(value).outer()));
    let (alone, json) = if tree.is_json() {
        (format!("{{{key}: {raw}}}"), Json::Expected)
    } else {
        (format!("{key}: {raw}\n"), Json::Never)
    };
    let tree = parse_as(&alone, json);
    if let Some(trap) = check(&tree).first() {
        return description(&trap.message, trap.rule != Rule::UnknownAlias);
    }
    let outline = Outline::new(&tree);
    let entry = outline.entry(1);
    let words = match entry.holds {
        _ if entry.is_quoted && !entry.text.contains('\n') => "a text in quotes",
        Holds::Text => "a text",
        Holds::Number => "a number",
        Holds::Date => "a date",
        _ => &outline.describe(1),
    };
    description(words, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use confq_core::parse;

    fn change(path: &str, value: &str) -> Change {
        Change {
            document: 0,
            path: path.parse().unwrap(),
            action: Action::Set {
                value: value.into(),
                read_as: ReadAs::LikeBefore,
                is_odd_key: false,
            },
        }
    }

    fn draft_of(text: &str, path: &str, value: &str) -> Draft {
        draft(&parse(text), &change(path, value)).unwrap()
    }

    /// The lines of a text with a draft put into them.
    fn with_draft(text: &str, draft: &Draft) -> Vec<String> {
        let mut lines: Vec<String> = text.lines().map(String::from).collect();
        lines.splice(draft.first..draft.first + draft.old_lines, draft.new_lines.clone());
        lines
    }

    #[test]
    fn a_draft_shows_the_lines_that_come() {
        let text = "a:\n  b: \"3.9\" # c\n  d: [1, 2]\ne: 1\n";
        for (path, value) in [
            ("a.b", "3.10"),
            ("a.d", "5"),
            ("a.d[+]", "5"),
            ("a.new", "x"),
            ("z", "{a: 1}"),
            ("e", "[1, 2]"),
            ("a.b", "ä"),
            ("a.d", "[1,\n  2]"),
        ] {
            let draft = draft_of(text, path, value);
            let tree = parse(text);
            let mut editor = Editor::new(&tree).unwrap();
            change(path, value).make(&mut editor).unwrap();
            assert_eq!(
                with_draft(text, &draft),
                editor.text().lines().collect::<Vec<_>>(),
                "{path}"
            );
        }
        let draft = draft_of(text, "a.b", "3.10");
        assert_eq!(
            (draft.first, draft.old_lines, draft.new_lines.as_slice()),
            (1, 1, ["  b: \"3.10\" # c".to_string()].as_slice())
        );
        assert_eq!(draft.new_lines[0].get(draft.start..draft.end), Some("\"3.10\""));
        let draft = draft_of("a:\n  - x: 1\nb: 2\n", "a[+]", "y");
        assert_eq!(
            (draft.first, draft.old_lines, draft.new_lines.as_slice()),
            (2, 0, ["  - y".to_string()].as_slice())
        );
        let draft = draft_of("a:\n    - 1\n  # c\nb: 2\n", "a[+]", "y");
        assert_eq!(
            (draft.old_lines, draft.new_lines.as_slice()),
            (0, ["    - y".to_string()].as_slice())
        );
    }

    #[test]
    fn a_draft_says_what_the_value_is() {
        for (path, value, words, is_trap) in [
            ("text", "no", "a text in quotes", false),
            ("number", "8", "a number", false),
            ("number", "true", "true or false", false),
            (
                "number",
                "no",
                "Programs with YAML 1.1 read no as false, others read it as text.",
                true,
            ),
            ("number", "~", "empty", false),
            ("number", "[1, 2]", "list, 2 items", false),
            ("list[+]", "x", "a text", false),
            ("new", "2026-12-20", "a date", false),
        ] {
            let draft = draft_of("text: x\nnumber: 1\nlist: [1]\n", path, value);
            assert_eq!(
                (draft.words.as_str(), draft.is_trap),
                (words, is_trap),
                "{path} {value}"
            );
        }
    }

    #[test]
    fn the_thread_reads_changes_and_looks_for_traps() {
        let engine = Engine::start("a: no\nb: 1\n".into(), Json::Never);
        let Answer::Read(Ok(reading)) = engine.wait().unwrap() else {
            panic!("the outline comes first")
        };
        assert_eq!(reading.outline.entries.len(), 3);
        let Answer::Traps(traps, _) = engine.wait().unwrap() else {
            panic!("then the traps")
        };
        assert_eq!(traps.len(), 1);
        engine.ask(Question::Change(change("b", "2")));
        let Answer::Read(Ok(reading)) = engine.wait().unwrap() else {
            panic!("a change gives a new outline")
        };
        assert_eq!(reading.outline.text, "a: no\nb: 2\n");
        engine.ask(Question::Change(change("c.d", "2")));
        let answers = [engine.wait().unwrap(), engine.wait().unwrap()];
        assert!(
            answers
                .iter()
                .any(|answer| matches!(answer, Answer::Read(Err(problem)) if problem.code == "missing-steps"))
        );
    }

    #[test]
    fn only_the_newest_draft_is_worked_out() {
        let mut open: VecDeque<_> = ["1", "2", "3"]
            .into_iter()
            .map(|value| Question::Draft(7, change("a", value)))
            .collect();
        let (questions, no_more) = channel();
        let (ready, answers) = channel();
        std::thread::spawn(move || {
            let text = "a: 0\n";
            serve(&parse(text), &mut open, &no_more, &ready);
        });
        let Answer::Draft(7, Ok(draft)) = answers.recv().unwrap() else {
            panic!("a draft is ready")
        };
        assert_eq!(draft.new_lines, ["a: 3"]);
        assert!(matches!(answers.recv().unwrap(), Answer::Traps(..)));
        drop(questions);
        assert!(answers.recv().is_err());
    }

    #[test]
    fn changes_can_be_repeated() {
        let changes = [change("a", "2"), change("b", "x")];
        assert_eq!(repeat(&parse("a: 1\n"), &changes).unwrap(), "a: 2\nb: x\n");
    }
}
