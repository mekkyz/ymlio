//! The cause of a broken text, with a repair that was tried.
//!
//! Small changes near the place where the parser stopped are put into the text, and the whole text is read again. Only a
//! change that makes it readable is a repair. It is still a guess, so nobody may write it without asking.

mod attempt;
mod indentation;
mod marks;
mod no_yaml;
mod oddness;
mod page;
mod quotes;

use crate::change::{Edit, apply};
use crate::parser::{Options, parse_with};
use crate::problem::Problem;
use crate::second_opinion::{SecondOpinion, ask};
use crate::text::Lines;
use crate::tree::{TokenKind, Tree};
use attempt::{Attempt, Attempts};
use oddness::oddness;
use page::Page;

/// A small change after which the whole text can be read. It is only a guess.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Repair {
    /// The mistakes that it repairs, one or a few. The place is the one of the mistake in the broken text, the hint says
    /// what the repair does.
    pub causes: Vec<Problem>,
    /// The whole text after the repair.
    pub text: String,
}

/// At most so many repairs are shown.
const MOST_REPAIRS: usize = 3;
/// At most so many mistakes are repaired, one after the other.
const MOST_STEPS: usize = 5;
/// So many unfinished repairs are followed at the same time.
const MOST_PATHS: usize = 3;
/// At most so many changes are tried for one text.
const MOST_TRIES: usize = 1500;
/// At most so many of them for one mistake.
const MOST_TRIES_OF_ONE: usize = 450;
/// At most so many bytes are read for one text, so that large files do not take long.
const MOST_BYTES: usize = 48 << 20;
/// A repair that is so much less likely than the best one is not shown.
const MOST_DISTANCE: u32 = 90;
/// Above this cost it is worth looking for a better repair with one step more.
const DOUBTFUL: u32 = 190;

impl Tree<'_> {
    /// At most three repairs of a text with a mistake, the best one first. Empty if the text has no mistake, if no small
    /// change helps, or if the text is too large to try many of them.
    ///
    /// ```
    /// let tree = ymlio_core::parse("name: \"web\nport: 80\n");
    /// let repair = &tree.repairs()[0];
    /// assert_eq!(repair.text, "name: \"web\"\nport: 80\n");
    /// assert_eq!(repair.causes[0].to_string(), "line 1, column 7: the quote \" that opens here is never closed");
    /// ```
    pub fn repairs(&self) -> Vec<Repair> {
        if self.problems().is_empty() {
            return Vec::new();
        }
        Search::new(self.text()).run()
    }
}

/// The first mistake of a text.
struct Mistake {
    at: usize,
    code: &'static str,
    /// The place where the parser stopped, mostly behind the mistake.
    stop: usize,
}

fn read(text: &str) -> Tree<'_> {
    parse_with(
        text,
        Options {
            most_problems: 1,
            ..Options::default()
        },
    )
}

fn first_mistake(tree: &Tree) -> Option<Mistake> {
    let problem = tree.problems().first()?;
    let at = problem.place.map_or(0, |place| place.offset);
    let unread = tree.tokens().iter().find(|token| token.kind == TokenKind::Unread);
    Some(Mistake {
        at,
        code: problem.code,
        stop: unread.map_or(at, |token| token.span.start as usize).max(at),
    })
}

/// A text after some steps.
#[derive(Clone)]
struct Path {
    text: String,
    steps: Vec<Step>,
    cost: u32,
}

#[derive(Clone)]
struct Step {
    cause: Problem,
    /// The place in the text before this step.
    at: usize,
    edits: Vec<Edit>,
}

struct Search<'text> {
    original: &'text str,
    tries: usize,
    bytes: usize,
    done: Vec<Path>,
}

impl<'text> Search<'text> {
    fn new(original: &'text str) -> Search<'text> {
        Search {
            original,
            tries: MOST_TRIES,
            bytes: MOST_BYTES,
            done: Vec::new(),
        }
    }

    fn run(mut self) -> Vec<Repair> {
        let mut paths = vec![Path {
            text: self.original.to_string(),
            steps: Vec::new(),
            cost: 0,
        }];
        for _ in 0..MOST_STEPS {
            let mut next = Vec::new();
            for path in &paths {
                next.append(&mut self.go_on(path));
            }
            let best = self.done.iter().map(|path| path.cost).min();
            if best.is_some_and(|best| best < DOUBTFUL + self.usual_oddness()) {
                break;
            }
            next.sort_by_key(|(order, _)| *order);
            next.dedup_by(|one, two| one.1.text == two.1.text);
            paths = next.into_iter().map(|(_, path)| path).take(MOST_PATHS).collect();
            if paths.is_empty() {
                break;
            }
        }
        self.finish()
    }

    /// What every repair of this text has in common.
    fn usual_oddness(&self) -> u32 {
        self.done
            .iter()
            .map(|path| oddness(&read(&path.text)))
            .min()
            .unwrap_or(0)
    }

    /// Tries all changes for the next mistake. Complete repairs go to the others, the rest is returned with an order.
    fn go_on(&mut self, path: &Path) -> Vec<(i64, Path)> {
        let tree = read(&path.text);
        let Some(mistake) = first_mistake(&tree) else {
            return Vec::new();
        };
        let page = Page::new(&tree);
        let (line, stop) = (page.line_of(mistake.at) + 1, page.line_of(mistake.stop) + 1);
        let mut next = Vec::new();
        for attempt in attempts(&page, &mistake).into_iter().take(MOST_TRIES_OF_ONE) {
            if self.tries == 0 || self.bytes < path.text.len() {
                break;
            }
            let edits = attempt.edits(&page);
            let Ok(text) = apply(&path.text, &edits) else { continue };
            self.tries -= 1;
            self.bytes -= path.text.len();
            if text == path.text {
                continue;
            }
            let tree = read(&text);
            let mut step = Step {
                cause: Problem::new(attempt.code, attempt.message, attempt.hint),
                at: attempt.at,
                edits,
            };
            step.edits.sort_by_key(|edit| edit.span);
            let step_at = step.at;
            let steps = path.steps.iter().cloned().chain([step]).collect();
            let cost = path.cost + attempt.cost;
            let Some(new) = first_mistake(&tree) else {
                let cost = cost + oddness(&tree);
                self.done.push(Path { text, steps, cost });
                continue;
            };
            let lines = Lines::new(&text);
            let (new_line, new_stop) = (lines.line(new.at), lines.line(new.stop));
            let is_further = new_line > line && new_stop >= stop && new_line > lines.line(step_at);
            if is_further || new_stop > stop + 1 {
                let gain = (new_line.saturating_sub(line) + new_stop.saturating_sub(stop)).min(80);
                next.push((
                    i64::from(cost) - i64::try_from(gain).unwrap_or(0),
                    Path { text, steps, cost },
                ));
            }
        }
        next
    }

    fn finish(mut self) -> Vec<Repair> {
        self.done.sort_by_key(|path| path.cost);
        let mut repairs: Vec<Repair> = Vec::new();
        let mut best = None;
        for path in self.done {
            if repairs.len() == MOST_REPAIRS || best.is_some_and(|best| path.cost > best + MOST_DISTANCE) {
                break;
            }
            let causes = causes(self.original, path.steps);
            let is_known = repairs
                .iter()
                .any(|known| known.text == path.text || causes.len() > 1 && known.causes.first() == causes.first());
            if is_known || !is_read_by_others(&path.text) {
                continue;
            }
            best.get_or_insert(path.cost);
            repairs.push(Repair {
                causes,
                text: path.text,
            });
        }
        repairs
    }
}

/// Other programs have to read the repaired text too. Templates are no YAML for them.
fn is_read_by_others(text: &str) -> bool {
    let tree = read(text);
    tree.is_template() || matches!(ask(&tree), Ok(SecondOpinion::Agrees | SecondOpinion::NotAsked))
}

/// The mistakes with their places in the original text.
fn causes(original: &str, steps: Vec<Step>) -> Vec<Problem> {
    let lines = Lines::new(original);
    let mut earlier: Vec<Vec<Edit>> = Vec::new();
    let mut causes = Vec::new();
    for step in steps {
        let at = earlier.iter().rev().fold(step.at, |at, edits| before_edits(edits, at));
        causes.push(step.cause.at(lines.place(original, at)));
        earlier.push(step.edits);
    }
    causes.sort_by_key(|cause| cause.place.map(|place| place.offset));
    causes
}

/// Where a place was before some edits, which are in the order of the text.
fn before_edits(edits: &[Edit], at: usize) -> usize {
    let mut place = at;
    for edit in edits {
        let (start, end) = (edit.span.start as usize, edit.span.end as usize);
        if place < start {
            break;
        }
        place = if place < start + edit.text.len() {
            start
        } else {
            place - edit.text.len() + (end - start)
        };
        if place < end {
            break;
        }
    }
    place
}

/// All changes that are worth a try for one mistake, the most likely one first.
fn attempts(page: &Page, mistake: &Mistake) -> Vec<Attempt> {
    /// A change for the same mistake that the parser saw is more likely.
    const SAME_CODE: u32 = 25;
    let mut attempts = Attempts { page, list: Vec::new() };
    let mut all: Vec<Attempt> = Vec::new();
    for (number, distance) in lines_to_try(page, mistake) {
        indentation::collect(&mut attempts, number);
        marks::collect(&mut attempts, number);
        quotes::collect(&mut attempts, number);
        quotes::block_text(&mut attempts, number);
        no_yaml::collect(&mut attempts, number);
        if distance == 0 {
            marks::at_mark(&mut attempts, mistake.code, mistake.at);
            no_yaml::between_documents(&mut attempts, mistake.code, number);
        }
        for mut attempt in attempts.list.drain(..) {
            attempt.cost += distance;
            if distance == 0 && is_same(attempt.code, mistake.code) {
                attempt.cost = attempt.cost.saturating_sub(SAME_CODE);
            }
            all.push(attempt);
        }
    }
    all.sort_by_key(|attempt| attempt.cost);
    all
}

/// The parser has several names for some mistakes.
fn is_same(tried: &str, seen: &str) -> bool {
    let group = |code: &str| match code {
        "key-over-lines" => "missing-colon",
        "second-colon" | "reserved-character" | "empty-alias" | "empty-anchor" => "needs-quotes",
        "missing-dash" | "unexpected-dash" => "beside-dash",
        "alias-with-property" => "anchor-on-alias",
        _ => "",
    } == tried;
    tried == seen || group(seen)
}

/// The lines where the cause can be, each with its distance from the mistake that the parser saw.
fn lines_to_try(page: &Page, mistake: &Mistake) -> Vec<(usize, u32)> {
    let first = page.line_of(mistake.at);
    let stop = page.line_of(mistake.stop);
    let mut lines = vec![(first, 0)];
    let mut add = |number: usize, distance: u32| {
        if lines.iter().all(|(known, _)| *known != number) {
            lines.push((number, distance));
        }
    };
    let step = |count: usize, step: u32| u32::try_from(count).unwrap_or(0) * step;
    if let Some(before) = page.before(first).next() {
        add(before, 18);
    }
    add(stop, 14);
    // a quote or a bracket that is still open can start far above
    for number in page.before(stop + 1).take(80) {
        let value = page.line(number).and_then(|line| line.value());
        let is_open = value.is_some_and(|(_, value)| match value.chars().next() {
            Some('"' | '\'') => page::closing_quote(value).is_none(),
            Some('[') => !value.contains(']'),
            Some('{') => !value.contains('}'),
            _ => false,
        });
        if is_open {
            add(number, 12);
        }
    }
    for (count, number) in page.behind(first).take(3).enumerate() {
        add(number, 24 + step(count, 12));
    }
    for (count, number) in page.before(first).skip(1).take(5).enumerate() {
        add(number, 26 + step(count, 8));
    }
    for (count, number) in page.before(stop).take(2).enumerate() {
        add(number, 24 + step(count, 8));
    }
    if let Some(top) = page.solid.first() {
        add(*top, 30);
    }
    lines
}
