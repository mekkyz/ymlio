//! Small edits that get rid of a finding, for editors.

use super::exceptions::is_for_line;
use super::plain::for_all_programs;
use super::{Finding, Linter, Rule, check, lint, shorten};
use crate::change::{Edit, apply};
use crate::invisible::is_wide_space;
use crate::reader::{Form, Meaning, read};
use crate::text::{Span, line_start};
use crate::tree::{Kind, NodeId, Style, Tree, Visit};
use crate::write::{double_quoted, parse_plain, single_quoted};

/// One way to get rid of a finding.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Fix {
    /// What it does, such as `Write "no" in quotes`.
    pub title: String,
    /// The edits, all of them are needed.
    pub edits: Vec<Edit>,
}

/// The ways to repair a trap of [`check`]. The text was read again with each of them, and nothing else is different.
/// Empty for a mistake, which has [`Tree::repairs`], and for a duplicate key, where only a person knows the right one.
pub fn fixes(tree: &Tree, finding: &Finding) -> Vec<Fix> {
    let mut fixes = Vec::new();
    let mut add = |title: String, edits: Vec<Edit>| {
        if is_only_change(tree, finding, &edits) {
            fixes.push(Fix { title, edits });
        }
    };
    let span = Span::new(finding.place.offset, finding.end.offset);
    let word = tree.raw(span);
    let write = |text: String| vec![Edit { span, text }];
    match finding.rule {
        Rule::Syntax | Rule::DuplicateKey => {}
        Rule::InvisibleCharacter => {
            let (title, edits) = without_hidden(tree, span);
            add(title, edits);
        }
        _ => {
            add(format!("Write \"{}\" in quotes", shorten(word)), write(in_quotes(word)));
            if let Some(value) = plain_value(word).filter(|_| !is_key(tree, span)) {
                add(format!("Write {value}"), write(value));
            }
        }
    }
    fixes
}

/// A comment such as `# ymlio: ignore lost-zero` at the end of the line, or above it. `None` if no comment can stand there.
pub fn exception(tree: &Tree, finding: &Finding) -> Option<Edit> {
    if finding.rule.is_error() {
        return None;
    }
    let text = tree.text();
    let start = line_start(text, finding.place.offset);
    let line = text.get(start..)?.split(['\n', '\r']).next()?;
    let end = start + line.trim_end().len();
    let comment = tree
        .comments()
        .find(|comment| (start..end).contains(&(comment.span.start as usize)));
    let is_known = comment.is_some_and(|comment| is_for_line(tree.raw(comment.span)));
    let behind = if is_known {
        format!(", {}", finding.rule)
    } else {
        format!(" # ymlio: ignore {}", finding.rule)
    };
    let indentation = line.len() - line.trim_start().len();
    let line_break = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let above = format!(
        "{}# ymlio: ignore {}{line_break}",
        line.get(..indentation)?,
        finding.rule
    );
    let edits = [(end, behind), (start, above)].map(|(at, text)| Edit {
        span: Span::new(at, at),
        text,
    });
    edits.into_iter().find(|edit| {
        let Ok(changed) = apply(text, std::slice::from_ref(edit)) else {
            return false;
        };
        let after = parse_plain(&changed);
        let left = lint(changed.as_bytes(), &[]).map(|report| report.findings);
        let before = lint(text.as_bytes(), &[]).map(|report| report.findings);
        after.problems().len() == tree.problems().len()
            && leaves(tree, None) == leaves(&after, None)
            && matches!((before, left), (Ok(before), Ok(left)) if is_one_less(&before, &left, finding))
    })
}

fn in_quotes(word: &str) -> String {
    if word.contains(['"', '\\']) {
        single_quoted(word)
    } else {
        double_quoted(word)
    }
}

/// The same value as every program reads it, for a word that is meant as a switch or a number.
fn plain_value(word: &str) -> Option<String> {
    let reading = read(word);
    match reading.form {
        Form::Switch => Some((reading.yaml11 == Meaning::Boolean(true)).to_string()),
        Form::LeadingZero | Form::LeadingZeroDecimal | Form::Fraction => {
            let digits = word.trim_start_matches(['-', '+']);
            let short = digits.trim_start_matches('0');
            let zero = if short.is_empty() || short.starts_with('.') {
                "0"
            } else {
                ""
            };
            let sign = word.get(..word.len() - digits.len())?;
            (digits.len() > short.len() + zero.len()).then(|| format!("{sign}{zero}{short}"))
        }
        Form::Exponent
        | Form::Underscores
        | Form::Octal
        | Form::OldHexadecimal
        | Form::Binary
        | Form::FractionUnderscores => {
            let meaning = match reading.yaml11 {
                Meaning::Text => reading.yaml12,
                meaning => meaning,
            };
            for_all_programs(word, reading.form, meaning)
        }
        _ => None,
    }
}

fn is_key(tree: &Tree, span: Span) -> bool {
    let mut nodes = tree.roots().flat_map(|root| tree.below(root));
    let owner = nodes
        .find(|id| tree.node(*id).span == span)
        .and_then(|id| Some((id, tree.parent(id)?)));
    owner.is_some_and(|(id, owner)| tree.entries(owner).any(|(key, _)| key == id))
}

fn without_hidden(tree: &Tree, span: Span) -> (String, Vec<Edit>) {
    let letter = tree.raw(span).chars().next().unwrap_or_default();
    let mut places = Linter::of(tree).hidden_like(span.start as usize);
    if places.is_empty() {
        places.push(span.start as usize);
    }
    let title = match (is_wide_space(letter), places.len()) {
        (true, 1) => "Write a normal space".to_string(),
        (true, count) => format!("Write {count} normal spaces"),
        (false, 1) => "Delete the invisible character".to_string(),
        (false, count) => format!("Delete {count} invisible characters"),
    };
    let text = if is_wide_space(letter) { " " } else { "" };
    let edits = places.into_iter().map(|at| Edit {
        span: Span::new(at, at + letter.len_utf8()),
        text: text.into(),
    });
    (title, edits.collect())
}

/// True if the finding is gone, no other one is new, and every other value is the same.
fn is_only_change(tree: &Tree, finding: &Finding, edits: &[Edit]) -> bool {
    let Ok(text) = apply(tree.text(), edits) else {
        return false;
    };
    let after = parse_plain(&text);
    if finding.rule == Rule::InvisibleCharacter && after.problems().len() < tree.problems().len() {
        return true;
    }
    let is_same_rest = match finding.rule {
        Rule::InvisibleCharacter => leaves(tree, None).len() == leaves(&after, None).len(),
        _ => {
            let changed = |tree: &Tree| node_at(tree, finding.place.offset);
            leaves(tree, changed(tree)) == leaves(&after, changed(&after))
        }
    };
    is_same_rest
        && after.problems().len() == tree.problems().len()
        && is_one_less(&check(tree), &check(&after), finding)
}

fn is_one_less(before: &[Finding], after: &[Finding], gone: &Finding) -> bool {
    let is_gone = |finding: &&Finding| finding.rule == gone.rule && finding.place == gone.place;
    let rest = before.iter().filter(|finding| !is_gone(finding));
    rest.map(|finding| finding.rule)
        .eq(after.iter().map(|finding| finding.rule))
}

/// The node that starts here, or the empty value before a comment that starts here.
fn node_at(tree: &Tree, at: usize) -> Option<NodeId> {
    tree.roots().flat_map(|root| tree.below(root)).find(|id| {
        let node = tree.node(*id);
        let is_blank = |text: &str| text.chars().all(|letter| matches!(letter, ' ' | '\t'));
        let end = node.span.end as usize;
        let is_before = node.style == Style::Empty && end < at && tree.text().get(end..at).is_some_and(is_blank);
        node.span.start as usize == at && node.style != Style::Block || is_before
    })
}

/// All nodes in their order, with the text of single values.
fn leaves<'t>(tree: &Tree<'t>, left_out: Option<NodeId>) -> Vec<(Kind, &'t str)> {
    let mut leaves = Vec::new();
    for root in tree.roots() {
        let mut walk = tree.walk(root);
        while let Some(visit) = walk.next() {
            let Visit::Enter(id) = visit else { continue };
            if Some(id) == left_out {
                walk.leave_out(id);
                continue;
            }
            let node = tree.node(id);
            let text = match node.style {
                _ if node.is_collection() => "",
                // a comment can follow the | or >
                Style::Literal | Style::Folded => tree.raw(Span {
                    start: node.text_start,
                    ..node.span
                }),
                _ => tree.raw(node.span),
            };
            leaves.push((node.kind, text));
        }
    }
    leaves
}
