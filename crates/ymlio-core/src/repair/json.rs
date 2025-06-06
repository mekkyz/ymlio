//! Repairs for JSON: a missing comma, quote or bracket, and a comma too many.

use super::Repair;
use crate::change::{Edit, apply};
use crate::lines::{line_end, skip_blanks, slice};
use crate::parser::{Options, end_before, first_bracket, parse_json};
use crate::problem::Problem;
use crate::put::edit;
use crate::text::{BYTE_ORDER_MARK, Lines, line_start};
use crate::tree::{Syntax, Tree};

/// How many mistakes are repaired one after the other.
const MOST_STEPS: usize = 5;

struct Step {
    edit: Edit,
    hint: &'static str,
    text: String,
    /// The next mistake.
    next: Option<Problem>,
}

/// `None` if the text is still broken after a few steps.
pub(super) fn repair(tree: &Tree) -> Option<Repair> {
    let lines = Lines::new(tree.text());
    let mut text = tree.text().to_string();
    let mut problem = tree.problems().first()?.clone();
    let mut causes: Vec<Problem> = Vec::new();
    let mut earlier: Vec<(usize, isize)> = Vec::new();
    let syntax = match tree.syntax {
        Syntax::JsonLines => Syntax::JsonLines,
        _ => Syntax::Json5,
    };
    for _ in 0..MOST_STEPS {
        let at = problem.place?.offset;
        let step = steps(&text, problem.code, at, syntax == Syntax::JsonLines)
            .into_iter()
            .filter_map(|(edit, hint)| try_step((&text, syntax), edit, hint))
            .filter(|step| place_of(step).is_none_or(|next| next > at))
            .max_by_key(|step| place_of(step).unwrap_or(usize::MAX))?;
        let original = earlier.iter().rev().fold(at, |at, (place, length)| {
            if *place < at {
                at.saturating_add_signed(-length)
            } else {
                at
            }
        });
        let cause = Problem {
            hint: step.hint.into(),
            ..problem
        };
        causes.push(cause.at(lines.place(tree.text(), original)));
        let length = isize::try_from(step.edit.text.len()).ok()? - isize::try_from(step.edit.span.len()).ok()?;
        earlier.push((step.edit.span.start as usize, length));
        text = step.text;
        match step.next {
            Some(next) => problem = next,
            None => return Some(Repair { causes, text }),
        }
    }
    None
}

fn place_of(step: &Step) -> Option<usize> {
    let next = step.next.as_ref()?;
    Some(next.place.map_or(0, |place| place.offset))
}

fn try_step((before, syntax): (&str, Syntax), edit: Edit, hint: &'static str) -> Option<Step> {
    let text = apply(before, std::slice::from_ref(&edit)).ok()?;
    let next = parse_json(&text, syntax, Options::default())
        .problems()
        .first()
        .cloned();
    Some(Step { edit, hint, text, next })
}

/// The changes worth trying. The last one wins if several are equally good.
fn steps(text: &str, code: &str, at: usize, has_lines: bool) -> Vec<(Edit, &'static str)> {
    let insert = |place: usize, mark: &str| edit(place, place, mark);
    let quoted = |quote: &str| -> Vec<_> {
        let places = quote_places(text, at).into_iter();
        places
            .map(|place| (insert(place, quote), "write the missing quote"))
            .collect()
    };
    match code {
        "missing-comma" | "second-colon" => {
            let line = slice(text, line_start(text, at), line_end(text, at));
            let is_odd = line.matches('"').count() % 2 == 1;
            let mut steps = if is_odd { quoted("\"") } else { Vec::new() };
            let end = end_before(text, at);
            steps.push((insert(end, ":"), "write a colon behind the key"));
            steps.push((insert(end, ","), "write a comma behind the entry above"));
            steps
        }
        "extra-comma" => vec![(edit(at, at + 1, ""), "remove the comma")],
        "missing-bracket" => {
            let place = text.len() - text.trim_start_matches(BYTE_ORDER_MARK).len();
            let is_apart = slice(text, place, text.len()).starts_with([' ', '\t']);
            let bracket = first_bracket(text).map(|open| format!("{open}{}", if is_apart { "\n" } else { "" }));
            let step = |bracket: String| (insert(place, &bracket), "write the missing bracket at the start");
            bracket.map(step).into_iter().collect()
        }
        "wrong-bracket" => {
            let open = slice(text, at, text.len()).starts_with('}');
            vec![(
                insert(end_before(text, at), if open { "]" } else { "}" }),
                "close the inner bracket first",
            )]
        }
        "unclosed-bracket" => {
            let close = if slice(text, at, text.len()).starts_with('{') {
                "}"
            } else {
                "]"
            };
            let end = if has_lines { line_end(text, at) } else { text.len() };
            let end = end_before(text, end);
            let gap = if slice(text, at, end).contains('\n') { "\n" } else { "" };
            vec![(
                insert(end, &format!("{gap}{close}")),
                "write the missing bracket at the end",
            )]
        }
        "unclosed-quote" => quoted(slice(text, at, text.len()).get(..1).unwrap_or("\"")),
        _ => Vec::new(),
    }
}

/// Where a quote can be missing on the line of `at`, the best place last.
fn quote_places(text: &str, at: usize) -> Vec<usize> {
    let rest = slice(text, at, line_end(text, at));
    let is_letter = |letter: char| letter.is_alphanumeric() || matches!(letter, '_' | '-' | '$' | '@');
    let word = slice(text, 0, at).trim_end_matches(is_letter).len();
    let mut before_marks = rest.trim_end();
    let mut places = vec![at + before_marks.len()];
    while let Some(shorter) = before_marks.strip_suffix([',', '}', ']']) {
        before_marks = shorter.trim_end();
        places.push(at + before_marks.len());
    }
    if !slice(text, 0, at).trim_end().ends_with(':') {
        places.extend(rest.find(':').map(|colon| at + colon));
    }
    if word < at {
        places.push(word);
    }
    // without its first quote a key takes the next one for it
    let line = line_start(text, at);
    let blanks = skip_blanks(text, line);
    let first = slice(text, line, at)
        .find(is_letter)
        .map_or(blanks, |first| line + first);
    if slice(text, line, first).trim_matches([' ', '\t', '{', ',']).is_empty() {
        places.push(first);
    }
    let colon = slice(text, line, at).find(':').map(|colon| line + colon);
    places.extend(colon);
    places.extend(colon.map(|colon| skip_blanks(text, colon + 1)));
    // the comment behind the text does not belong to it
    let comment = [" //", " /*"].iter().filter_map(|mark| rest.find(mark)).min();
    if let Some(comment) = comment {
        let text = slice(rest, 0, comment).trim_end();
        places.push(at + text.strip_suffix(',').unwrap_or(text).len());
    }
    places
}
