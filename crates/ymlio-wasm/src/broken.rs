//! The cause of a broken text and its possible repairs.

use crate::json::{list, object, optional, raw, shown};
use crate::units::Units;
use ymlio_core::preview::{Preview, Side};
use ymlio_core::{Problem, Repair, Tree, parse};

/// Says why a text cannot be read, `None` if it is valid.
pub(crate) fn explain(tree: &Tree, units: &Units) -> Option<String> {
    let problem = tree.problems().first()?;
    let (message, hint) = match tree.looks_like() {
        Some(words) => (format!("this is no YAML, it looks like {words}"), ""),
        None if tree.is_template() => {
            let message = format!(
                "without its actions, this template is not valid YAML: {}",
                problem.message
            );
            (message, problem.hint.as_str())
        }
        None => (problem.message.clone(), problem.hint.as_str()),
    };
    let start = units.at(problem.place.map_or(0, |place| place.offset));
    Some(object(&[
        ("line", line(problem).to_string()),
        ("start", start.to_string()),
        ("message", shown(&message)),
        ("hint", shown(hint)),
    ]))
}

/// The possible repairs of a text, the best one first. Looking for them can take some seconds in a large text.
pub fn repairs(text: &str) -> String {
    let repairs = parse(text).repairs();
    // a repair with the same words says nothing new
    let mut known: Vec<Vec<(usize, &str, &str)>> = Vec::new();
    let mut different = Vec::new();
    for repair in &repairs {
        let words = repair.causes.iter();
        let words: Vec<_> = words
            .map(|cause| (line(cause), cause.message.as_str(), cause.hint.as_str()))
            .collect();
        if !known.contains(&words) {
            known.push(words);
            different.push(show(text, repair));
        }
    }
    list(different)
}

fn line(problem: &Problem) -> usize {
    problem.place.map_or(1, |place| place.line)
}

fn show(text: &str, repair: &Repair) -> String {
    let causes = repair.causes.iter().map(|cause| {
        object(&[
            ("line", line(cause).to_string()),
            ("message", shown(&cause.message)),
            ("hint", shown(&cause.hint)),
        ])
    });
    object(&[
        ("causes", list(causes)),
        ("text", raw(&repair.text)),
        ("rows", rows(&Preview::new(text, &repair.text, 1))),
    ])
}

/// So many lines of a change are shown.
const MOST_ROWS: usize = 60;

/// The lines of a change, with `null` between two places, and at the end the number of hidden lines if there are any.
pub(crate) fn rows(preview: &Preview) -> String {
    let mut rows = Vec::new();
    for hunk in &preview.hunks {
        if !rows.is_empty() {
            rows.push(optional(None));
        }
        rows.extend(hunk.rows.iter().map(|row| {
            let side = match row.side {
                Side::Same => " ",
                Side::Old => "-",
                Side::New => "+",
            };
            let pieces = row.pieces.iter();
            let pieces = pieces.map(|piece| list([shown(piece.text), piece.is_changed.to_string()]));
            let number = row.old_line.or(row.new_line).unwrap_or_default();
            list([raw(side), number.to_string(), list(pieces)])
        }));
    }
    if rows.len() > MOST_ROWS {
        let hidden = rows.len() - MOST_ROWS;
        rows.truncate(MOST_ROWS);
        rows.push(hidden.to_string());
    }
    list(rows)
}
