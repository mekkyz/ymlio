//! What a person gets to read if a file is not valid: the cause in plain words, and a possible repair that was tried.
//! Nothing is ever repaired without the person.

use std::fmt;
use ymlio_core::preview::{Preview, Side};
use ymlio_core::text::visible;
use ymlio_core::{Problem, Repair, Tree};

/// Everything to say about one broken file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Broken {
    /// The file, the line of the cause and one sentence, such as `web.yml:3: a colon is missing after "ports"`.
    pub message: String,
    /// The lines below it. Empty lines divide them.
    pub rows: Vec<Row>,
}

/// One line below the message.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Row {
    /// A sentence.
    Text(String),
    /// A line of the file as it is.
    Old(String),
    /// The same line after the repair.
    New(String),
}

/// So many changes are shown, and so many lines of each.
const MOST_CHANGES: usize = 4;
const MOST_LINES: usize = 2;

/// Explains why a file cannot be read. `None` if its text is valid.
///
/// ```
/// let tree = ymlio_core::parse("name: \"web\nport: 80\n");
/// let broken = ymlio::broken::explain("web.yml", &tree).unwrap();
/// assert_eq!(broken.message, "web.yml:1: the quote \" that opens here is never closed");
/// ```
pub fn explain(name: &str, tree: &Tree) -> Option<Broken> {
    let problem = tree.problems().first()?;
    let repairs = tree.repairs();
    let Some((best, others)) = repairs.split_first() else {
        return Some(without_repair(name, tree, problem));
    };
    let first = best.causes.first().unwrap_or(problem);
    let mut rows = Vec::new();
    if best.causes.len() == 1 {
        rows.push(text(format!("possible repair: {}", first.hint)));
    } else {
        rows.push(text(format!("possible repair of {} mistakes:", best.causes.len())));
        rows.extend(
            best.causes
                .iter()
                .map(|cause| text(format!("{}: {}", sentence(cause), cause.hint))),
        );
    }
    show_changes(&mut rows, tree.text(), best);
    rows.push(text(""));
    rows.push(text("With this change the file can be read. Nothing was written."));
    let line = |problem: &Problem| problem.place.map_or(1, |place| place.line);
    if best.causes.iter().all(|cause| line(cause) != line(problem)) {
        rows.push(text(format!(
            "Reading stopped at line {}: {}.",
            line(problem),
            problem.message
        )));
    }
    for other in others {
        let causes: Vec<String> = other
            .causes
            .iter()
            .map(|cause| format!("{}: {}", sentence(cause), cause.hint))
            .collect();
        rows.push(text(format!("Another possible repair, {}", causes.join(", then "))));
    }
    Some(Broken {
        message: visible(&format!("{name}:{}: {}", line(first), first.message)).into_owned(),
        rows,
    })
}

fn without_repair(name: &str, tree: &Tree, problem: &Problem) -> Broken {
    let what = if tree.is_template() {
        "this template cannot be read"
    } else {
        "this is not valid YAML"
    };
    let line = problem.place.map_or(1, |place| place.line);
    Broken {
        message: visible(&format!("{name}:{line}: {what}: {}", problem.message)).into_owned(),
        rows: vec![text(format!("tip: {}", problem.hint))],
    }
}

fn text(line: impl AsRef<str>) -> Row {
    Row::Text(visible(line.as_ref()).into_owned())
}

fn sentence(cause: &Problem) -> String {
    match cause.place {
        Some(place) => format!("line {}, {}", place.line, cause.message),
        None => cause.message.clone(),
    }
}

fn show_changes(rows: &mut Vec<Row>, old: &str, repair: &Repair) {
    let preview = Preview::new(old, &repair.text, 0);
    let width = old.lines().count().to_string().len();
    for hunk in preview.hunks.iter().take(MOST_CHANGES) {
        for side in [Side::Old, Side::New] {
            for row in hunk.rows.iter().filter(|row| row.side == side).take(MOST_LINES) {
                let number = row.old_line.or(row.new_line).unwrap_or_default();
                let shown = format!(
                    "{number:width$} | {}",
                    shown_line(row.pieces.iter().map(|piece| (piece.text, piece.is_changed)))
                );
                match side {
                    Side::Old => rows.push(Row::Old(shown)),
                    // a line without any text was taken out
                    _ if row.pieces.iter().all(|piece| piece.text.trim().is_empty()) => {}
                    _ => rows.push(Row::New(shown)),
                }
            }
        }
        let hidden = hunk.old.len().max(hunk.new.len()).saturating_sub(MOST_LINES);
        if hidden > 0 {
            rows.push(text(format!("and {hidden} more below in the same way")));
        }
    }
    let hidden = preview.hunks.len().saturating_sub(MOST_CHANGES);
    if hidden > 0 {
        rows.push(text(format!("and {hidden} more places in the file")));
    }
}

/// A line that fits on the screen. If it is too long, the part around the change is shown.
fn shown_line<'text>(pieces: impl Iterator<Item = (&'text str, bool)>) -> String {
    const LONGEST: usize = 100;
    const BEFORE: usize = 40;
    let pieces: Vec<(&str, bool)> = pieces.collect();
    let whole: String = pieces.iter().map(|(text, _)| *text).collect();
    let length = whole.chars().count();
    if length <= LONGEST {
        return visible(&whole).into_owned();
    }
    let unchanged = pieces.iter().take_while(|(_, is_changed)| !is_changed);
    let change = unchanged.map(|(text, _)| text.chars().count()).sum::<usize>();
    let start = change.saturating_sub(BEFORE).min(length - LONGEST);
    let part: String = whole.chars().skip(start).take(LONGEST).collect();
    let (before, behind) = (
        if start > 0 { "\u{2026}" } else { "" },
        if start + LONGEST < length { "\u{2026}" } else { "" },
    );
    format!("{before}{}{behind}", visible(&part))
}

impl fmt::Display for Row {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Row::Text(text) if text.is_empty() => Ok(()),
            Row::Text(text) => write!(formatter, "  {text}"),
            Row::Old(line) => write!(formatter, "  - {line}"),
            Row::New(line) => write!(formatter, "  + {line}"),
        }
    }
}

impl fmt::Display for Broken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(formatter, "{}", self.message)?;
        for row in &self.rows {
            write!(formatter, "\n{row}")?;
        }
        Ok(())
    }
}
