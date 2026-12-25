//! Changes a text over several lines and keeps its form and the lines without a changed word.

use super::words::{Piece, Words};
use crate::change::Edit;
use crate::entries::Places;
use crate::lines::{count_breaks, count_spaces, lines, next_line, slice, spaces, without_break};
use crate::put::edit;
use crate::sequence::common;
use crate::tree::{Kind, NodeId, Style};
use crate::write::{Spot, can_be_plain, double_quoted, ending_of, is_unsafe};

/// A change of only this value. `None` if its form cannot hold the new text, or if too few of the old words are left.
pub(super) fn in_same_form(places: &Places, old: NodeId, text: &str) -> Option<Edit> {
    let node = places.node(old);
    let source = places.tree.raw(node.span);
    if node.kind != Kind::Scalar || node.has_action || count_breaks(source) == 0 {
        return None;
    }
    if text == places.tree.value(old) {
        let start = node.span.start as usize;
        return Some(edit(start, start, ""));
    }
    if text.contains('\r') || text.contains(is_unsafe) && node.style != Style::Double {
        return None;
    }
    if places.is_block_text(old) {
        in_block(places, old, text)
    } else {
        in_flow(places, old, text)
    }
}

/// Plain or in quotes.
fn in_flow(places: &Places, old: NodeId, text: &str) -> Option<Edit> {
    let node = places.node(old);
    let source = places.tree.raw(node.span);
    let is_in_brackets = places.is_in_brackets(old);
    let spot = if is_in_brackets { Spot::Brackets } else { Spot::Value };
    let old_text = places.tree.value(old);
    // a tab is fine if the old text has one too
    let tab = if old_text.contains('\t') { '\t' } else { '\n' };
    if node.style == Style::Plain && !can_be_plain(&text.replace(['\n', tab], " "), spot) {
        return None;
    }
    let quote = usize::from(node.style != Style::Plain);
    let inside = slice(source, quote, source.len() - quote);
    let words = Words::of_flow(inside, node.style)?;
    if words.value() != old_text || words.source() != inside {
        return None;
    }
    let mut below = lines(slice(source, next_line(source, 0), source.len()));
    let next = below.find(|line| !line.trim().is_empty())?;
    let form = Form {
        style: node.style,
        newline: places.newline,
        margin: spaces(count_spaces(next, 0)),
    };
    let start = node.span.start as usize + quote;
    let written = with_new_words(&words, text, &form)?;
    Some(edit(start, start + inside.len(), written))
}

/// Behind `|` or `>`.
fn in_block(places: &Places, old: NodeId, text: &str) -> Option<Edit> {
    let node = places.node(old);
    let (start, end) = (node.span.start as usize, node.span.end as usize);
    let (header_end, body_start) = (places.header_end(old), node.text_start as usize);
    let indent = node.indent as usize;
    let form = Form {
        style: node.style,
        newline: places.newline,
        margin: spaces(indent),
    };
    let value = places.tree.value(old);
    let (old_text, new_text) = (value.trim_end_matches('\n'), text.trim_end_matches('\n'));
    let last_breaks = text.len() - new_text.len();
    let has_same_end = last_breaks == value.len() - old_text.len();
    let was_misread = has_same_end && cannot_be_block(old_text);
    if old_text.is_empty() || new_text.is_empty() || cannot_be_block(new_text) && !was_misread {
        return None;
    }
    let body = slice(places.text, body_start, end);
    let (body, breaks) = body.split_at_checked(length_of_text(body, indent))?;
    let is_one_line = !new_text.contains('\n');
    let written = if node.style == Style::Literal {
        if is_one_line && with_new_words(&Words::of_text(old_text), new_text, &form).is_none() {
            return None;
        }
        with_new_lines(body, new_text, &form)
    } else {
        let words = Words::of_folded(body, indent);
        if words.value() != old_text || words.source() != body {
            return None;
        }
        if is_one_line && has_same_end && count_breaks(body) == 0 && new_text.trim() == new_text {
            form.margin.clone() + new_text
        } else {
            with_new_words(&words, new_text, &form)?
        }
    };
    let mut header = slice(places.text, start, header_end).to_string();
    let has_number = header.contains(|mark: char| mark.is_ascii_digit());
    if !has_number && new_text.trim_start_matches('\n').starts_with([' ', '\t']) {
        let entry = places.entry_of(old);
        let around = entry.map_or(0, |entry| places.node(entry.owner).indent as usize);
        let columns = indent.checked_sub(around).filter(|columns| (1..=9).contains(columns))?;
        header.insert_str(1, &columns.to_string());
    }
    // other programs do not count blanks behind the last line break of a file
    let mut breaks = breaks.trim_end_matches([' ', '\t']).to_string();
    if !has_same_end {
        header = header.replace(['+', '-'], "") + ending_of(text);
        breaks = places.newline.repeat(last_breaks.max(1));
    } else if breaks.is_empty() && last_breaks > 0 {
        breaks = places.newline.into();
    }
    let comment = slice(places.text, header_end, body_start);
    Some(edit(start, end, format!("{header}{comment}{written}{breaks}")))
}

/// Up to the last line that is not empty.
fn length_of_text(body: &str, indent: usize) -> usize {
    let (mut at, mut end) = (0, 0);
    for line in lines(body) {
        if without_break(line).len() > indent {
            end = at + without_break(line).len();
        }
        at += line.len();
    }
    end
}

/// Behind `|2`, yaml (npm) does not count a last line of blanks.
pub(super) fn cannot_be_block(text: &str) -> bool {
    let text = text.trim_matches('\n');
    let last = text.rsplit('\n').next().unwrap_or_default();
    text.starts_with([' ', '\t']) && last.trim_matches([' ', '\t']).is_empty()
}

/// How new words and gaps are written.
struct Form<'t> {
    style: Style,
    newline: &'t str,
    /// The spaces in front of a line.
    margin: String,
}

impl Form<'_> {
    fn word(&self, word: &str) -> String {
        match self.style {
            Style::Single => word.replace('\'', "''"),
            Style::Double => escaped(word),
            _ => word.into(),
        }
    }

    /// `None` if this form cannot hold it.
    fn gap(&self, gap: &str, is_first: bool, is_last: bool) -> Option<String> {
        let is_at_end = is_first || is_last;
        let has_only_breaks = gap.bytes().all(|byte| byte == b'\n');
        match self.style {
            Style::Double => Some(escaped(gap)),
            Style::Folded if is_first && gap.is_empty() => Some(self.margin.clone()),
            Style::Single if !gap.contains('\n') => Some(gap.into()),
            _ if gap.is_empty() || !gap.contains('\n') && !is_at_end => Some(gap.into()),
            _ if has_only_breaks && !is_at_end => Some(self.newline.repeat(gap.len() + 1) + &self.margin),
            _ => None,
        }
    }
}

fn escaped(text: &str) -> String {
    let quoted = double_quoted(text);
    slice(&quoted, 1, quoted.len() - 1).into()
}

/// `None` if less than half of the old words are left, or if the form cannot hold the new text.
fn with_new_words(old: &Words, text: &str, form: &Form) -> Option<String> {
    let new = Words::of_text(text);
    let values = |words: &Words| words.words.iter().map(|word| word.value.clone()).collect::<Vec<_>>();
    let same = common(&values(old), &values(&new));
    if same.is_empty() || same.len() * 2 < old.words.len() {
        return None;
    }
    let mut words: Vec<Option<&Piece>> = vec![None; new.words.len()];
    for (old_word, new_word) in &same {
        *words.get_mut(*new_word)? = old.words.get(*old_word);
    }
    let gaps = same_gaps(old, &new, &same);
    let mut written = String::new();
    for (number, gap) in new.gaps.iter().enumerate() {
        match gaps.get(number)? {
            Some(old) => written.push_str(&old.source),
            None => written.push_str(&form.gap(&gap.value, number == 0, number + 1 == new.gaps.len())?),
        }
        match (words.get(number), new.words.get(number)) {
            (Some(Some(old)), _) => written.push_str(&old.source),
            (_, Some(new)) => written.push_str(&form.word(&new.value)),
            _ => {}
        }
    }
    Some(written)
}

/// The old gap for each new one, so that the lines end where they ended before.
fn same_gaps<'w>(old: &'w Words, new: &Words, same: &[(usize, usize)]) -> Vec<Option<&'w Piece>> {
    let mut gaps = vec![None; new.gaps.len()];
    let (mut old_start, mut new_start) = (0, 0);
    let ends = [(old.words.len(), new.words.len())];
    for (old_end, new_end) in same.iter().copied().chain(ends) {
        let (old_count, new_count) = (old_end - old_start, new_end - new_start);
        for place in 0..=old_count {
            let Some(gap) = old.gaps.get(old_start + place) else {
                continue;
            };
            let ends_line = count_breaks(&gap.source) > 0;
            if old_count != new_count && !ends_line && old_start + place > 0 {
                continue;
            }
            // more words than before go behind the line before them
            let is_last = place == old_count;
            let to = new_start + if is_last { new_count } else { place.min(new_count) };
            let has_same_value = new.gaps.get(to).is_some_and(|new| new.value == gap.value);
            if let Some(slot) = gaps.get_mut(to).filter(|slot| slot.is_none() && has_same_value) {
                *slot = Some(gap);
            }
        }
        (old_start, new_start) = (old_end + 1, new_end + 1);
    }
    gaps
}

/// Lines behind `|`, without the last line break.
fn with_new_lines(body: &str, text: &str, form: &Form) -> String {
    let old: Vec<_> = lines(body).map(without_break).collect();
    let content = |line: &&str| line.get(form.margin.len()..).unwrap_or_default().to_string();
    let contents: Vec<_> = old.iter().map(content).collect();
    let new: Vec<_> = text.split('\n').map(str::to_string).collect();
    let mut same = common(&contents, &new).into_iter().peekable();
    let written = new.iter().enumerate().map(|(number, line)| {
        let pair = same.next_if(|(_, new)| *new == number);
        match pair.and_then(|(place, _)| old.get(place)) {
            Some(old) => (*old).to_string(),
            None if line.is_empty() => String::new(),
            None => form.margin.clone() + line,
        }
    });
    written.collect::<Vec<_>>().join(form.newline)
}
