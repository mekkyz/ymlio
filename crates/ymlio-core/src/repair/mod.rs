//! The cause of a broken text, with a repair that was tried.
//!
//! Small changes near the place where the parser stopped are put into the text, and the whole text is read again. Only a
//! change that makes it readable is a repair. It is still a guess, so nobody may write it without asking.

mod attempt;
mod foreign;
mod indentation;
mod marks;
mod no_yaml;
mod oddness;
mod page;
mod quotes;
mod search;
mod window;

use crate::parser::{Options, parse_with};
use crate::problem::Problem;
use crate::template::{first_ruby_action, has_lines_with_actions};
use crate::tree::{Document, Token, TokenKind, Tree};
use attempt::{Attempt, Attempts};
use page::Page;
use search::Search;

/// A small change after which the whole text can be read. It is only a guess.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Repair {
    /// The mistakes that it repairs, one or a few. The place is the one of the mistake in the broken text, the hint says
    /// what the repair does.
    pub causes: Vec<Problem>,
    /// The whole text after the repair.
    pub text: String,
}

/// No repair is looked for in a text above this size.
pub const LARGEST_FOR_REPAIRS: usize = 8 << 20;

impl Tree<'_> {
    /// What a text with a mistake looks like if it was probably never YAML, such as "program code". `None` if it is YAML
    /// with a mistake, or without one.
    ///
    /// ```
    /// let tree = ymlio_core::parse("public void start() {\n  log(\"web: \" + port);\n  run(\"a: b\");\n}\n");
    /// assert_eq!(tree.looks_like(), Some("program code"));
    /// ```
    pub fn looks_like(&self) -> Option<&'static str> {
        if self.problems().is_empty() {
            return None;
        }
        foreign::looks_like(&Page::new(self))
    }

    /// True for a template with a mistake. Only the program that runs it can say whether its text is right.
    pub fn needs_to_run(&self) -> bool {
        let text = self.text();
        !self.problems().is_empty()
            && (self.is_template() || has_lines_with_actions(text) || first_ruby_action(text).is_some())
    }

    /// At most three repairs of a text with a mistake, the best one first. Empty if the text has no mistake, if no small
    /// change helps, if the text is larger than [`LARGEST_FOR_REPAIRS`], or if it looks like a template or something else
    /// than YAML.
    ///
    /// ```
    /// let tree = ymlio_core::parse("name: \"web\nport: 80\n");
    /// let repair = &tree.repairs()[0];
    /// assert_eq!(repair.text, "name: \"web\"\nport: 80\n");
    /// assert_eq!(repair.causes[0].to_string(), "line 1, column 7: the quote \" that opens here is never closed");
    /// ```
    pub fn repairs(&self) -> Vec<Repair> {
        let is_small = self.text().len() <= LARGEST_FOR_REPAIRS;
        if self.problems().is_empty() || !is_small || self.needs_to_run() || self.looks_like().is_some() {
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
    let Some(problem) = tree.problems().first() else {
        return only_for_others(tree);
    };
    let at = problem.place.map_or(0, |place| place.offset);
    let unread = tree.tokens().iter().find(|token| token.kind == TokenKind::Unread);
    Some(Mistake {
        at,
        code: problem.code,
        stop: unread.map_or(at, |token| token.span.start as usize).max(at),
    })
}

/// What YAML 1.2 allows, but many programs refuse. A repaired text must not have it, or it helps nobody.
fn only_for_others(tree: &Tree) -> Option<Mistake> {
    let text = tree.text();
    let is_usual = |name: &str| {
        name.chars()
            .all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'))
    };
    let aliases = tree
        .anchors()
        .unknown()
        .iter()
        .filter(|alias| !is_usual(tree.alias(**alias)));
    let alias = aliases
        .map(|alias| (tree.node(*alias).span.start as usize, "unknown-alias"))
        .min();
    // three dots end a document, so the next one needs three dashes
    let is_end = |token: &&Token| token.kind == TokenKind::DocumentEnd;
    let end = tree
        .tokens()
        .iter()
        .filter(is_end)
        .map(|token| token.span.start as usize)
        .find(|end| {
            let has_document = |is_wanted: &dyn Fn(&Document) -> bool| tree.documents().iter().any(is_wanted);
            let is_before = has_document(&|document| (document.span.start as usize) < *end);
            let next = tree
                .documents()
                .iter()
                .find(|document| document.span.start as usize > *end);
            !is_before || next.is_some_and(|next| !next.has_start_mark && !text.starts_with('%'))
        });
    let (at, code) = alias.into_iter().chain(end.map(|end| (end, "placeholder"))).min()?;
    Some(Mistake { at, code, stop: at })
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
        "second-colon" | "reserved-character" | "empty-alias" | "empty-anchor" | "unknown-alias" => "needs-quotes",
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
