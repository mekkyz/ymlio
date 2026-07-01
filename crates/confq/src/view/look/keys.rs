//! The keys that work right now.

use super::Page;
use crate::view::app::Mode;
use crate::view::outline::Holds;
use crate::view::session::Focus;
use crate::view::widgets::Key;
use confq_core::ReadAs;
use crossterm::event::KeyCode;

impl Page<'_, '_> {
    pub(super) fn keys(&self) -> (Vec<Key>, Vec<Key>) {
        let session = self.session;
        let (enter, escape, tab) = (KeyCode::Enter, KeyCode::Esc, KeyCode::Tab);
        let keys = match self.mode {
            Mode::Find { .. } => vec![
                Key::new("↑↓", "next match", KeyCode::Down),
                Key::new("enter", "go there", enter),
                Key::new("esc", "back to where you were", escape),
            ],
            Mode::Value { entry, read_as, .. } => {
                let is_text = session.outline.entry(*entry).holds == Holds::Text && !session.needs_quotes(*entry);
                let other = match read_as {
                    ReadAs::LikeBefore if is_text => "number or true/false",
                    ReadAs::LikeBefore => "make it a text",
                    _ => "as before",
                };
                vec![
                    Key::new("enter", "keep", enter),
                    Key::new("tab", other, tab),
                    Key::new("esc", "leave it", escape),
                ]
            }
            Mode::Add { .. } => vec![Key::new("enter", "add", enter), Key::new("esc", "leave it", escape)],
            Mode::Area(_) => vec![
                Key::with_ctrl("ctrl-s", "keep", 's'),
                Key::new("esc", "leave it", escape),
                Key::with_ctrl("ctrl-z", "undo", 'z').rank(2),
                Key::with_ctrl("ctrl-k", "remove line", 'k').rank(1),
                Key::new("tab", "move in", tab).rank(0),
            ],
            Mode::Leave => vec![
                Key::letter(
                    "s",
                    if session.can_save() {
                        "look at the changes and save"
                    } else {
                        "look at the changes"
                    },
                ),
                Key::letter("x", "leave without them"),
                Key::new("esc", "stay", escape),
            ],
            Mode::Outside(misfits) => vec![
                Key::letter(
                    "r",
                    if misfits.is_empty() {
                        "read it again, make my changes there"
                    } else {
                        "make the others there"
                    },
                ),
                Key::letter("y", "copy the command"),
                Key::new("esc", "back", escape),
            ],
            Mode::Broken { .. } => vec![
                Key::letter("e", "edit again"),
                Key::new("esc", "give up, change nothing", escape),
            ],
            _ if session.outline.problem.is_some() => {
                let mut keys = if session.repairs.is_empty() {
                    vec![Key::letter("i", "repair here")]
                } else {
                    vec![Key::letter("r", "possible repair"), Key::letter("i", "edit here")]
                };
                keys.push(Key::letter("e", "editor"));
                keys.push(Key::new("tab", "other side", tab).rank(1));
                keys.push(Key::letter("/", "find").rank(2));
                keys
            }
            _ => self.keys_to_look(),
        };
        let last = match self.mode {
            Mode::Look => vec![Key::letter("?", "all keys"), Key::letter("q", "quit")],
            _ => Vec::new(),
        };
        (keys, last)
    }

    fn keys_to_look(&self) -> Vec<Key> {
        let session = self.session;
        let entry = session.here.map(|here| session.outline.entry(here));
        let mut keys = Vec::new();
        if let (Some(here), Some(entry)) = (session.here, entry) {
            let is_in_tree = entry.is_collection() && session.focus == Focus::Tree;
            // what only the template knows, and one of two equal keys, cannot be changed
            let can_change = !entry.has_action && !entry.is_double;
            let text = match (is_in_tree, entry.holds) {
                (true, _) if session.is_open(here) => Some("close"),
                (true, _) => Some("open"),
                (false, Holds::Alias) => Some("go there"),
                _ => can_change.then_some("change"),
            };
            keys.extend(text.map(|text| Key::new("enter", text, KeyCode::Enter)));
            if can_change && session.needs_quotes(here) && !entry.is_collection() {
                keys.push(Key::letter("t", "put quotes"));
            }
            if can_change {
                keys.push(Key::letter("i", "edit here").rank(if is_in_tree { 1 } else { 3 }));
                keys.push(Key::letter("e", "editor").rank(0));
            }
            keys.push(Key::letter("a", "add").rank(4));
            if !entry.has_action {
                keys.push(Key::letter("d", "delete").rank(4));
            }
            if is_in_tree && entry.count > 1 && session.outline.has_parts && !session.is_top_of_page {
                keys.push(Key::letter("p", "take apart"));
            }
        } else {
            keys.push(Key::letter("a", "add"));
            keys.push(Key::letter("i", "edit here"));
        }
        keys.push(Key::letter("/", "find"));
        if session.has_steps() {
            keys.push(Key::letter("u", "undo"));
        }
        if session.is_changed() {
            keys.push(Key::letter("s", if session.can_save() { "save" } else { "changes" }));
        }
        keys
    }
}
