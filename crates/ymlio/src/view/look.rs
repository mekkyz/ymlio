//! The main page: the tree, the text, and what is asked in front of them.

use super::app::Mode;
use super::area::Area;
use super::engine::Draft;
use super::field::Field;
use super::outline::{Class, EntryId, Holds, Outline};
use super::pen::{Pen, clean, columns, width, width16, wrap};
use super::search::hits;
use super::session::{Focus, Session, Tone};
use super::theme::{Depth, Theme};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui_core::style::{Modifier, Style};
use std::ops::Range;
use std::time::Instant;
use ymlio_core::ReadAs;

/// The columns that the text needs at least, and the ones that the tree needs.
const LEAST_TEXT: u16 = 24;
pub(super) const LEAST_TREE: u16 = 16;
/// A wider tree is mostly empty, so only the person makes it wider.
const USUAL_TREE: u16 = 48;
const DETAILS: u16 = 12;

/// Where everything stands on the screen, for the mouse and for moving by a page.
#[derive(Default)]
pub(super) struct Layout {
    pub(super) tree: Range<u16>,
    pub(super) text: Range<u16>,
    /// The rows of the tree.
    pub(super) body: Range<u16>,
    pub(super) text_rows: u16,
    pub(super) tree_top: usize,
    pub(super) text_top: usize,
    pub(super) text_left: usize,
    /// Set by dragging the line between the two sides.
    pub(super) tree_width: Option<u16>,
    pub(super) is_dragged: bool,
    pub(super) has_details: bool,
    pub(super) crumbs: Vec<(Range<u16>, EntryId)>,
    /// The keys in the last line, which can be clicked.
    pub(super) foot: Vec<(Range<u16>, KeyEvent)>,
    pub(super) foot_row: u16,
    pub(super) clicked: Option<(Instant, EntryId)>,
    /// Where the hidden cursor waits, for programs that follow it, such as a magnifier.
    pub(super) rest: (u16, u16),
}

impl Layout {
    /// How far a page key goes.
    pub(super) fn page(&self) -> usize {
        usize::from(self.text_rows).saturating_sub(2).max(1)
    }

    pub(super) fn scroll_sideways(&mut self, by: isize) {
        self.text_left = self.text_left.saturating_add_signed(by);
    }

    /// Stops at the end of the longest line on the screen.
    fn keep_column(&mut self, outline: &Outline) {
        // the letters of a very long line are not counted
        const LONG: usize = 10_000;
        let size = |line: usize| match outline.line(line) {
            text if text.len() > LONG => text.len(),
            text => width(text),
        };
        let last = (self.text_top + usize::from(self.text_rows)).min(outline.line_count());
        let longest = (self.text_top..last).map(size).max().unwrap_or(0);
        let digits = outline.line_count().to_string().len().max(3);
        let room = self.text.len().saturating_sub(digits + 4);
        self.text_left = self.text_left.min(longest.saturating_sub(room));
    }

    /// Moves the text so that a line is on the screen, with some lines around it.
    fn keep_line(&mut self, line: usize, total: usize) {
        self.text_top = keep(self.text_top, line, usize::from(self.text_rows), total);
    }
}

fn keep(top: usize, line: usize, height: usize, total: usize) -> usize {
    let edge = 3.min(height / 3);
    let top = if line < top + edge {
        line.saturating_sub(edge)
    } else if line + edge >= top + height {
        (line + edge + 1).saturating_sub(height)
    } else {
        top
    };
    top.min(total.saturating_sub(height))
}

/// The first row of a list, so that the chosen one is on the screen.
pub(super) fn first_row(top: usize, chosen: usize, room: usize, total: usize) -> usize {
    let top = top.min(chosen).min(total.saturating_sub(room));
    top.max((chosen + 1).saturating_sub(room))
}

/// The piece of a line that is on the screen, with so much around it that words at its edges are still found.
fn part_on_screen(text: &str, left: usize, room: u16, words: &[String]) -> Range<usize> {
    let more = words.iter().map(|word| word.chars().count()).max().unwrap_or(0);
    let mut places = text.char_indices().map(|(at, _)| at);
    // a letter needs at most four columns, as a tab does, and at least none
    let start = places.nth((left / 4).saturating_sub(more)).unwrap_or(text.len());
    let letters = left + usize::from(room) + 2 * more;
    let end = places.nth(letters).unwrap_or(text.len());
    start..end
}

/// What everything on the page needs to draw itself.
struct Page<'a, 'b> {
    pen: &'a mut Pen<'b>,
    theme: &'a Theme,
    session: &'a Session,
    mode: &'a Mode,
    width: u16,
    height: u16,
}

type Cursor = Option<(u16, u16)>;

pub(super) fn draw(
    pen: &mut Pen,
    theme: &Theme,
    layout: &mut Layout,
    session: &Session,
    mode: &Mode,
    (width, height): (u16, u16),
) -> Cursor {
    let usual = (u32::from(width) * 38 / 100).min(u32::from(USUAL_TREE));
    let tree = layout.tree_width.unwrap_or(u16::try_from(usual).unwrap_or(USUAL_TREE));
    let tree = tree.min(width - LEAST_TEXT).max(LEAST_TREE);
    layout.tree = 0..tree;
    layout.text = tree + 1..width;
    layout.has_details = height >= 30 && width >= 100;
    let end = height - 2;
    let details = end - if layout.has_details { DETAILS } else { 0 };
    layout.body = 1..details;
    layout.text_rows = end - 1;
    let mut page = Page {
        pen,
        theme,
        session,
        mode,
        width,
        height,
    };
    for y in 1..end {
        page.pen.set(tree, y, '│', theme.faint);
    }
    page.head(layout);
    page.tree(layout);
    if layout.has_details {
        page.details(layout, details..end);
    }
    let in_text = page.text(layout);
    layout.rest = match session.focus {
        Focus::Tree => (
            0,
            layout.body.start + u16::try_from(session.row - layout.tree_top).unwrap_or(0),
        ),
        Focus::Text => {
            let row = session.line.saturating_sub(layout.text_top);
            (layout.text.start, 1 + u16::try_from(row).unwrap_or(0))
        }
    };
    let in_status = page.status(end);
    let (keys, last) = page.keys();
    foot(page.pen, theme, layout, height - 1, width, keys, &last);
    let in_box = page.question(layout);
    in_box.or(in_status).or(in_text)
}

/// Writes the keys that work now into the last line.
pub(super) fn foot(
    pen: &mut Pen,
    theme: &Theme,
    layout: &mut Layout,
    y: u16,
    width: u16,
    mut keys: Vec<Key>,
    last: &[Key],
) {
    let size = |keys: &[Key]| keys.iter().map(|key| key.size()).sum::<usize>();
    while size(&keys) + size(last) > usize::from(width) && keys.len() > 1 {
        // the first one with the lowest rank goes, the page with all keys still has it
        let rank = keys.iter().map(|key| key.rank).min();
        let place = keys.iter().rposition(|key| Some(key.rank) == rank);
        keys.remove(place.unwrap_or(0));
    }
    pen.fill(0..width, y, theme.bar);
    layout.foot.clear();
    layout.foot_row = y;
    let start_of_last = width.saturating_sub(u16::try_from(size(last)).unwrap_or(0));
    let mut x = 1;
    for (number, key) in keys.iter().chain(last).enumerate() {
        if number == keys.len() {
            x = start_of_last.max(x);
        }
        let start = x;
        x = pen.put(x, y, width, key.name, theme.accent.patch(theme.bar));
        x = pen.put(x + 1, y, width, key.text, theme.faint.patch(theme.bar));
        layout.foot.push((start..x, key.event));
        x += 2;
    }
}

/// A key in the last line.
pub(super) struct Key {
    name: &'static str,
    text: &'static str,
    event: KeyEvent,
    /// Keys with a low one go first if there is no room.
    rank: u8,
}

impl Key {
    pub(super) fn new(name: &'static str, text: &'static str, code: KeyCode) -> Key {
        Key {
            name,
            text,
            event: KeyEvent::new(code, KeyModifiers::NONE),
            rank: 5,
        }
    }

    pub(super) fn letter(name: &'static str, text: &'static str) -> Key {
        let letter = name.chars().next().unwrap_or(' ');
        Key::new(name, text, KeyCode::Char(letter))
    }

    pub(super) fn rank(self, rank: u8) -> Key {
        Key { rank, ..self }
    }

    fn with_ctrl(name: &'static str, text: &'static str, letter: char) -> Key {
        Key {
            event: KeyEvent::new(KeyCode::Char(letter), KeyModifiers::CONTROL),
            ..Key::new(name, text, KeyCode::Null)
        }
    }

    fn size(&self) -> usize {
        width(self.name) + width(self.text) + 3
    }
}

fn value_style(theme: &Theme, holds: Holds) -> Style {
    match holds {
        Holds::Text | Holds::Date => theme.text,
        Holds::Number => theme.number,
        Holds::Switch | Holds::Nothing => theme.word,
        Holds::Alias => theme.alias,
        Holds::Map | Holds::List => theme.base,
    }
}

pub(super) fn class_style(theme: &Theme, class: Class) -> Style {
    match class {
        Class::Key => theme.key,
        Class::Comment => theme.comment,
        Class::Anchor => theme.alias,
        Class::Template => theme.word,
        Class::Value(holds) => value_style(theme, holds),
    }
}

fn sign_style(theme: &Theme, sign: char) -> Style {
    match sign {
        '-' => theme.error,
        '+' => theme.good,
        _ => theme.warning,
    }
}

/// A line of a file with its colours.
pub(super) struct FileLine<'a> {
    pub(super) outline: &'a Outline,
    pub(super) line: usize,
    pub(super) background: Style,
    /// How many columns are hidden on the left.
    pub(super) left: usize,
    /// Pieces that are marked, with their style.
    pub(super) marked: Vec<(Range<usize>, Style)>,
}

impl FileLine<'_> {
    /// Draws the line and returns the next column.
    pub(super) fn draw(&self, pen: &mut Pen, theme: &Theme, x: u16, y: u16, right: u16) -> u16 {
        let start = self.outline.line_start(self.line);
        let text = self.outline.line(self.line);
        let mut runs = self.outline.runs_of_line(self.line).peekable();
        let mut skipped = 0;
        let mut at = x;
        for (place, character) in text.char_indices() {
            let needed = columns(character);
            if skipped < self.left {
                skipped += usize::from(needed);
                continue;
            }
            if at.saturating_add(needed) > right {
                pen.set(right - 1, y, '…', theme.faint.patch(self.background));
                return right;
            }
            let byte = start + place;
            while runs.next_if(|run| run.end <= byte).is_some() {}
            let run = runs.peek().filter(|run| run.start <= byte);
            let style = run.map_or(theme.faint, |run| class_style(theme, run.class));
            let marked = self.marked.iter().filter(|(range, _)| range.contains(&place));
            let style = marked.fold(theme.on(style, self.background), |style, (_, mark)| style.patch(*mark));
            pen.set(at, y, character, style);
            at += needed;
        }
        if self.left > 0 && !text.is_empty() {
            pen.set(x, y, '…', theme.faint.patch(self.background));
        }
        at
    }
}

impl Page<'_, '_> {
    fn outline(&self) -> &Outline {
        &self.session.outline
    }

    // ---- the first line

    fn head(&mut self, layout: &mut Layout) {
        let (theme, session) = (self.theme, self.session);
        self.pen.fill(0..self.width, 0, theme.bar);
        let mut right: Vec<(String, Style)> = Vec::new();
        if let Some(line) = session.problem_place() {
            right.push((format!("mistake in line {}", line + 1), theme.error));
        }
        if session.is_changed() {
            right.push((count(session.difference.lines, "line", "changed"), theme.warning));
        }
        if session.is_changed_outside {
            right.push(("changed outside".into(), theme.error));
        }
        match session.trapped.len() {
            0 => {}
            1 => right.push(("1 trap".into(), theme.warning)),
            traps => right.push((format!("{traps} traps"), theme.warning)),
        }
        if self.outline().is_template {
            right.push(("template".into(), theme.word));
        }
        let lines = self.outline().line_count();
        right.push((
            if lines == 1 {
                "1 line".into()
            } else {
                format!("{lines} lines")
            },
            theme.faint,
        ));
        let size: usize = right.iter().map(|(text, _)| width(text) + 3).sum();
        let edge = self.width.saturating_sub(u16::try_from(size + 1).unwrap_or(u16::MAX));
        let mut x = self.pen.put(1, 0, edge, &session.name, theme.accent.patch(theme.bar));
        x = self.crumbs(layout, x, edge);
        x = x.max(edge);
        for (text, style) in right {
            x = self
                .pen
                .put(x, 0, self.width, &format!("   {text}"), style.patch(theme.bar));
        }
    }

    /// The path of the chosen entry. Every step of it can be clicked.
    fn crumbs(&mut self, layout: &mut Layout, start: u16, edge: u16) -> u16 {
        const BETWEEN: &str = " › ";
        let (theme, outline) = (self.theme, &self.session.outline);
        layout.crumbs.clear();
        let around = self.session.here.into_iter().flat_map(|here| outline.upwards(here));
        let mut steps: Vec<_> = around
            .filter(|id| !outline.is_hidden(*id))
            .map(|id| (id, outline.name(id)))
            .collect();
        steps.reverse();
        let faint = theme.faint.patch(theme.bar);
        let mut x = start;
        let needed = |steps: &[(EntryId, String)]| steps.iter().map(|(_, name)| width(name) + 3).sum::<usize>();
        let room = usize::from(edge.saturating_sub(x));
        if needed(&steps) > room {
            while steps.len() > 1 && needed(&steps) + 4 > room {
                steps.remove(0);
            }
            x = self.pen.put(x, 0, edge, " › …", faint);
        }
        let last = steps.len().saturating_sub(1);
        for (number, (id, name)) in steps.iter().enumerate() {
            x = self.pen.put(x, 0, edge, BETWEEN, faint);
            let start = x;
            let style = if number == last {
                theme.base.add_modifier(Modifier::BOLD)
            } else {
                theme.base
            };
            x = self.pen.put(x, 0, edge, name, style.patch(theme.bar));
            layout.crumbs.push((start..x, *id));
        }
        x
    }

    // ---- the tree

    fn tree(&mut self, layout: &mut Layout) {
        let session = self.session;
        let height = layout.body.len();
        layout.tree_top = first_row(layout.tree_top, session.row, height, session.rows.len());
        let right = layout.tree.end - 1;
        if session.shows_found() && session.found.is_empty() && session.found_lines.is_empty() {
            self.pen
                .put(1, layout.body.start, right, "nothing found", self.theme.faint);
            return;
        }
        if session.outline.entries.is_empty() {
            let (start, faint) = (layout.body.start, self.theme.faint);
            let text = if session.outline.problem.is_some() {
                "nothing can be read"
            } else if session.outline.text.trim().is_empty() {
                "the file is empty"
            } else {
                "only comments in this file"
            };
            self.pen.put(1, start, right, text, faint);
            if session.outline.problem.is_none() {
                self.pen.put(1, start + 1, right, "a adds the first entry", faint);
            }
            return;
        }
        let rows = session.rows.iter().enumerate().skip(layout.tree_top);
        let mut next = layout.body.start;
        for ((number, id), y) in rows.zip(layout.body.clone()) {
            self.row(*id, number == session.row, y, right);
            next = y + 1;
        }
        let hidden = session.rows.len().saturating_sub(layout.tree_top + height);
        if hidden > 0 && session.row + 1 < layout.tree_top + height {
            let text = format!(" {hidden} more ↓ ");
            self.pen
                .put_right(0, layout.body.end - 1, right - 1, &text, self.theme.faint);
        }
        if let Some(line) = session.problem_place().filter(|_| next < layout.body.end) {
            let text = format!("only sure above line {}", line + 1);
            self.pen.put(1, next, right, &text, self.theme.error);
        }
    }

    fn row(&mut self, id: EntryId, is_chosen: bool, y: u16, right: u16) {
        let (theme, session, outline) = (self.theme, self.session, &self.session.outline);
        let entry = outline.entry(id);
        let background = match (is_chosen, session.focus) {
            (false, _) => Style::new(),
            (true, Focus::Tree) => theme.chosen,
            (true, Focus::Text) => theme.chosen_beside,
        };
        if is_chosen {
            self.pen.fill(0..right + 1, y, background);
            self.pen.set(0, y, '▌', theme.on(theme.accent, background));
        }
        // a very deep entry still shows its name
        let level = entry
            .depth
            .saturating_sub(usize::from(!outline.has_several_documents()));
        let deepest = usize::from(right.saturating_sub(10)) / 2;
        let mut x = 1 + 2 * u16::try_from(level.min(deepest)).unwrap_or(0);
        let is_open = session.is_open(id) || session.shows_found();
        if entry.is_collection() && entry.count > 0 {
            let arrow = if is_open { '▾' } else { '▸' };
            self.pen.set(x, y, arrow, theme.on(theme.faint, background));
        }
        x += 2;
        let trap = session.trap(id);
        let name_style = match (entry.key.is_some(), entry.is_double, entry.is_collection()) {
            (_, true, _) => theme.warning,
            (true, _, true) => theme.key.add_modifier(Modifier::BOLD),
            (true, _, false) => theme.key,
            (false, ..) if entry.is_document() => theme.key.add_modifier(Modifier::BOLD),
            (false, ..) => theme.faint,
        };
        x = self.with_hits(x, y, right - 1, &outline.name(id), theme.on(name_style, background));
        let shows_content = !(entry.is_collection() && is_open && entry.count > 0);
        if entry.is_double {
            self.pen
                .put(x + 2, y, right - 1, "twice", theme.on(theme.warning, background));
        } else if shows_content && !entry.is_document() {
            let room = usize::from(right.saturating_sub(x + 3));
            let style = if entry.is_collection() {
                theme.faint
            } else if trap.is_some() {
                theme.warning
            } else if entry.has_action {
                theme.word
            } else {
                value_style(theme, entry.holds)
            };
            if room > 3 {
                self.with_hits(
                    x + 2,
                    y,
                    right - 1,
                    &outline.summary(id, room),
                    theme.on(style, background),
                );
            }
        } else if entry.is_document() && !entry.is_collection() {
            let room = usize::from(right.saturating_sub(x + 3));
            let style = theme.on(value_style(theme, entry.holds), background);
            self.with_hits(x + 2, y, right - 1, &outline.summary(id, room), style);
        } else if entry.key.is_none()
            && !entry.is_document()
            && let Some(title) = outline.title(id)
        {
            self.pen
                .put(x + 2, y, right - 1, &title, theme.on(theme.faint, background));
        }
        let (first, last) = outline.lines_of(id);
        let sign = session.mark(first, if shows_content { last } else { first });
        if let Some(sign) = sign {
            let shown = if theme.depth == Depth::None { sign } else { '●' };
            self.pen
                .set(right, y, shown, theme.on(sign_style(theme, sign), background));
        } else if trap.is_some() || entry.is_double {
            self.pen.set(right, y, '!', theme.on(theme.warning, background));
        }
    }

    /// Writes a text with the words of the search marked.
    fn with_hits(&mut self, x: u16, y: u16, right: u16, text: &str, style: Style) -> u16 {
        let end = self.pen.put(x, y, right, text, style);
        let seen = part_on_screen(text, 0, right.saturating_sub(x), &self.session.words);
        for hit in hits(text.get(seen).unwrap_or_default(), &self.session.words) {
            let before = width16(text.get(..hit.start).unwrap_or_default());
            let size = width16(text.get(hit).unwrap_or_default());
            let start = x.saturating_add(before).min(end);
            self.pen
                .fill(start..start.saturating_add(size).min(end), y, self.theme.hit);
        }
        end
    }

    // ---- the text

    /// The number of a line with its signs. Returns the column where the line starts.
    fn gutter(
        &mut self,
        layout: &Layout,
        y: u16,
        number: usize,
        sign: Option<char>,
        is_part: bool,
        back: Style,
    ) -> u16 {
        let theme = self.theme;
        let x = layout.text.start;
        if let Some(sign) = sign {
            let shown = match (sign, theme.depth) {
                ('×', _) | (_, Depth::None) => sign,
                _ => '▎',
            };
            let style = if sign == '×' {
                theme.error
            } else {
                sign_style(theme, sign)
            };
            self.pen.set(x, y, shown, style.patch(back));
        }
        let digits = self.outline().line_count().to_string().len().max(3);
        let style = if is_part { theme.base } else { theme.faint };
        let number = format!("{number:>digits$}");
        let x = self.pen.put(x + 1, y, layout.text.end, &number, theme.on(style, back));
        if is_part {
            self.pen.set(x + 1, y, '┃', theme.on(theme.accent, back));
        }
        x + 3
    }

    fn text(&mut self, layout: &mut Layout) -> Cursor {
        if let Mode::Area(area) = self.mode {
            return self.area(layout, area);
        }
        let session = self.session;
        let total = session.outline.line_count();
        let height = usize::from(layout.text_rows);
        let part = session.here.map(|here| session.outline.lines_of(here));
        match part.filter(|_| session.focus == Focus::Tree) {
            Some((first, last)) if first >= layout.text_top && last < layout.text_top + height => {}
            // a long part starts near the top, a short one stands in the upper third
            Some((first, last)) if last + 1 - first >= height => layout.text_top = first.saturating_sub(2),
            Some((first, last)) => {
                let above = (height - (last + 1 - first)) / 3;
                layout.text_top = first.saturating_sub(above);
                layout.keep_line(first, total);
            }
            None => layout.keep_line(session.line, total),
        }
        layout.text_top = layout.text_top.min(total.saturating_sub(1));
        layout.keep_column(&session.outline);
        let draft = match (self.mode, &session.draft) {
            (Mode::Value { .. } | Mode::Add { .. }, Some(Ok(draft))) => Some(draft),
            _ => None,
        };
        if let Some(draft) = draft
            && draft.first >= layout.text_top + height.saturating_sub(5)
        {
            layout.text_top = (draft.first + 6).saturating_sub(height);
        }
        let end = layout.text_rows + 1;
        let mut y = 1;
        let mut line = layout.text_top;
        while y < end && line < total.max(draft.map_or(0, |draft| draft.first + 1)) {
            if let Some(draft) = draft.filter(|draft| draft.first == line) {
                y = self.draft(layout, draft, y, end);
                line += draft.old_lines;
                if draft.old_lines > 0 {
                    continue;
                }
            }
            if y >= end || line >= total {
                break;
            }
            let is_here = line == session.line && session.focus == Focus::Text;
            let is_part = part.is_some_and(|(first, last)| (first..=last).contains(&line));
            y = self.file_line(layout, line, y, is_here, is_part, end);
            line += 1;
        }
        None
    }

    fn file_line(&mut self, layout: &Layout, line: usize, y: u16, is_here: bool, is_part: bool, end: u16) -> u16 {
        let (theme, session) = (self.theme, self.session);
        let background = if is_here { theme.chosen } else { Style::new() };
        if is_here {
            self.pen.fill(layout.text.clone(), y, background);
        }
        let is_wrong = session.problem_place() == Some(line);
        let sign = if is_wrong { Some('×') } else { session.mark(line, line) };
        let x = self.gutter(layout, y, line + 1, sign, is_part, background);
        let start = session.outline.line_start(line);
        let text = session.outline.line(line);
        let trapped = theme.warning.add_modifier(Modifier::UNDERLINED);
        let in_line = |range: Range<usize>| {
            let range = range.start.max(start)..range.end.min(start + text.len());
            (range.start < range.end).then(|| range.start - start..range.end - start)
        };
        // a line can have millions of letters, and only a few of them are on the screen
        let room = layout.text.end.saturating_sub(x);
        let seen = part_on_screen(text, layout.text_left, room, &session.words);
        let first_trap = session.traps.partition_point(|trap| trap.end <= start + seen.start);
        let traps = session.traps.iter().skip(first_trap);
        let traps = traps.take_while(|trap| trap.start < start + seen.end);
        let mut marked: Vec<_> = traps
            .filter_map(|trap| Some((in_line(trap.start..trap.end)?, trapped)))
            .collect();
        let found = hits(text.get(seen.clone()).unwrap_or_default(), &session.words);
        let found = found
            .into_iter()
            .map(|hit| hit.start + seen.start..hit.end + seen.start);
        marked.extend(found.map(|hit| (hit, theme.hit)));
        FileLine {
            outline: &session.outline,
            line,
            background,
            left: layout.text_left,
            marked,
        }
        .draw(self.pen, theme, x, y, layout.text.end);
        match &session.outline.problem {
            Some(problem) if is_wrong => {
                let repair = session.repair_in_words();
                // the repair says better what to do
                let hint = Some(&problem.hint).filter(|hint| !hint.is_empty() && repair.is_none());
                let hint = hint.map(|hint| format!(", {hint}")).unwrap_or_default();
                let text = clean(&format!("{}{hint}", problem.message));
                if let Some(words) = session.looks_like {
                    let text = format!("this is no YAML, it looks like {words}");
                    return self.below(x, y + 1, end, layout.text.end, &text, theme.error);
                }
                let y = self.below(x, y + 1, end, layout.text.end, &text, theme.error);
                let Some(words) = repair else {
                    return y;
                };
                let text = clean(&format!("possible repair, r makes it: {words}"));
                self.below(x, y, end, layout.text.end, &text, theme.good)
            }
            _ => y + 1,
        }
    }

    /// Writes what is wrong below a line.
    fn below(&mut self, x: u16, mut y: u16, end: u16, right: u16, text: &str, style: Style) -> u16 {
        let room = usize::from(right.saturating_sub(x + 3));
        for (number, piece) in wrap(text, room).into_iter().enumerate() {
            if y >= end {
                break;
            }
            let start = if number == 0 { "▲ " } else { "  " };
            let x = self.pen.put(x, y, right, start, style);
            self.pen.put(x, y, right, &piece, style);
            y += 1;
        }
        y
    }

    /// The lines as they will be with the value that is typed right now.
    fn draft(&mut self, layout: &Layout, draft: &Draft, mut y: u16, end: u16) -> u16 {
        let theme = self.theme;
        let last = draft.new_lines.len().saturating_sub(1);
        let sign = match draft.old_lines {
            _ if draft.is_same => None,
            0 => Some('+'),
            _ => Some('~'),
        };
        for (number, text) in draft.new_lines.iter().enumerate() {
            if y >= end {
                break;
            }
            let x = self.gutter(layout, y, draft.first + number + 1, sign, true, Style::new());
            let start = if number == 0 { draft.start } else { 0 };
            let stop = if number == last { draft.end } else { text.len() };
            let end_of_new = self.pen.put(x, y, layout.text.end, text, theme.base);
            let before = width16(text.get(..start).unwrap_or_default());
            let size = width16(text.get(start..stop).unwrap_or_default());
            let first = x.saturating_add(before).min(end_of_new);
            self.pen
                .fill(first..first.saturating_add(size).min(end_of_new), y, theme.new_words);
            y += 1;
        }
        y
    }

    fn area(&mut self, layout: &mut Layout, area: &Area) -> Cursor {
        let (theme, session) = (self.theme, self.session);
        let right = layout.text.end;
        let place = &area.place;
        let total = session.outline.line_count() + area.line_count() - place.covers.min(session.outline.line_count());
        layout.keep_line(place.first + area.row(), total);
        let checked = session.checked.as_deref();
        let wrong = checked.and_then(|outline| outline.problem.as_ref()?.place);
        let mut cursor = None;
        for (number, y) in (1..=layout.text_rows).enumerate() {
            let line = layout.text_top + number;
            let Some(row) = line.checked_sub(place.first).filter(|row| *row < area.line_count()) else {
                let line_of_file = if line < place.first {
                    line
                } else {
                    line - area.line_count() + place.covers
                };
                if line_of_file < session.outline.line_count() {
                    let x = self.gutter(layout, y, line + 1, None, false, Style::new());
                    self.pen
                        .put(x, y, right, session.outline.line(line_of_file), theme.faint);
                }
                continue;
            };
            let is_wrong = wrong.is_some_and(|place| place.line == row + 1);
            let x = self.gutter(layout, y, line + 1, is_wrong.then_some('×'), true, Style::new());
            self.pen.fill(x..right, y, theme.bar);
            let before = if row == 0 && !place.before.is_empty() {
                place.before.clone()
            } else {
                " ".repeat(place.indentation)
            };
            let x = self.pen.put(x, y, right, &before, theme.faint.patch(theme.bar));
            let text = area.line(row);
            let to_cursor = if row == area.row() {
                width(area.before_cursor())
            } else {
                0
            };
            // a long line moves to the left so that the cursor stays visible
            let room = usize::from(right.saturating_sub(x + 1)).max(1);
            let left = (to_cursor + 1).saturating_sub(room);
            let end = match checked.filter(|outline| outline.line(row) == text) {
                Some(outline) => FileLine {
                    outline,
                    line: row,
                    background: theme.bar,
                    left,
                    marked: Vec::new(),
                }
                .draw(self.pen, theme, x, y, right),
                None => {
                    let rest: String = text.chars().skip(left).collect();
                    self.pen.put(x, y, right, &rest, theme.base.patch(theme.bar))
                }
            };
            if row + 1 == area.line_count() {
                self.pen.put(end, y, right, &place.behind, theme.faint.patch(theme.bar));
            }
            if row == area.row() {
                let column = u16::try_from(to_cursor - left.min(to_cursor)).unwrap_or(0);
                cursor = Some(((x + column).min(right - 1), y));
            }
        }
        cursor
    }

    // ---- what is known about the chosen entry

    fn details(&mut self, layout: &Layout, rows: Range<u16>) {
        const NAMES: u16 = 11;
        let (theme, session, outline) = (self.theme, self.session, &self.session.outline);
        let right = layout.tree.end;
        for x in 0..right {
            self.pen.set(x, rows.start, '─', theme.faint);
        }
        self.pen.put(1, rows.start, right, " about this part ", theme.faint);
        let Some(here) = session.here else { return };
        let entry = outline.entry(here);
        let (first, last) = outline.lines_of(here);
        let mut facts: Vec<(&str, String, Style)> = vec![
            ("path", outline.path_for_people(here), theme.base),
            (
                "kind",
                format!("{}, {}", outline.describe(here), lines_in_words(first, last)),
                theme.base,
            ),
        ];
        if let Some(trap) = session.trap(here) {
            facts.push(("trap", trap.message.clone(), theme.warning));
            facts.push(("help", trap.fix.clone(), theme.base));
        }
        if let Some(why) = &session.why {
            for hop in &why.way {
                let name = hop.anchor.as_ref().map_or("a map", |anchor| anchor.as_str());
                facts.push(("from", format!("{name}, line {}", hop.target.line), theme.alias));
            }
            if let [reader] = why.readers.as_slice()
                && reader.reads.starts_with("the number")
                && !reader.reads.ends_with(&format!(" {}", entry.text))
            {
                facts.push(("read as", reader.reads.clone(), theme.base));
            }
        }
        if !entry.anchor.is_empty() {
            let users: Vec<_> = outline
                .users(here)
                .into_iter()
                .map(|id| outline.path_for_people(id))
                .collect();
            let users = if users.is_empty() {
                "nobody".into()
            } else {
                users.join(", ")
            };
            facts.push(("used by", users, theme.alias));
        }
        if let Some(target) = outline.target(here) {
            facts.push(("points to", outline.path_for_people(target), theme.alias));
        }
        if let Some(path) = outline.path(here).filter(|path| !path.is_empty() && !entry.is_double) {
            let (file, path) = (
                super::commands::quoted(&session.name),
                super::commands::quoted(&path.to_string()),
            );
            facts.push(("command", format!("ymlio get {file} {path}"), theme.faint));
        }
        let mut y = rows.start + 1;
        for (name, text, style) in facts {
            let room = usize::from(right.saturating_sub(NAMES + 2));
            for (number, piece) in wrap(&clean(&text), room).into_iter().enumerate() {
                if y >= rows.end {
                    return;
                }
                if number == 0 {
                    self.pen.put(1, y, right, name, theme.faint);
                }
                self.pen.put(NAMES, y, right, &piece, style);
                y += 1;
            }
        }
    }

    // ---- the line above the keys

    fn status(&mut self, y: u16) -> Cursor {
        let (theme, session) = (self.theme, self.session);
        if let Mode::Find { field, .. } = self.mode {
            return Some(self.find_line(field, y));
        }
        if let Mode::Area(area) = self.mode
            && session.message.is_none()
        {
            let problem = session.checked.as_ref().and_then(|outline| outline.problem.as_ref());
            let (text, style) = match problem {
                Some(problem) => {
                    let line = problem.place.map_or(1, |place| place.line) + area.place.first;
                    (format!("line {line}: {}", problem.message), theme.error)
                }
                None if session.checked.is_none() => ("reading …".into(), theme.faint),
                None => ("this fits".into(), theme.good),
            };
            self.pen.put(1, y, self.width, &clean(&text), style);
            return None;
        }
        let mut right = self.width;
        if !session.found.is_empty() && matches!(self.mode, Mode::Look) {
            let here = session.here.unwrap_or(0);
            let count = session.found.len();
            let text = match session.found.binary_search(&here) {
                Ok(number) => format!("match {} of {count}", number + 1),
                Err(_) if count == 1 => "1 match".into(),
                Err(_) => format!("{count} matches"),
            };
            let start = right.saturating_sub(width16(&text) + 9);
            let about = session
                .message
                .as_ref()
                .map_or_else(|| self.about_here().0, |(_, text)| text.clone());
            let needed = width(&about) + 2;
            if usize::from(start) > needed {
                let x = self.pen.put(start, y, right, &text, theme.faint);
                let x = self.pen.put(x + 2, y, right, "n", theme.accent);
                self.pen.put(x + 1, y, right, "next", theme.faint);
                right = start - 1;
            }
        }
        if let Some((tone, text)) = &session.message {
            let x = self.message(y, right, text, tone_style(theme, *tone));
            let offer = "   u takes it back";
            let is_change = session.has_steps() && session.is_changed() && matches!(self.mode, Mode::Look);
            if *tone == Tone::Good && is_change && x + width16(offer) <= right {
                self.pen.put(x, y, right, offer, theme.faint);
            }
            return None;
        }
        let (text, style) = self.about_here();
        self.message(y, right, &text, style);
        None
    }

    /// Writes a message. A long one covers the lines above it instead of losing its end. Returns the next column.
    fn message(&mut self, y: u16, right: u16, text: &str, style: Style) -> u16 {
        let text = clean(text);
        if width(&text) < usize::from(right) {
            return self.pen.put(1, y, right, &text, style);
        }
        cover(self.pen, self.theme, y, self.width, &text, style)
    }

    /// Without a message the line says what is most worth knowing about the chosen entry.
    fn about_here(&self) -> (String, Style) {
        let (theme, session, outline) = (self.theme, self.session, &self.session.outline);
        if let Some(line) = session.problem_place() {
            let text = format!("only what is above line {} is sure, i opens the place", line + 1);
            return (text, theme.warning);
        }
        let Some(here) = session.here else {
            return (String::new(), theme.faint);
        };
        if let Some(warning) = session.warning(here) {
            return (format!("! {warning}"), theme.warning);
        }
        let entry = outline.entry(here);
        let (first, last) = outline.lines_of(here);
        let mut text = format!("{}, {}", outline.describe(here), lines_in_words(first, last));
        if entry.holds == Holds::Alias {
            text = format!("{} points to another place, enter goes there", entry.text);
        }
        match outline.users(here).len() {
            _ if entry.anchor.is_empty() => {}
            0 => text.push_str(&format!(", nobody uses the anchor &{}", entry.anchor)),
            1 => text.push_str(&format!(", 1 other place uses it as *{}", entry.anchor)),
            count => text.push_str(&format!(", {count} other places use it as *{}", entry.anchor)),
        }
        (text, theme.faint)
    }

    fn find_line(&mut self, field: &Field, y: u16) -> (u16, u16) {
        let (theme, session) = (self.theme, self.session);
        let x = self.pen.put(1, y, self.width, "find ", theme.accent);
        let end = self.pen.put(x, y, self.width - 14, field.text(), theme.base);
        let (text, style) = if session.words.is_empty() {
            (
                "names, values and comments, several words are possible".into(),
                theme.faint,
            )
        } else if !session.found_lines.is_empty() {
            let number = session.found_lines.partition_point(|line| *line <= session.line);
            (format!("{number} of {}", session.found_lines.len()), theme.faint)
        } else if session.found.is_empty() {
            ("nothing found".into(), theme.warning)
        } else {
            let here = session.here.and_then(|here| session.found.binary_search(&here).ok());
            let number = here.map_or(0, |number| number + 1);
            (format!("{number} of {}", session.found.len()), theme.faint)
        };
        if session.words.is_empty() {
            self.pen.put(end + 2, y, self.width, &text, style);
        } else {
            self.pen.put_right(end + 1, y, self.width - 1, &text, style);
        }
        ((x + width16(field.before_cursor())).min(self.width - 14), y)
    }

    // ---- the keys that work now

    fn keys(&self) -> (Vec<Key>, Vec<Key>) {
        let session = self.session;
        let (enter, escape, tab) = (KeyCode::Enter, KeyCode::Esc, KeyCode::Tab);
        let keys = match self.mode {
            Mode::Find { .. } => vec![
                Key::new("↑↓", "next match", KeyCode::Down),
                Key::new("enter", "go there", enter),
                Key::new("esc", "back to where you were", escape),
            ],
            Mode::Value { entry, read_as, .. } => {
                let is_text = session.outline.entry(*entry).holds == Holds::Text && session.trap(*entry).is_none();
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
            Mode::Outside => vec![
                Key::letter("r", "read it again, make my changes there"),
                Key::new("esc", "back", escape),
            ],
            Mode::Broken { .. } => vec![
                Key::letter("e", "edit again"),
                Key::new("esc", "give up, change nothing", escape),
            ],
            _ if session.outline.problem.is_some() && !session.repairs.is_empty() => vec![
                Key::letter("r", "possible repair"),
                Key::letter("i", "edit here"),
                Key::letter("e", "editor"),
                Key::new("tab", "other side", tab).rank(1),
                Key::letter("/", "find").rank(2),
            ],
            _ if session.outline.problem.is_some() => vec![
                Key::letter("i", "repair here"),
                Key::letter("e", "editor"),
                Key::new("tab", "other side", tab).rank(1),
                Key::letter("/", "find").rank(2),
            ],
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
            if can_change && session.trap(here).is_some() && !entry.is_collection() {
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
            if is_in_tree && entry.count > 1 && !session.outline.is_template {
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

    // ---- questions in front of the text

    fn question(&mut self, layout: &Layout) -> Cursor {
        let session = self.session;
        match self.mode {
            Mode::Value {
                entry, field, problem, ..
            } => {
                let title = format!("change {}", session.outline.path_for_people(*entry));
                let (note, style) = self.note(problem.as_deref(), "");
                let line = session.draft.as_ref().and_then(|draft| draft.as_ref().ok());
                let line = line.map_or(session.line, |draft| draft.first + draft.new_lines.len().max(1) - 1);
                Some(self.ask_for_text(layout, line, &title, field, &note, style))
            }
            Mode::Add { around, field, problem } => {
                let entry = session.outline.entry(*around);
                let is_top = session.outline.is_hidden(*around) || session.outline.entries.is_empty();
                let place = if is_top {
                    "the top".into()
                } else {
                    session.outline.path_for_people(*around)
                };
                let hint = if entry.holds == Holds::List {
                    "the value of the new item"
                } else {
                    "key: value"
                };
                let (note, style) = self.note(problem.as_deref(), hint);
                let draft = session.draft.as_ref().and_then(|draft| draft.as_ref().ok());
                let line = draft.map_or(session.line, |draft| draft.first + draft.new_lines.len().max(1) - 1);
                Some(self.ask_for_text(layout, line, &format!("add to {place}"), field, &note, style))
            }
            Mode::Leave => {
                let lines = session.difference.lines;
                let verb = if lines == 1 { "is" } else { "are" };
                let changed = count(lines, "changed line", "");
                let text = if session.is_gone() {
                    format!("{} is gone, and its text is only here.", session.name)
                } else if session.can_save() {
                    format!("{changed} {verb} not written to {}.", session.name)
                } else {
                    format!("{changed} {verb} only here, a text from standard input cannot be saved.")
                };
                self.ask("not saved yet", &text);
                None
            }
            Mode::Outside => {
                let text = format!(
                    "{} is not the same any more as when you opened it. Nothing was written.",
                    session.name
                );
                self.ask("changed by another program", &text);
                None
            }
            Mode::Broken { problem, .. } => {
                let text = format!("{problem}. Your text is kept for another try, the file is as it was.");
                let title = if problem.code == "editor" {
                    "your text is not in the file yet"
                } else {
                    "this does not fit"
                };
                self.ask(title, &text);
                None
            }
            _ => None,
        }
    }

    /// What is said below a value that is typed.
    fn note(&self, problem: Option<&str>, hint: &str) -> (String, Style) {
        match (problem, &self.session.draft) {
            (Some(problem), _) => (problem.into(), self.theme.error),
            (None, Some(Ok(draft))) if draft.is_trap => (draft.words.clone(), self.theme.warning),
            (None, Some(Ok(draft))) => (draft.words.clone(), self.theme.good),
            (None, Some(Err(problem))) => (problem.message.clone(), self.theme.error),
            (None, None) => (hint.into(), self.theme.faint),
        }
    }

    /// A box with a line to type in, just below the line that it is about.
    fn ask_for_text(
        &mut self,
        layout: &Layout,
        line: usize,
        title: &str,
        field: &Field,
        note: &str,
        note_style: Style,
    ) -> (u16, u16) {
        const LEAST_WIDTH: usize = 44;
        let theme = self.theme;
        let (title, note) = (clean(title), clean(note));
        let x = layout.text.start + 1;
        let most = usize::from(self.width - x - 1);
        let wanted = [
            width(&title) + 6,
            width(field.text()) + 8,
            width(&note) + 5,
            LEAST_WIDTH,
        ];
        let size = wanted.into_iter().max().unwrap_or(LEAST_WIDTH).min(most);
        let notes = wrap(&note, size.saturating_sub(4));
        let height = 3 + u16::try_from(notes.len().min(3)).unwrap_or(1);
        let row = u16::try_from(line.saturating_sub(layout.text_top)).unwrap_or(0) + 1;
        let below = row + 1;
        let y = if below + height <= self.height - 2 {
            below
        } else {
            row.saturating_sub(height).max(1)
        };
        let end = x + u16::try_from(size).unwrap_or(0);
        self.pen.clear(x..self.width, y..y + height);
        self.pen.frame(x..end, y..y + height, &title, theme.accent);
        let room = usize::from(end - x).saturating_sub(5);
        // a long text moves to the left so that the cursor stays visible
        let mut hidden = 0;
        let mut before = width(field.before_cursor());
        for letter in field.before_cursor().chars() {
            if before <= room {
                break;
            }
            before -= usize::from(columns(letter));
            hidden += letter.len_utf8();
        }
        self.pen.fill(x + 2..end - 2, y + 1, theme.bar);
        let shown = field.text().get(hidden..).unwrap_or_default();
        self.pen.put(x + 2, y + 1, end - 2, shown, theme.base.patch(theme.bar));
        for (note, y) in notes.iter().zip(y + 2..y + height - 1) {
            self.pen.put(x + 2, y, end - 2, note, note_style);
        }
        (x + 2 + u16::try_from(before).unwrap_or(0), y + 1)
    }

    /// A box with a sentence in the middle. The last line has the answers.
    fn ask(&mut self, title: &str, text: &str) {
        let size = 60.min(self.width - 4);
        let lines = wrap(&clean(text), usize::from(size) - 4);
        let (x, y) = ((self.width - size) / 2, (self.height / 3).max(2));
        let height = u16::try_from(lines.len()).unwrap_or(1) + 2;
        let end = (y + height).min(self.height - 2);
        self.pen.frame(x..x + size, y..end, title, self.theme.warning);
        for (line, y) in lines.iter().zip(y + 1..end.saturating_sub(1)) {
            self.pen.put(x + 2, y, x + size - 2, line, self.theme.base);
        }
    }
}

/// Writes a long text so that its last line is at `y`, over what stands there. Returns the next column.
pub(super) fn cover(pen: &mut Pen, theme: &Theme, y: u16, width: u16, text: &str, style: Style) -> u16 {
    const MOST_LINES: usize = 4;
    let lines = wrap(text, usize::from(width) - 2);
    let count = lines.len().min(MOST_LINES);
    let first = y.saturating_sub(u16::try_from(count).unwrap_or(1) - 1).max(1);
    if count > 1 {
        pen.clear(0..width, first - 1..y + 1);
        for x in 0..width {
            pen.set(x, first - 1, '─', theme.faint);
        }
    }
    let mut x = 1;
    for (line, y) in lines.iter().zip(first..=y) {
        x = pen.put(1, y, width, line, style);
    }
    x
}

pub(super) fn tone_style(theme: &Theme, tone: Tone) -> Style {
    match tone {
        Tone::Information => theme.base,
        Tone::Good => theme.good,
        Tone::Warning => theme.warning,
        Tone::Bad => theme.error,
    }
}

/// Words such as "1 line changed" and "2 lines changed".
fn count(number: usize, what: &str, behind: &str) -> String {
    let plural = if number == 1 { "" } else { "s" };
    format!("{number} {what}{plural} {behind}").trim_end().to_string()
}

pub(super) fn lines_in_words(first: usize, last: usize) -> String {
    if first == last {
        format!("line {}", first + 1)
    } else {
        format!("lines {} to {}", first + 1, last + 1)
    }
}
