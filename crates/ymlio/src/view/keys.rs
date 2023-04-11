//! The page with all keys.

use super::look::Layout;
use super::pen::Pen;
use super::theme::Theme;
use super::widgets::{Key, foot};
use crossterm::event::KeyCode;

type Group = (&'static str, &'static [(&'static str, &'static str)]);

const LEFT: &[Group] = &[
    (
        "look around",
        &[
            ("↑ ↓  j k", "one line"),
            ("→ ←", "open, close, go up"),
            ("space", "open or close"),
            ("+  -", "open, close all below"),
            ("J  K", "next, previous beside"),
            ("g  G", "top, end"),
            ("tab", "tree or text"),
            ("→ ←", "in the text: sideways"),
            ("ctrl-d  -u", "half a page"),
        ],
    ),
    (
        "find",
        &[
            ("/", "names, values, comments"),
            ("n  N", "next, previous match"),
            ("w", "next trap: no, 3.10 ..."),
            ("c", "next change"),
            ("esc", "end the search"),
        ],
    ),
];

const RIGHT: &[Group] = &[
    (
        "change",
        &[
            ("enter", "change a value"),
            ("i", "edit this part here"),
            ("e", "edit it in $EDITOR"),
            ("a", "add an entry"),
            ("d", "delete it"),
            ("t", "a text, with quotes"),
            ("u  U", "undo, redo"),
            ("r", "possible repair"),
        ],
    ),
    (
        "more",
        &[
            ("p", "take apart into files"),
            ("h", "older values from git"),
            ("y  Y", "copy path, value"),
            ("s", "look at it, then save"),
            ("ctrl-l", "draw all again"),
            ("q", "quit"),
        ],
    ),
];

const NAMES: u16 = 14;

pub(super) fn draw(
    pen: &mut Pen,
    theme: &Theme,
    layout: &mut Layout,
    top: &mut usize,
    (width, height): (u16, u16),
) -> Option<(u16, u16)> {
    pen.fill(0..width, 0, theme.bar);
    pen.put(1, 0, width, "all keys", theme.accent.patch(theme.bar));
    if width >= 60 {
        let text = "the mouse works too, with shift it marks text";
        pen.put_right(12, 0, width - 1, text, theme.faint.patch(theme.bar));
    }
    let is_wide = width >= 76;
    let middle = (width / 2).min(50);
    let size = |groups: &[Group]| groups.iter().map(|(_, keys)| keys.len() + 2).sum::<usize>();
    let lines = if is_wide {
        size(LEFT).max(size(RIGHT))
    } else {
        size(LEFT) + size(RIGHT)
    };
    let room = usize::from(height - 3);
    *top = (*top).min(lines.saturating_sub(room));
    let mut column = |groups: &[Group], x: u16, right: u16, first: usize| {
        let mut line = first;
        let mut write = |line: usize, key: &str, text: &str, is_title: bool| {
            let Some(row) = line.checked_sub(*top).filter(|row| *row < room) else {
                return;
            };
            let y = 1 + u16::try_from(row).unwrap_or(0);
            let style = if is_title { theme.faint } else { theme.accent };
            pen.put(x, y, right, key, style);
            pen.put(x + NAMES, y, right, text, theme.base);
        };
        for (title, keys) in groups {
            write(line + 1, title, "", true);
            line += 2;
            for (key, text) in *keys {
                write(line, &format!("  {key}"), text, false);
                line += 1;
            }
        }
        line
    };
    if is_wide {
        column(LEFT, 1, middle + 1, 0);
        column(RIGHT, middle + 3, width, 0);
    } else {
        let next = column(LEFT, 1, width, 0);
        column(RIGHT, 1, width, next);
    }
    if lines > *top + room {
        pen.put(1, height - 2, width, "more below ↓", theme.faint);
    }
    let keys = vec![
        Key::new("esc", "close", KeyCode::Esc),
        Key::new("↑↓", "scroll", KeyCode::Down),
    ];
    foot(pen, theme, layout, height - 1, width, keys, &[]);
    None
}
