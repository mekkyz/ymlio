//! The result of a merge while it is put together.

use super::proof::{Claims, Covered};
use super::side::{Side, Three};
use crate::text::Span;

/// What stands at one place of the result.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Piece {
    /// Lines of one side, or lines that all have.
    Text(String),
    /// Lines with the changes of both sides.
    Woven { text: String, from: Three<Span> },
    /// One side changed the data, the lost one only the layout.
    Layout {
        text: String,
        from: Three<Span>,
        lost: Side,
    },
    /// A conflict. A person has to decide it.
    Undecided { texts: Three<String>, from: Three<Span> },
}

impl Piece {
    /// The text that stands there if the conflicts are decided for one side.
    pub(super) fn text(&self, taken: Side) -> &str {
        match self {
            Piece::Text(text) | Piece::Woven { text, .. } | Piece::Layout { text, .. } => text,
            Piece::Undecided { texts, .. } => texts.as_ref().of(taken),
        }
    }

    fn swapped(self) -> Piece {
        match self {
            Piece::Text(_) => self,
            Piece::Woven { text, from } => Piece::Woven {
                text,
                from: from.swapped(),
            },
            Piece::Layout { text, from, lost } => Piece::Layout {
                text,
                from: from.swapped(),
                lost: lost.other(),
            },
            Piece::Undecided { texts, from } => Piece::Undecided {
                texts: texts.swapped(),
                from: from.swapped(),
            },
        }
    }
}

/// Collects the pieces in their order.
#[derive(Clone, Debug, Default)]
pub(super) struct Writer {
    pub(super) pieces: Vec<Piece>,
    /// The next text stands behind something else on the same line.
    pub(super) is_inline: bool,
    /// Some lines get another indentation.
    pub(super) is_moved: bool,
    /// The places where a side added or removed empty lines, and the result does not have this.
    pub(super) lost_lines: Vec<(Three<Span>, Side)>,
    /// The places where a side has another indentation than the result.
    pub(super) lost_columns: Vec<(Three<Span>, Side)>,
    pub(super) newline: &'static str,
}

/// A state to which a [`Writer`] can go back.
#[derive(Clone, Copy, Debug)]
pub(super) struct Mark {
    pieces: usize,
    lost_lines: usize,
    lost_columns: usize,
    is_inline: bool,
    is_moved: bool,
}

impl Writer {
    pub(super) fn new(newline: &'static str) -> Writer {
        Writer {
            newline,
            ..Writer::default()
        }
    }

    pub(super) fn mark(&self) -> Mark {
        Mark {
            pieces: self.pieces.len(),
            lost_lines: self.lost_lines.len(),
            lost_columns: self.lost_columns.len(),
            is_inline: self.is_inline,
            is_moved: self.is_moved,
        }
    }

    pub(super) fn go_back(&mut self, mark: Mark) {
        self.pieces.truncate(mark.pieces);
        self.lost_lines.truncate(mark.lost_lines);
        self.lost_columns.truncate(mark.lost_columns);
        self.is_inline = mark.is_inline;
        self.is_moved = mark.is_moved;
    }

    /// Adds a piece that ends with its line.
    pub(super) fn push(&mut self, piece: Piece) {
        if !self.is_inline {
            let newline = self.newline;
            match self.pieces.last_mut() {
                Some(Piece::Text(text) | Piece::Woven { text, .. } | Piece::Layout { text, .. }) => {
                    end_line(text, newline);
                }
                Some(Piece::Undecided { texts, .. }) => {
                    let Three { base, ours, theirs } = texts;
                    [base, ours, theirs]
                        .into_iter()
                        .for_each(|text| end_line(text, newline));
                }
                None => {}
            }
        }
        self.is_inline = false;
        self.pieces.push(piece);
    }

    /// Takes over what was written with ours and theirs the other way round.
    pub(super) fn add_swapped(&mut self, other: Writer) {
        let mut pieces = other.pieces.into_iter().map(Piece::swapped);
        if let Some(first) = pieces.next() {
            self.push(first);
        }
        // the lines between the others are right already
        self.pieces.extend(pieces);
        self.is_moved |= other.is_moved;
        for (own, lost) in [
            (&mut self.lost_lines, other.lost_lines),
            (&mut self.lost_columns, other.lost_columns),
        ] {
            own.extend(lost.into_iter().map(|(from, side)| (from.swapped(), side.other())));
        }
    }

    pub(super) fn has_conflicts(&self) -> bool {
        self.pieces.iter().any(|piece| matches!(piece, Piece::Undecided { .. }))
    }

    /// The text with all conflicts decided for one side, and what has to be said about it.
    pub(super) fn decided(&self, taken: Side) -> (String, Claims) {
        let mut text = String::new();
        let mut claims = Claims {
            taken: self.has_conflicts().then_some(taken),
            is_moved: self.is_moved,
            loses_lines: !self.lost_lines.is_empty(),
            ..Claims::default()
        };
        for piece in &self.pieces {
            let start = text.len();
            text.push_str(piece.text(taken));
            let after = Span::new(start, text.len());
            match piece {
                Piece::Text(_) => {}
                Piece::Woven { from, .. } => claims.woven.push(Covered { from: *from, after }),
                Piece::Layout { from, lost, .. } => claims.layout.push((Covered { from: *from, after }, *lost)),
                Piece::Undecided { from, .. } => claims.undecided.push(Covered { from: *from, after }),
            }
        }
        (text, claims)
    }
}

fn end_line(text: &mut String, newline: &str) {
    if !text.is_empty() && !text.ends_with(['\n', '\r']) {
        text.push_str(newline);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflicts_are_decided_for_one_side() {
        let mut writer = Writer::new("\n");
        writer.push(Piece::Text("a: 1".into()));
        let from = Three::new(Span::new(0, 1), Span::new(1, 2), Span::new(2, 3));
        let texts = Three::new("b", "o", "t").map(String::from);
        let mut other = Writer::new("\n");
        other.push(Piece::Undecided { texts, from });
        writer.add_swapped(other);
        writer.push(Piece::Text("c: 1\n".into()));
        let (text, claims) = writer.decided(Side::Ours);
        assert_eq!(text, "a: 1\nt\nc: 1\n");
        let covered = Covered {
            from: from.swapped(),
            after: Span::new(5, 7),
        };
        assert_eq!((claims.taken, claims.undecided), (Some(Side::Ours), vec![covered]));
        assert_eq!(writer.decided(Side::Theirs).0, "a: 1\no\nc: 1\n");
    }

    #[test]
    fn a_writer_goes_back() {
        let mut writer = Writer::new("\n");
        writer.push(Piece::Text("- ".into()));
        writer.is_inline = true;
        let mark = writer.mark();
        writer.push(Piece::Text("a: 1\n".into()));
        writer.is_moved = true;
        writer.go_back(mark);
        writer.push(Piece::Text("b: 1\n".into()));
        assert_eq!(writer.decided(Side::Ours).0, "- b: 1\n");
        assert!(!writer.is_moved);
    }
}
