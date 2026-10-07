//! Finds small changes that make a broken text readable. A repair is a guess, so never write one without asking.

mod attempt;
mod foreign;
mod indentation;
mod json;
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
use crate::text::BYTE_ORDER_MARK;
use crate::tree::{Document, NodeId, Style, Token, TokenKind, Tree};
use attempt::{Attempt, Attempts};
use page::Page;
use search::Search;
use std::rc::Rc;

/// A small change that makes the text readable. It is only a guess.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Repair {
    /// The repaired mistakes. The place is the one in the broken text, the hint describes the repair.
    pub causes: Vec<Problem>,
    /// The whole text after the repair.
    pub text: String,
}

/// The size limit for [`Tree::repairs`], in bytes.
pub const LARGEST_FOR_REPAIRS: usize = 8 << 20;

impl Tree<'_> {
    /// The kind of a broken text that was probably never YAML, such as "program code".
    pub fn looks_like(&self) -> Option<&'static str> {
        // the code between <% and %> says nothing about the rest
        if self.problems().is_empty() || self.is_json() || first_ruby_action(self.text()).is_some() {
            return None;
        }
        // a comment anywhere tells that a text in brackets is JSON
        let is_in_brackets = self
            .text()
            .trim_start_matches(BYTE_ORDER_MARK)
            .trim_start()
            .starts_with(['{', '[']);
        if !is_in_brackets {
            foreign::looks_like(&Page::start(self, foreign::ENOUGH_LINES))?;
        }
        foreign::looks_like(&Page::new(self))
    }

    /// True for a template with a mistake, which only the program that runs it can judge.
    pub fn needs_to_run(&self) -> bool {
        let text = self.text();
        !self.problems().is_empty()
            && !self.is_json_lines()
            && (self.is_template() || has_lines_with_actions(text) || first_ruby_action(text).is_some())
    }

    /// Up to three repairs, the best one first. Only for YAML and JSON, and empty for templates, foreign text and above [`LARGEST_FOR_REPAIRS`].
    pub fn repairs(&self) -> Vec<Repair> {
        let is_small = self.text().len() <= LARGEST_FOR_REPAIRS;
        // the repairs below would read any other language as YAML
        let is_other = self.dialect().is_some() || self.is_settings();
        let is_known = !is_other && !self.needs_to_run() && self.looks_like().is_none();
        if self.problems().is_empty() || !is_small || !is_known {
            return Vec::new();
        }
        if self.problems().iter().any(|problem| problem.code == "merge-conflict") && self.is_json() {
            return json::without_conflicts(self);
        }
        if self.is_json() {
            return json::repair(self).into_iter().collect();
        }
        Search::new(self.text()).run()
    }
}

struct Mistake {
    at: usize,
    code: &'static str,
    /// Where the parser stopped, usually after the actual mistake.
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

/// Valid YAML 1.2 that many programs refuse, so a repair must not produce it.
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
    // `...` ends a document, so the next one needs `---`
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
    let tab = tree
        .roots()
        .flat_map(|root| tree.below(root))
        .find_map(|id| tab_before_text(tree, id));
    let places = [alias, end.map(|end| (end, "placeholder")), tab.map(|tab| (tab, "tab"))];
    let (at, code) = places.into_iter().flatten().min()?;
    Some(Mistake { at, code, stop: at })
}

/// The first line below a `|` starts with a tab, and no number says how many spaces are not part of the text.
fn tab_before_text(tree: &Tree, id: NodeId) -> Option<usize> {
    let node = tree.node(id);
    let text = tree.raw(node.span);
    let has_number = || text.chars().skip(1).take(2).any(|mark| mark.is_ascii_digit());
    if !matches!(node.style, Style::Literal | Style::Folded) || has_number() {
        return None;
    }
    let below = text.split_once(['\n', '\r'])?.1.trim_start_matches([' ', '\n', '\r']);
    below
        .starts_with('\t')
        .then(|| node.span.start as usize + text.len() - below.len())
}

/// All changes worth trying for a mistake, the most likely one first.
fn attempts(page: &Page, mistake: &Mistake) -> Vec<Attempt> {
    /// The bonus for a change that fixes the kind of mistake that the parser reported.
    const SAME_CODE: u32 = 25;
    let mut attempts = Attempts {
        page,
        list: Vec::new(),
        correct: Rc::default(),
    };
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

/// The parser has several codes for some mistakes.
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

/// The lines that could contain the cause, with their distance from the reported one.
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
    // an open quote or bracket can start far above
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
