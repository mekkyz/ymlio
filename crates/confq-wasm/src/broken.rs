//! Mistakes and their possible repairs.

use crate::json::{list, object, optional, raw, shown};
use crate::units::Units;
use confq_core::preview::{Preview, Row, Side};
use confq_core::{Problem, Repair, Tree, parse};

/// `None` if the text is valid.
pub(crate) fn first_mistake(tree: &Tree, units: &Units) -> Option<String> {
    let problem = tree.problems().first()?;
    let (message, hint) = match tree.looks_like() {
        Some(words) => (format!("this is not YAML, it looks like {words}"), ""),
        None if tree.needs_to_run() => (
            format!("this template cannot be read before it has run: {}", problem.message),
            "",
        ),
        None => (problem.message.clone(), problem.hint.as_str()),
    };
    let place = problem.place.unwrap_or_else(|| tree.place(0));
    let problem = Problem::new(problem.code, message, hint).at(place);
    Some(explain(tree.text(), units, &problem))
}

/// The place goes from the mistake to the end of its line, at least one character. It can be missing.
pub(crate) fn explain(text: &str, units: &Units, problem: &Problem) -> String {
    let place = problem.place.map(|place| {
        let rest = text.get(place.offset..).unwrap_or_default();
        let length = rest.find(['\n', '\r']).unwrap_or(rest.len());
        let (start, end) = (units.at(place.offset), units.at(place.offset + length));
        let start = start.min(units.at(text.len()).saturating_sub(1));
        [place.line, start, end.max(start + 1)]
    });
    let number = |index: usize| optional(place.and_then(|place| place.get(index).map(usize::to_string)));
    object(&[
        ("line", number(0)),
        ("start", number(1)),
        ("end", number(2)),
        ("message", shown(&problem.message)),
        ("hint", shown(&problem.hint)),
    ])
}

/// The possible repairs of a text, the best one first. Can take seconds for a large text.
pub fn repairs(text: &str) -> String {
    let repairs = parse(text).repairs();
    // skip a repair that reads the same as an earlier one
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
    let units = Units::new(text);
    let causes = repair.causes.iter().map(|cause| explain(text, &units, cause));
    object(&[
        ("causes", list(causes)),
        ("text", raw(&repair.text)),
        ("rows", rows(&Preview::new(text, &repair.text, 1))),
    ])
}

/// Limits for the lines of one repair, and for those next to each other that are all old or all new.
const MOST_ROWS: usize = 24;
const MOST_IN_A_ROW: usize = 3;

/// The lines of a change, `null` between two hunks, and a number where that many lines are left out.
fn rows(preview: &Preview) -> String {
    let mut rows = Vec::new();
    for hunk in &preview.hunks {
        if !rows.is_empty() {
            rows.push(optional(None));
        }
        for run in hunk.rows.chunk_by(|one, two| one.side == two.side) {
            rows.extend(run.iter().take(MOST_IN_A_ROW).map(show_row));
            if run.len() > MOST_IN_A_ROW {
                rows.push((run.len() - MOST_IN_A_ROW).to_string());
            }
        }
    }
    if rows.len() > MOST_ROWS {
        let hidden = rows.len() - MOST_ROWS;
        rows.truncate(MOST_ROWS);
        rows.push(hidden.to_string());
    }
    list(rows)
}

fn show_row(row: &Row) -> String {
    let side = match row.side {
        Side::Same => " ",
        Side::Old => "-",
        Side::New => "+",
    };
    let pieces = row.pieces.iter();
    let pieces = pieces.map(|piece| list([shown(piece.text), piece.is_changed.to_string()]));
    let number = row.old_line.or(row.new_line).unwrap_or_default();
    list([raw(side), number.to_string(), list(pieces)])
}
