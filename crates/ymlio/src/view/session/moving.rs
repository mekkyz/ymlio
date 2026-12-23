//! Moving through the tree and the text, and searching in them.

use super::{Focus, Session, Tone};
use crate::view::outline::EntryId;
use crate::view::search;

impl Session {
    pub(crate) fn is_open(&self, entry: EntryId) -> bool {
        self.open.contains(&self.outline.entry(entry).identity)
    }

    /// Moves both sides to an entry.
    pub(crate) fn choose(&mut self, entry: EntryId) {
        let entry = self.outline.shown(entry);
        self.open_around(entry);
        self.here = Some(entry).filter(|entry| *entry < self.outline.entries.len());
        self.line = self.outline.lines_of(entry).0;
        self.refresh();
    }

    /// True if something was closed.
    fn open_around(&mut self, entry: EntryId) -> bool {
        let before = self.open.len();
        let around = self.outline.upwards(entry).skip(1);
        self.open.extend(around.map(|id| self.outline.entry(id).identity));
        self.open.len() > before
    }

    /// Keys work at the chosen entry, so the tree has to show it.
    fn show_here(&mut self) {
        if self.here.is_some_and(|here| self.open_around(here)) {
            self.refresh();
        } else {
            self.row = self.row_of_here();
        }
    }

    pub(super) fn choose_identity(&mut self, identity: u64) -> bool {
        let found = self.outline.with_identity(identity);
        if let Some(entry) = found {
            self.choose(entry);
        }
        found.is_some()
    }

    pub(crate) fn go_to_row(&mut self, row: usize) {
        self.row = row.min(self.rows.len().saturating_sub(1));
        if let Some(entry) = self.rows.get(self.row).copied() {
            self.here = Some(entry);
            self.line = self.outline.lines_of(entry).0;
        }
    }

    pub(crate) fn go_to_line(&mut self, line: usize) {
        self.line = line.min(self.outline.line_count().saturating_sub(1));
        self.here = self.outline.at_line(self.line);
        self.show_here();
    }

    pub(crate) fn go_to_place(&mut self, at: usize) {
        self.line = self.outline.line_of(at);
        self.here = self.outline.at_place(at);
        self.show_here();
    }

    /// Both count from 1.
    pub(crate) fn start_at(&mut self, line: usize, column: Option<usize>) {
        let line = line.saturating_sub(1).min(self.outline.line_count().saturating_sub(1));
        match column {
            Some(column) => {
                let letters = self.outline.line(line).char_indices().nth(column.saturating_sub(1));
                let at = letters.map_or(self.outline.line(line).len(), |(at, _)| at);
                self.go_to_place(self.outline.line_start(line) + at);
            }
            None => self.go_to_line(line),
        }
        if let Some(here) = self.here {
            self.choose(here);
            self.line = line;
        }
    }

    /// The row of the chosen entry, or of the closest one around it that is shown.
    pub(super) fn row_of_here(&self) -> usize {
        let Some(here) = self.here else { return 0 };
        let mut around = self.outline.upwards(here);
        around
            .find_map(|id| self.rows.binary_search(&id).ok())
            .unwrap_or_else(|| self.row.min(self.rows.len().saturating_sub(1)))
    }

    pub(crate) fn move_by(&mut self, by: isize) {
        match self.focus {
            Focus::Tree => self.go_to_row(self.row.saturating_add_signed(by)),
            Focus::Text => self.go_to_line(self.line.saturating_add_signed(by)),
        }
    }

    pub(crate) fn change_side(&mut self) {
        match self.focus {
            Focus::Tree => self.focus = Focus::Text,
            Focus::Text => {
                self.focus = Focus::Tree;
                if let Some(here) = self.here {
                    let line = self.line;
                    self.choose(here);
                    self.line = line;
                }
            }
        }
    }

    pub(crate) fn set_open(&mut self, entry: EntryId, is_open: bool) {
        let identity = self.outline.entry(entry).identity;
        if is_open {
            self.open.insert(identity);
        } else {
            self.open.remove(&identity);
        }
        self.refresh();
    }

    /// Opens or closes everything below the chosen entry.
    pub(crate) fn set_all_open(&mut self, is_open: bool) {
        let Some(here) = self.here else { return };
        for id in here..self.outline.entry(here).after {
            let identity = self.outline.entry(id).identity;
            if is_open {
                self.open.insert(identity);
            } else {
                self.open.remove(&identity);
            }
        }
        self.refresh();
    }

    /// Closes the chosen entry, or goes to the one around it.
    pub(crate) fn go_out(&mut self) {
        let Some(here) = self.here else { return };
        if self.outline.entry(here).is_collection() && self.is_open(here) {
            return self.set_open(here, false);
        }
        let parent = self.outline.entry(here).parent;
        if let Some(parent) = parent.filter(|parent| !self.outline.is_hidden(*parent)) {
            self.choose(parent);
        }
    }

    /// Goes to the next or the previous entry in the same map or list.
    pub(crate) fn go_beside(&mut self, is_down: bool) {
        let Some(here) = self.here else { return };
        let beside: Vec<EntryId> = match self.outline.entry(here).parent {
            Some(parent) => self.outline.children(parent).collect(),
            None => (0..self.outline.entries.len())
                .filter(|id| self.outline.entry(*id).is_document())
                .collect(),
        };
        let place = beside.iter().position(|id| *id == here).unwrap_or(0);
        let next = if is_down {
            place.checked_add(1)
        } else {
            place.checked_sub(1)
        };
        if let Some(next) = next.and_then(|next| beside.get(next)) {
            self.choose(*next);
        }
    }

    pub(crate) fn start_finding(&mut self) {
        self.is_finding = true;
        self.focus = Focus::Tree;
        self.find("");
    }

    pub(crate) fn find(&mut self, typed: &str) {
        self.words = search::words_of(typed);
        let mut found = search::find(&self.outline, &self.words);
        self.found_lines = self.lines_with_words();
        let has_capitals = typed.chars().any(char::is_uppercase);
        if has_capitals && found.entries.is_empty() && self.found_lines.is_empty() {
            // the word may be there in another form
            self.words = search::words_of(&typed.to_lowercase());
            found = search::find(&self.outline, &self.words);
            self.found_lines = self.lines_with_words();
        }
        self.found = found.entries;
        if let Some(line) = self.found_lines.first() {
            self.go_to_line(*line);
        }
        self.refresh();
        if let Some(first) = found.first {
            self.go_to_row(self.rows.binary_search(&first).unwrap_or(0));
        }
    }

    pub(super) fn lines_with_words(&self) -> Vec<usize> {
        if !self.outline.entries.is_empty() || self.words.is_empty() {
            return Vec::new();
        }
        let has_all = |line: &usize| {
            self.words
                .iter()
                .all(|word| search::has(self.outline.line(*line), word))
        };
        (0..self.outline.line_count()).filter(has_all).collect()
    }

    pub(crate) fn go_to_found_line(&mut self, is_down: bool) {
        let lines = &self.found_lines;
        let next = if is_down {
            lines.iter().find(|line| **line > self.line).or(lines.first())
        } else {
            lines.iter().rfind(|line| **line < self.line).or(lines.last())
        };
        if let Some(line) = next {
            self.go_to_line(*line);
        }
    }

    /// The words stay marked.
    pub(crate) fn stop_finding(&mut self) {
        self.is_finding = false;
        match self.here {
            Some(here) => self.choose(here),
            None => self.refresh(),
        }
    }

    pub(crate) fn forget_words(&mut self) {
        self.is_finding = false;
        self.words.clear();
        self.found.clear();
        self.found_lines.clear();
        self.refresh();
    }

    pub(crate) fn shows_found(&self) -> bool {
        self.is_finding && !self.words.is_empty()
    }

    /// After the last one comes the first one again.
    pub(crate) fn go_to_next(&mut self, list: &[EntryId], is_down: bool, what: &str) {
        let here = self.here.unwrap_or(0);
        let next = if is_down {
            list.iter().position(|id| *id > here).unwrap_or(0)
        } else {
            let before = list.iter().rposition(|id| *id < here);
            before.unwrap_or_else(|| list.len().saturating_sub(1))
        };
        match list.get(next) {
            Some(id) if self.is_finding => self.go_to_row(self.rows.binary_search(id).unwrap_or(self.row)),
            Some(id) => {
                self.focus = Focus::Tree;
                self.choose(*id);
                self.say(Tone::Information, format!("{what} {} of {}", next + 1, list.len()));
            }
            None => self.say(Tone::Information, format!("no {what} in this file")),
        }
    }

    pub(crate) fn warning(&self, id: EntryId) -> Option<String> {
        let entry = self.outline.entry(id);
        if !entry.is_double {
            return self.trap(id).map(|trap| trap.message.clone());
        }
        let is_same = |other: &EntryId| {
            let found = self.outline.entry(*other);
            *other != id && found.is_double && found.parent == entry.parent && found.name == entry.name
        };
        let same = (0..self.outline.entries.len()).find(is_same);
        let line = same.map_or(1, |same| self.outline.lines_of(same).0 + 1);
        Some(format!(
            "{} is on line {line} too, programs take only one of them, d removes this one",
            entry.name
        ))
    }

    pub(crate) fn go_to_trap(&mut self) {
        let traps = self.trapped.clone();
        self.go_to_next(&traps, true, "trap");
        // a file with only a comment has no entry to choose
        let warning = self.warning(self.here.unwrap_or(0));
        if let (Some((_, text)), Some(warning)) = (self.message.take(), warning) {
            self.say(Tone::Warning, format!("{text}: {warning}"));
        } else if traps.is_empty() {
            self.say(Tone::Information, "no trap in this file");
        }
    }

    pub(super) fn entries_with_traps(&self) -> Vec<EntryId> {
        let mut entries: Vec<_> = self.traps.iter().map(|trap| trap.entry).collect();
        let double = self
            .outline
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.is_double);
        entries.extend(double.map(|(id, _)| id));
        entries.sort_unstable();
        entries.dedup();
        entries
    }

    pub(crate) fn changed_entries(&self) -> Vec<EntryId> {
        let lines = self.difference.marks.iter().map(|(line, _)| *line);
        let mut entries: Vec<_> = lines.filter_map(|line| self.outline.at_line(line)).collect();
        entries.sort_unstable();
        entries.dedup();
        entries
    }
}
