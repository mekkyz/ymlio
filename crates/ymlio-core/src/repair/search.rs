//! Tries many changes, first in a small part of the text, and then the best ones in the whole text.

use super::attempt::Attempt;
use super::oddness::oddness;
use super::page::Page;
use super::window::Window;
use super::{Mistake, Repair, attempts, first_mistake, read};
use crate::change::{Edit, apply};
use crate::problem::Problem;
use crate::second_opinion::{SecondOpinion, ask};
use crate::text::{Lines, Span};
use crate::tree::Tree;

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
/// No repair is looked for in a text above this size.
const LARGEST: usize = 8 << 20;
/// At most so many bytes are read for one text, so that a large file does not take long.
const MOST_BYTES: usize = 14 << 20;
/// A repair that is so much less likely than the best one is not shown.
const MOST_DISTANCE: u32 = 90;
/// Two repairs of the same mistake rarely differ by more than this in how odd they look.
const MOST_ODDNESS: u32 = 80;
/// Above this cost it is worth looking for a better repair with one step more.
const DOUBTFUL: u32 = 190;

/// The window of a mistake. It is larger if the mistake cannot be seen in a small one, such as an open quote.
fn find_window(tree: &Tree, mistake: &Mistake) -> Window {
    for last in [mistake.at, mistake.stop] {
        let window = Window::new(tree, mistake.at, last);
        let is_seen = first_mistake(&read(&window.text)).is_some_and(|seen| {
            let place = window.outside(Span::new(seen.at, seen.at));
            seen.code == mistake.code && place.is_some_and(|place| place.start as usize == mistake.at)
        });
        if window.is_whole || is_seen {
            return window;
        }
    }
    Window::whole(tree.text())
}

/// A text after some steps.
#[derive(Clone)]
struct Path {
    text: String,
    steps: Vec<Step>,
    cost: u32,
    /// How odd the repaired part looks.
    oddness: u32,
}

#[derive(Clone)]
struct Step {
    cause: Problem,
    /// The place in the text before this step.
    at: usize,
    edits: Vec<Edit>,
}

pub(super) struct Search<'text> {
    original: &'text str,
    tries: usize,
    bytes: usize,
    done: Vec<Path>,
}

/// An attempt that was tried in the window.
struct Tried {
    attempt: Attempt,
    edits: Vec<Edit>,
    /// The smallest one is the best.
    order: i64,
    oddness: u32,
}

impl<'text> Search<'text> {
    pub(super) fn new(original: &'text str) -> Search<'text> {
        Search {
            original,
            tries: MOST_TRIES,
            bytes: MOST_BYTES,
            done: Vec::new(),
        }
    }

    pub(super) fn run(mut self) -> Vec<Repair> {
        if self.original.len() > LARGEST {
            return Vec::new();
        }
        let mut paths = vec![Path {
            text: self.original.to_string(),
            steps: Vec::new(),
            cost: 0,
            oddness: 0,
        }];
        for _ in 0..MOST_STEPS {
            let mut next = Vec::new();
            for path in &paths {
                next.append(&mut self.go_on(path));
            }
            let best = self.done.iter().map(|path| path.cost).min();
            let usual = self.done.iter().map(|path| path.oddness).min().unwrap_or(0);
            if best.is_some_and(|best| best < DOUBTFUL + usual) {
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

    /// Takes the bytes of a text out of what may still be read. False if not enough is left.
    fn may_read(&mut self, text: &str) -> bool {
        let is_enough = self.tries > 0 && self.bytes >= text.len();
        if is_enough {
            self.tries -= 1;
            self.bytes -= text.len();
        }
        is_enough
    }

    /// Tries all changes for the next mistake. Complete repairs go to the others, the rest is returned with an order.
    fn go_on(&mut self, path: &Path) -> Vec<(i64, Path)> {
        if !self.may_read(&path.text) {
            return Vec::new();
        }
        let tree = read(&path.text);
        let Some(mistake) = first_mistake(&tree) else {
            return Vec::new();
        };
        let window = find_window(&tree, &mistake);
        let (complete, partial) = self.try_in_window(&window);
        let mut next = Vec::new();
        // the lines of the whole text are only needed for a mistake that can be on all of them
        let mut page = None;
        for tried in complete {
            let Some(new) = self.in_whole_text(path, tried, &window, &tree, &mut page) else {
                continue;
            };
            if window.is_whole {
                self.done.push(new.1);
            } else if self.may_read(&new.1.text) {
                let whole = read(&new.1.text);
                match first_mistake(&whole) {
                    None => self.done.push(new.1),
                    Some(other) if other.stop > mistake.stop => next.push(new),
                    Some(_) => {}
                }
            }
        }
        for tried in partial {
            next.extend(self.in_whole_text(path, tried, &window, &tree, &mut page));
        }
        next
    }

    /// All attempts after which the window can be read, and the ones that only lead to the next mistake in it.
    fn try_in_window(&mut self, window: &Window) -> (Vec<Tried>, Vec<Tried>) {
        let (mut complete, mut partial) = (Vec::new(), Vec::new());
        let tree = read(&window.text);
        let Some(mistake) = first_mistake(&tree) else {
            return (complete, partial);
        };
        let page = Page::new(&tree);
        let (line, stop) = (page.line_of(mistake.at) + 1, page.line_of(mistake.stop) + 1);
        let mut best = u32::MAX;
        for attempt in attempts(&page, &mistake).into_iter().take(MOST_TRIES_OF_ONE) {
            // the others cost too much to become one of the three best
            if attempt.cost > best.saturating_add(MOST_DISTANCE + MOST_ODDNESS) || !self.may_read(&window.text) {
                break;
            }
            let edits = attempt.edits(&page);
            let Ok(text) = apply(&window.text, &edits) else {
                continue;
            };
            if text == window.text {
                continue;
            }
            let tree = read(&text);
            let Some(new) = first_mistake(&tree) else {
                best = best.min(attempt.cost);
                let oddness = oddness(&tree);
                complete.push(Tried {
                    order: i64::from(attempt.cost + oddness),
                    attempt,
                    edits,
                    oddness,
                });
                continue;
            };
            let lines = Lines::new(&text);
            let (new_line, new_stop) = (lines.line(new.at), lines.line(new.stop));
            let is_further = new_line > line && new_stop >= stop && new_line > lines.line(attempt.at);
            if is_further || new_stop > stop + 1 {
                let gain = (new_line.saturating_sub(line) + new_stop.saturating_sub(stop)).min(80);
                partial.push(Tried {
                    order: i64::from(attempt.cost) - i64::try_from(gain).unwrap_or(0),
                    attempt,
                    edits,
                    oddness: 0,
                });
            }
        }
        complete.sort_by_key(|tried| tried.order);
        partial.sort_by_key(|tried| tried.order);
        partial.truncate(3 * MOST_PATHS);
        if !window.is_whole {
            complete.truncate(2 * MOST_REPAIRS);
        }
        (complete, partial)
    }

    /// The path with one more step, and its order among the others.
    fn in_whole_text<'tree>(
        &self,
        path: &Path,
        tried: Tried,
        window: &Window,
        tree: &Tree<'tree>,
        page: &mut Option<Page<'tree>>,
    ) -> Option<(i64, Path)> {
        let Tried {
            attempt,
            edits,
            order,
            oddness,
        } = tried;
        let mut edits = if window.is_whole {
            edits
        } else if attempt.is_everywhere() {
            attempt.edits(page.get_or_insert_with(|| Page::new(tree)))
        } else {
            window.edits_outside(&edits)?
        };
        edits.sort_by_key(|edit| edit.span);
        let at = window.outside(Span::new(attempt.at, attempt.at))?.start as usize;
        let text = apply(&path.text, &edits).ok()?;
        let step = Step {
            cause: attempt.cause(edits.len()),
            at,
            edits,
        };
        let new = Path {
            text,
            steps: path.steps.iter().cloned().chain([step]).collect(),
            cost: path.cost + attempt.cost + oddness,
            oddness,
        };
        Some((i64::from(path.cost) + order, new))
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
