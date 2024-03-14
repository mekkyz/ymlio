//! Tries changes in a small window first, and then the best ones in the whole text.

use super::attempt::{Attempt, LINE};
use super::oddness::oddness;
use super::page::{Page, before_comment};
use super::window::Window;
use super::{Mistake, Repair, attempts, first_mistake, read};
use crate::change::{Edit, apply};
use crate::lines::{count_breaks, slice};
use crate::problem::Problem;
use crate::proof::same_value;
use crate::second_opinion::{SecondOpinion, ask};
use crate::text::{Lines, Span, line_start};
use crate::tree::Tree;

const MOST_REPAIRS: usize = 3;
/// How many mistakes are repaired one after the other.
const MOST_STEPS: usize = 5;
/// How many unfinished repairs are followed at the same time.
const MOST_PATHS: usize = 3;
/// A tab can stand for many columns, and only the next mistake tells which one is right.
const MOST_PATHS_AFTER_TABS: usize = 9;
/// How many changes are tried for one text.
const MOST_TRIES: usize = 1500;
/// How many changes are tried for one mistake.
const MOST_TRIES_OF_ONE: usize = 450;
/// How many bytes are parsed for one text, to keep large files fast.
const MOST_BYTES: usize = 14 << 20;
/// A repair this much more costly than the best one is not shown.
const MOST_DISTANCE: u32 = 90;
/// Two repairs of the same mistake rarely differ by more than this in oddness.
const MOST_ODDNESS: u32 = 80;
/// Above this cost a repair with one more step may be better.
const DOUBTFUL: u32 = 190;

/// Grows if a small window does not show the mistake, such as for an open quote.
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

/// The text after some steps.
#[derive(Clone)]
struct Path {
    text: String,
    steps: Vec<Step>,
    cost: u32,
    oddness: u32,
}

#[derive(Clone)]
struct Step {
    cause: Problem,
    /// The offset in the text before this step.
    at: usize,
    /// The offsets of the lines that the hint names.
    lines: Vec<usize>,
    edits: Vec<Edit>,
}

pub(super) struct Search<'text> {
    original: &'text str,
    tries: usize,
    bytes: usize,
    /// A tab may be repaired without coming further, because the same line can have another mistake.
    goes_on_after_tabs: bool,
    done: Vec<Path>,
}

struct Tried {
    attempt: Attempt,
    edits: Vec<Edit>,
    /// The lowest one is the best.
    order: i64,
    oddness: u32,
}

impl<'text> Search<'text> {
    pub(super) fn new(original: &'text str) -> Search<'text> {
        Search {
            original,
            tries: MOST_TRIES,
            bytes: MOST_BYTES,
            goes_on_after_tabs: false,
            done: Vec::new(),
        }
    }

    pub(super) fn run(self) -> Vec<Repair> {
        let original = self.original;
        let repairs = self.find();
        if !repairs.is_empty() || !original.contains('\t') {
            return repairs;
        }
        let search = Search {
            goes_on_after_tabs: true,
            ..Search::new(original)
        };
        search.find()
    }

    fn find(mut self) -> Vec<Repair> {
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
            let most = if self.goes_on_after_tabs {
                MOST_PATHS_AFTER_TABS
            } else {
                MOST_PATHS
            };
            paths = next.into_iter().map(|(_, path)| path).take(most).collect();
            if paths.is_empty() {
                break;
            }
        }
        self.finish()
    }

    /// Counts the text against the byte limit. False once the limit is reached.
    fn may_read(&mut self, text: &str) -> bool {
        let is_enough = self.tries > 0 && self.bytes >= text.len();
        if is_enough {
            self.tries -= 1;
            self.bytes -= text.len();
        }
        is_enough
    }

    /// Tries all changes for the next mistake. Returns the incomplete repairs with their order.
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
        // the lines of the whole text only matter for a mistake that can be on all of them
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

    /// The attempts that make the window readable, and those that only reach the next mistake.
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
            // too costly to become one of the three best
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
            let is_without_tab = self.goes_on_after_tabs && attempt.code == "tab" && new_line >= line;
            if is_further || new_stop > stop + 1 || is_without_tab {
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

    /// The path with one more step, and its order.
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
        let outside = |at: usize| Some(window.outside(Span::new(at, at))?.start as usize);
        let text = apply(&path.text, &edits).ok()?;
        let step = Step {
            cause: attempt.cause(count_lines(&path.text, &edits)),
            at: outside(attempt.at)?,
            lines: attempt.lines.iter().map(|at| outside(*at)).collect::<Option<_>>()?,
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
        let (mut best, mut same) = (None, 0);
        for path in self.done {
            if repairs.len() + same == MOST_REPAIRS || best.is_some_and(|best| path.cost > best + MOST_DISTANCE) {
                break;
            }
            let causes = causes(self.original, path.steps);
            let is_known = repairs
                .iter()
                .any(|known| known.text == path.text || causes.len() > 1 && known.causes.first() == causes.first());
            let is_pointless = || {
                let is_clear = repairs.first().is_some_and(|best| is_clear_colon(self.original, best));
                is_clear && causes.iter().all(|cause| INDENTATION.contains(&cause.code))
            };
            if is_known || is_pointless() || !is_read_by_others(&path.text) {
                continue;
            }
            let tree = read(&path.text);
            if repairs.iter().any(|known| has_same_data(&read(&known.text), &tree)) {
                // the next one is less likely, so it does not take its place
                same += 1;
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

const INDENTATION: [&str; 2] = ["text-not-indented", "wrong-indentation"];

/// `kind Service` below `apiVersion: v1` is a key and its value, so another indentation makes no sense.
fn is_clear_colon(original: &str, repair: &Repair) -> bool {
    let [cause] = repair.causes.as_slice() else {
        return false;
    };
    let Some(place) = cause.place.filter(|_| cause.code == "missing-colon") else {
        return false;
    };
    let start = line_start(original, place.offset);
    let above = original.get(..start).unwrap_or_default().trim_end().lines().next_back();
    let words = |line: &str| {
        before_comment(line)
            .split_whitespace()
            .filter(|word| *word != "-")
            .count()
    };
    let line = original.get(start..).unwrap_or_default().lines().next();
    line.is_some_and(|line| words(line) == 2) && above.is_none_or(|above| words(above) <= 2)
}

/// Such as with 2 or 4 spaces where both mean the same.
fn has_same_data(one: &Tree, two: &Tree) -> bool {
    one.roots().count() == two.roots().count()
        && one
            .roots()
            .zip(two.roots())
            .all(|(old, new)| same_value(one, old, two, new).is_ok())
}

/// On how many lines the sorted changes start.
fn count_lines(text: &str, edits: &[Edit]) -> usize {
    let starts = |edit: &Edit| edit.span.start as usize;
    let gaps = edits.iter().zip(edits.iter().skip(1));
    let others = gaps.filter(|(edit, next)| count_breaks(slice(text, starts(edit), starts(next))) > 0);
    1 + others.count()
}

/// Other parsers must read the repaired text too. For them a template is not YAML.
fn is_read_by_others(text: &str) -> bool {
    let tree = read(text);
    tree.is_template() || matches!(ask(&tree), Ok(SecondOpinion::Agrees | SecondOpinion::NotAsked))
}

/// The mistakes with their places in the original text.
fn causes(original: &str, steps: Vec<Step>) -> Vec<Problem> {
    let lines = Lines::new(original);
    let mut earlier: Vec<Vec<Edit>> = Vec::new();
    let mut causes = Vec::new();
    for mut step in steps {
        let before = |at: usize| earlier.iter().rev().fold(at, |at, edits| before_edits(edits, at));
        for at in &step.lines {
            step.cause.hint = step.cause.hint.replacen(LINE, &lines.line(before(*at)).to_string(), 1);
        }
        let at = before(step.at);
        causes.push(step.cause.at(lines.place(original, at)));
        earlier.push(step.edits);
    }
    causes.sort_by_key(|cause| cause.place.map(|place| place.offset));
    causes
}

/// Maps an offset back to before the edits, which must be sorted.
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
