//! Attempts with quotes, and with values that need them.

use super::attempt::{Attempt, Attempts, LINE};
use super::page::{Line, Open, before_comment, closing_quote, goes_on_below, is_quoted, is_word};
use super::read;
use crate::lines::{first_break, spaces};
use crate::problem::Problem;
use crate::text::excerpt;
use crate::value::escape;
use std::collections::HashMap;
use std::rc::Rc;

pub(super) fn collect(attempts: &mut Attempts, number: usize) {
    let page = attempts.page;
    let Some(line) = page.line(number) else { return };
    attempts.add_everywhere(number, foreign_quotes);
    attempts.add_everywhere(number, wrong_escape);
    attempts.add_everywhere(number, wrong_escape_inside);
    attempts.add_everywhere(number, pair_in_quotes);
    attempts.add_everywhere(number, expression_in_brackets);
    let known = Rc::clone(&attempts.correct);
    let is_correct = move |line: &Line| {
        // the end of such a line can belong to the brackets
        line.inside.is_some() || can_be_read(line, &mut known.borrow_mut())
    };
    // on all lines it would turn correct maps into texts
    if is_correct(&line) {
        attempts.list.extend(value_without_quotes(&line));
    }
    attempts.add_everywhere(number, move |line| {
        let attempt = value_without_quotes(line)?;
        (!is_correct(line)).then_some(attempt)
    });
    mark_at_start(attempts, &line);
    open_quote(attempts, &line);
    quotes_in_quotes(attempts, &line);
    text_of_several_lines(attempts, number, &line);
    command_of_several_lines(attempts, number, &line);
}

pub(super) fn quoted(value: &str) -> String {
    if value.contains(['"', '\\']) || value.chars().any(char::is_control) {
        format!("'{}'", value.replace('\'', "''"))
    } else {
        format!("\"{value}\"")
    }
}

/// Curly quotes from a word processor or a web page.
fn foreign_quotes(line: &Line) -> Option<Attempt> {
    let (at, value) = line.value()?;
    let plain = |character: char| match character {
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' | '\u{2033}' | '\u{AB}' | '\u{BB}' => Some('"'),
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' | '\u{2032}' | '\u{B4}' => Some('\''),
        _ => None,
    };
    let foreign = value.chars().find(|character| plain(*character).is_some())?;
    let is_around = value.starts_with(|first| plain(first).is_some() || matches!(first, '"' | '\'' | '['))
        || value.ends_with(|last| plain(last).is_some());
    if !is_around {
        return None;
    }
    let new: String = value
        .chars()
        .map(|character| plain(character).unwrap_or(character))
        .collect();
    let message = format!("the quote {foreign} is not the one on the keyboard");
    let attempt = Attempt::new(at, "foreign-quote", 60, message, "write \" or '");
    Some(attempt.replace(at, at + value.len(), new))
}

/// `"C:\Users"`, where the backslash starts an unknown escape.
fn wrong_escape(line: &Line) -> Option<Attempt> {
    let (at, value) = line.value()?;
    let inner = value.strip_prefix('"')?;
    let end = closing_quote(value)?;
    let inside = inner.get(..end - 1)?;
    let mut place = 0;
    let wrong = loop {
        place += inside.get(place..)?.find('\\')?;
        match escape(inside, place) {
            Some((_, length)) => place += length.max(1),
            None if inside.get(place + 1..).is_some_and(str::is_empty) => return None,
            None => break place,
        }
    };
    let shown: String = inside.get(wrong..)?.chars().take(2).collect();
    let message = format!("{shown} has no meaning in double quotes");
    let hint = "use single quotes, they keep every backslash as it is";
    let attempt = Attempt::new(at + 1 + wrong, "wrong-escape", 70, message, hint);
    Some(attempt.replace(at, at + end + 1, format!("'{}'", inside.replace('\'', "''"))))
}

/// The same in a flow list such as `["sed", "s/\d//"]`, where only the backslashes change.
fn wrong_escape_inside(line: &Line) -> Option<Attempt> {
    let (at, value) = line.value().filter(|(_, value)| value.starts_with(['[', '{']))?;
    let mut places = Vec::new();
    let (mut quote, mut place) = (None, 0);
    while let Some(sign) = value.get(place..).and_then(|rest| rest.chars().next()) {
        let mut length = sign.len_utf8();
        match quote {
            None if matches!(sign, '"' | '\'') => quote = Some(sign),
            Some(open) if sign == open => quote = None,
            Some('"') if sign == '\\' => match escape(value, place) {
                Some((_, whole)) => length = whole.max(1),
                None => places.push(at + place),
            },
            _ => {}
        }
        place += length;
    }
    let message = "a single backslash has no meaning here in double quotes";
    let attempt = Attempt::new(*places.first()?, "wrong-escape", 68, message, "write two backslashes");
    Some(
        places
            .into_iter()
            .fold(attempt, |attempt, place| attempt.insert(place, "\\")),
    )
}

/// `[${{ x }}, ${self:y}]`, where the braces would start a map.
fn expression_in_brackets(line: &Line) -> Option<Attempt> {
    let (at, value) = line.value().filter(|(_, value)| value.starts_with('['))?;
    let mut places = Vec::new();
    for (start, _) in value.match_indices("${") {
        let close = if value.get(start..)?.starts_with("${{") {
            "}}"
        } else {
            "}"
        };
        let end = start + value.get(start..)?.find(close)? + close.len();
        let is_alone = value.get(..start)?.trim_end().ends_with(['[', ','])
            && value.get(end..)?.trim_start().starts_with([']', ',']);
        if is_alone {
            places.push((at + start, at + end, quoted(value.get(start..end)?)));
        }
    }
    let message = "this text with braces needs quotes inside of brackets, because a brace starts a map there";
    let attempt = Attempt::new(places.first()?.0, "needs-quotes", 50, message, "put quotes around it");
    Some(
        places
            .into_iter()
            .fold(attempt, |attempt, (start, end, text)| attempt.replace(start, end, text)),
    )
}

/// `"name: 'web'"` on its own line.
fn pair_in_quotes(line: &Line) -> Option<Attempt> {
    let content = line.content();
    let inner = content.get(1..content.len().checked_sub(1)?)?;
    let (key, value) = inner.split_once(": ")?;
    if !is_quoted(content) || !is_word(key) || value.is_empty() {
        return None;
    }
    let message = "the quotes are around the key and the value together";
    let at = line.content_at();
    let attempt = Attempt::new(
        at,
        "pair-in-quotes",
        80,
        message,
        "remove the quotes around the whole line",
    );
    Some(attempt.replace(at, at + content.len(), inner))
}

/// Why a value needs quotes, and the cost of adding them.
fn why_quotes(value: &str) -> Option<(String, u32)> {
    // a comment behind a key without a value
    let first = value.chars().next().filter(|first| *first != '#')?;
    let rest = value.get(first.len_utf8()..)?;
    let is_name = |name: &str| {
        !name.is_empty()
            && name
                .chars()
                .all(|letter| letter.is_alphanumeric() || "_-.".contains(letter))
    };
    if matches!(first, '%' | '@' | '`') {
        return Some((format!("a value that starts with {first} needs quotes"), 60));
    }
    if first == '*' && !is_name(before_comment(rest)) {
        return Some((
            "a value that starts with * needs quotes, because * is the mark of an alias".into(),
            60,
        ));
    }
    if first == '&' && !rest.starts_with(|letter: char| letter.is_alphanumeric()) {
        return Some((
            "a value that starts with & needs quotes, because & is the mark of an anchor".into(),
            60,
        ));
    }
    if matches!(first, '"' | '\'') {
        return None;
    }
    if value.contains(": ") {
        return Some((
            "this value has a colon and a space in it, so it needs quotes".into(),
            100,
        ));
    }
    if value.ends_with(':') && value.contains(' ') {
        return Some(("this value ends with a colon, so it needs quotes".into(), 100));
    }
    None
}

/// True for `{a: 1}`, for `{a: 1,` that goes on below, and for the pair `f(x): 1`, whose key has a bracket.
fn can_be_read(line: &Line, known: &mut HashMap<String, bool>) -> bool {
    // all lines are looked at
    const LONGEST: usize = 1000;
    let Some((at, value)) = line.value() else { return false };
    let value = before_comment(value);
    let pair = line.pair();
    let is_behind_key = pair.is_some_and(|pair| pair.value_at <= at);
    let whole_pair = pair.filter(|_| !is_behind_key);
    if value.starts_with(['[', '{']) {
        match Open::default().end_in(value) {
            None => return true,
            Some(end) if value.len() > LONGEST => return end == value.len(),
            Some(_) => {}
        }
    } else if whole_pair.is_none() || value.len() > LONGEST {
        return whole_pair.is_some();
    }
    if whole_pair.is_some_and(|pair| goes_on_below(pair.value)) {
        return true;
    }
    let text = format!("{}{value}", if is_behind_key { "k: " } else { "- " });
    if let Some(can_be_read) = known.get(&text) {
        return *can_be_read;
    }
    // the prefix of a tag stands at the top of the file
    let is_mistake = |problem: &Problem| problem.code != "unknown-tag-prefix";
    let can_be_read = !read(&text).problems().first().is_some_and(is_mistake);
    known.insert(text, can_be_read);
    can_be_read
}

/// A value that starts with a character that is often correct, so only this line is tried.
fn mark_at_start(attempts: &mut Attempts, line: &Line) {
    let Some((at, whole)) = line.value() else { return };
    let value = before_comment(whole);
    let Some(first) = value.chars().next() else { return };
    if !matches!(first, '[' | '{' | '!' | '|' | '>' | ',' | '}' | ']' | '-' | '?' | ':') || value.len() == 1 {
        return;
    }
    let is_list = value.starts_with('[') && value.ends_with(']') || value.starts_with('{') && value.ends_with('}');
    if is_list && value.contains([',', '"', '\'']) {
        // probably meant as a list or a map, so quotes would hide the mistake
        return;
    }
    let message = format!("a value that starts with {first} needs quotes if it is a text");
    let attempt = Attempt::new(at, "needs-quotes", 120, message, "put quotes around the whole value");
    attempts.add(attempt.replace(at, at + value.len(), quoted(value)));
}

fn value_without_quotes(line: &Line) -> Option<Attempt> {
    let (at, whole) = line.value()?;
    let value = before_comment(whole);
    let (message, cost) = why_quotes(value)?;
    let new = quoted(value);
    let hint = if new.len() <= 60 {
        format!("write {new}")
    } else {
        "put quotes around the whole value".into()
    };
    let attempt = Attempt::new(at, "needs-quotes", cost, message, hint);
    Some(attempt.replace(at, at + value.len(), new))
}

fn open_quote(attempts: &mut Attempts, line: &Line) {
    let Some((at, value)) = line.value() else { return };
    let Some(quote @ ('"' | '\'')) = value.chars().next() else {
        return;
    };
    let other = if quote == '"' { '\'' } else { '"' };
    if closing_quote(value).is_some() {
        return;
    }
    let shown = before_comment(value);
    if shown.ends_with(other) && shown.matches(other).count() == 1 {
        let end = at + shown.len();
        let message = format!("this value starts with {quote} and ends with {other}");
        let attempt = Attempt::new(at, "unclosed-quote", 55, message, "use the same quote at both ends");
        attempts.add(attempt.replace(end - 1, end, quote));
    }
    let message = format!("the quote {quote} that opens here is never closed");
    let hint = format!("write {quote} at the end of the value");
    // a bracket or a comma at the end belongs to the collection around the text
    let bare = shown.trim_end_matches([',', ']', '}', ')']);
    for (length, cost) in [(shown.len(), 70), (value.len(), 74), (bare.len(), 78)] {
        let end = at + length;
        attempts.add(Attempt::new(at, "unclosed-quote", cost, &message, &hint).insert(end, quote));
    }
    if shown.ends_with('\\') {
        let message = "a backslash before the last quote takes its meaning away";
        let attempt = Attempt::new(at + shown.len() - 1, "wrong-escape", 70, message, "use single quotes");
        attempts.add(attempt.replace(at, at + shown.len(), quoted(shown.trim_start_matches(quote))));
    }
}

/// `"say "hi""` and `"name" in list`
fn quotes_in_quotes(attempts: &mut Attempts, line: &Line) {
    let Some((at, whole)) = line.value() else { return };
    let Some(quote @ ('"' | '\'')) = whole.chars().next() else {
        return;
    };
    let Some(end) = closing_quote(whole) else { return };
    let value = before_comment(whole);
    let behind = value.get(end + 1..).unwrap_or_default();
    if behind.trim().is_empty() {
        return;
    }
    let is_around = value.len() > end + 1 && value.ends_with(quote);
    let inner = value.get(1..value.len() - usize::from(is_around)).unwrap_or_default();
    let place = at + end;
    if is_around {
        let message = format!("a {quote} inside of {quote} quotes ends the text too early");
        let new = if quote == '\'' {
            format!("'{}'", inner.replace("''", "'").replace('\'', "''"))
        } else if inner.contains('\'') || inner.contains('\\') {
            format!("\"{}\"", inner.replace("\\\"", "\"").replace('"', "\\\""))
        } else {
            format!("'{inner}'")
        };
        let hint = if quote == '\'' {
            "write '' for each quote inside of the text"
        } else if new.starts_with('\'') {
            "use single quotes around the whole text"
        } else {
            "write \\\" for each quote inside of the text"
        };
        let attempt = Attempt::new(place, "quote-in-quotes", 70, &message, hint);
        attempts.add(attempt.replace(at, at + value.len(), new));
        let bare = format!("{quote}{}{quote}", inner.replace(quote, ""));
        let attempt = Attempt::new(
            place,
            "quote-in-quotes",
            95,
            message,
            "remove the quotes inside of the text",
        );
        attempts.add(attempt.replace(at, at + value.len(), bare));
    }
    let message = format!("the quotes end before {}", excerpt(behind.trim_start()));
    let single = format!("'{}'", value.replace('\'', "''"));
    let cost = if is_around { 90 } else { 72 };
    let attempt = Attempt::new(
        place,
        "text-after-value",
        cost,
        message,
        "put single quotes around the whole value",
    );
    attempts.add(attempt.replace(at, at + value.len(), single));
}

/// An unquoted value over several lines with a colon or another special character in it.
fn text_of_several_lines(attempts: &mut Attempts, number: usize, line: &Line) {
    let page = attempts.page;
    let above = page
        .before(number)
        .filter_map(|above| page.line(above).map(|line| (above, line)));
    let owner = above
        .take(60)
        .find(|(_, above)| above.column < line.column || above.is_item() && above.column <= line.column);
    for (owner, start) in [Some((number, *line)), owner].into_iter().flatten() {
        let Some((at, value)) = start.value() else { continue };
        if value.starts_with(['"', '\'', '|', '>', '[', '{', '&', '*', '!']) {
            continue;
        }
        let last = page.end_of_deeper(owner);
        if last == owner {
            continue;
        }
        let Some(end) = page.line(last).map(|line| line.end()) else {
            continue;
        };
        let is_text = |below: usize| {
            page.line(below)
                .is_some_and(|below| below.is_like_key() || below.is_item())
        };
        if page.behind(owner).take_while(|below| *below <= last).any(is_text) {
            continue;
        }
        let text = page.text.get(at..end).unwrap_or_default();
        let message = "this text goes over several lines and has characters in it that mean something in YAML";
        let attempt = Attempt::new(
            at,
            "needs-quotes",
            100,
            message,
            "put single quotes around the whole text",
        );
        attempts.add(attempt.replace(at, end, format!("'{}'", text.replace('\'', "''"))));
    }
}

/// `run: echo '` with the closing quote some lines below. Block text keeps such a command as it is.
fn command_of_several_lines(attempts: &mut Attempts, number: usize, line: &Line) {
    let page = attempts.page;
    let start = |number: usize| {
        page.line(number)
            .and_then(|line| line.value().map(|(at, value)| (number, line, at, value)))
    };
    let open_mark = |value: &str| {
        let is_open = |quote: char| value.matches(quote).count() % 2 == 1 && !value.starts_with(quote);
        ['\'', '"'].into_iter().find(|quote| is_open(*quote))
    };
    let mut starts = [start(number)]
        .into_iter()
        .chain(page.before(number).take(8).map(start))
        .flatten();
    let found = starts.find_map(|(owner, start, at, value)| {
        let is_text = value.starts_with(char::is_alphabetic) && value.contains(' ') && start.column <= line.column;
        open_mark(value)
            .filter(|_| is_text)
            .map(|quote| (owner, start, at, quote))
    });
    let Some((owner, start, at, quote)) = found else { return };
    let last = page.end_of_deeper(owner);
    let below: Vec<Line> = page
        .behind(owner)
        .take_while(|below| *below <= last)
        .filter_map(|below| page.line(below))
        .collect();
    let Some(column) = below.iter().map(|below| below.column).min() else {
        return;
    };
    if !below.iter().any(|below| below.text.matches(quote).count() % 2 == 1) || column <= start.body().0 {
        return;
    }
    let newline = first_break(page.text);
    let message = "this command goes over several lines, so it has to be a block of text";
    let hint = "write | after the colon and start the command on the next line";
    let attempt = Attempt::new(at, "needs-block-text", 62, message, hint);
    attempts.add(attempt.insert(at, format!("|{newline}{}", spaces(column))));
}

/// Text after `|` or `>` on the same line, and text below with too little indentation.
pub(super) fn block_text(attempts: &mut Attempts, number: usize) {
    let page = attempts.page;
    let Some(line) = page.line(number) else { return };
    let Some((at, value)) = line.value().filter(|(_, value)| value.starts_with(['|', '>'])) else {
        return;
    };
    let mark = value.trim_start_matches(['|', '>', '-', '+', '1', '2', '3', '4', '5', '6', '7', '8', '9']);
    let behind = mark.trim_start();
    if !behind.is_empty() && !behind.starts_with('#') {
        let place = at + value.len() - behind.len();
        let message = format!(
            "nothing may come after {} on its line",
            excerpt(value.get(..1).unwrap_or_default())
        );
        let newline = first_break(page.text);
        let column = line.body().0 + page.step;
        if behind.starts_with(['<', '(', '/', '-', '=']) {
            let attempt = Attempt::new(
                place,
                "text-after-block-mark",
                60,
                &message,
                "write # before it if it is a comment",
            );
            attempts.add(attempt.insert(place, "# "));
        }
        let attempt = Attempt::new(
            place,
            "text-after-block-mark",
            85,
            &message,
            "start the text on the next line",
        );
        let start = at + value.len() - mark.len();
        attempts.add(attempt.replace(start, place, format!("{newline}{}", spaces(column))));
        let attempt = Attempt::new(
            at,
            "needs-quotes",
            95,
            message,
            "put quotes around the whole value if it is a text",
        );
        attempts.add(attempt.replace(at, at + value.len(), quoted(value)));
        return;
    }
    // the text must be deeper than the line of its header
    let wanted = line.body().0.max(line.column) + page.step;
    let numbers: Vec<usize> = page.behind(number).take(200).collect();
    let Some(first) = numbers.first().and_then(|first| page.line(*first)) else {
        return;
    };
    let smallest = line.body().0.max(line.column) + usize::from(line.column > 0 || line.pair().is_some());
    if first.column >= smallest {
        return;
    }
    let is_outside = |number: usize| {
        page.line(number).is_some_and(|below| {
            below.column <= line.column && (below.is_like_key() || below.is_item()) || below.content() == "---"
        })
    };
    let count = numbers.iter().take_while(|number| !is_outside(**number)).count();
    let all = numbers.len();
    for (count, cost) in [(count, 60), (1, 90), (all, 130)] {
        let Some(last) = count.checked_sub(1).and_then(|last| numbers.get(last)) else {
            continue;
        };
        let Some(end) = page.line(*last) else { continue };
        let message = "the text below this line needs spaces at its start, so that it belongs to this key";
        // many programs refuse a tab before the first word of the text
        let and_no_tab = if first.has_tab() { " and no tab" } else { "" };
        let hint = format!("write {wanted} spaces{and_no_tab} before each line of the text, down to line {LINE}");
        let mut attempt = Attempt::new(first.at(), "text-not-indented", cost, message, hint).name_line(end.start);
        for line in (number + 1..=*last)
            .filter_map(|number| page.line(number))
            .filter(|line| !line.is_blank())
        {
            attempt = if first.has_tab() {
                let more = line.width(page.step).saturating_sub(first.width(page.step));
                attempt.replace(line.start, line.content_at(), spaces(wanted + more))
            } else {
                attempt.insert(line.start, spaces(wanted - first.column.min(wanted)))
            };
        }
        attempts.add(attempt);
    }
}
