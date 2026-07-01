//! Attempts with colons, dashes, commas and brackets.

use super::attempt::{Attempt, Attempts, LINE, Move};
use super::page::{Line, before_comment, is_quoted, is_word};
use crate::lines::{first_break, spaces};
use crate::text::{excerpt, shown_key, shown_line, shown_value};

pub(super) fn collect(attempts: &mut Attempts, number: usize) {
    let page = attempts.page;
    let Some(line) = page.line(number) else { return };
    attempts.add_everywhere(number, space_after_colon);
    attempts.add_everywhere(number, space_after_dash);
    dash_before_column(attempts, number, &line);
    attempts.add_everywhere(number, foreign_dash);
    attempts.add_everywhere(number, foreign_colon);
    attempts.add_everywhere(number, equals_sign);
    attempts.add_everywhere(number, space_before_colon);
    attempts.add_everywhere(number, comma_at_end);
    attempts.add_everywhere(number, pairs_on_one_line);
    attempts.add_everywhere(number, stray_sign);
    missing_colon(attempts, number, &line);
    missing_dash(attempts, number, &line);
    first_item_without_dash(attempts, number, &line);
    extra_dash(attempts, &line);
    list_on_key_line(attempts, &line);
    map_on_key_line(attempts, &line);
    alias_as_key(attempts, number, &line);
    anchor_on_alias(attempts, &line);
    alias_with_keys(attempts, number, &line);
    two_tags(attempts, &line);
    item_without_key(attempts, number, &line);
    key_above_list(attempts, number, &line);
    braces_around_lines(attempts, number, &line);
    open_bracket(attempts, number, &line);
}

/// `port:80`, but not `https://x`, `80:80` and `C:\x`.
fn space_after_colon(line: &Line) -> Option<Attempt> {
    let (_, body) = line.body();
    let (key, value) = body.split_once(':')?;
    let is_key =
        is_word(key) && key.starts_with(|first: char| first.is_alphabetic() || matches!(first, '_' | '.' | '/'));
    let is_other =
        value.starts_with([':', ' ', '\t']) || value.starts_with("//") || key.len() == 1 && value.starts_with('\\');
    if !is_key || is_other || value.is_empty() {
        return None;
    }
    let at = line.body_at() + key.len() + 1;
    let message = format!("a space is missing after the colon in {}", shown_line(body));
    let cost = if line.is_item() && line.content().contains("/") {
        130
    } else {
        70
    };
    Some(
        Attempt::new(
            at,
            "no-space-after-colon",
            cost,
            message,
            "write a space after the colon",
        )
        .insert(at, " "),
    )
}

/// `name :web`
fn space_before_colon(line: &Line) -> Option<Attempt> {
    let (_, body) = line.body();
    let (key, value) = body.split_once(" :")?;
    if !is_word(key.trim_end()) || value.is_empty() || value.starts_with([' ', ':', '/']) {
        return None;
    }
    let at = line.body_at() + key.len() + 1;
    let message = format!(
        "the space has to be after the colon in {} and not before it",
        shown_line(body)
    );
    let attempt = Attempt::new(at, "no-space-after-colon", 90, message, "move it after the colon");
    Some(attempt.replace(at - 1, at + 1, ": "))
}

/// `-name: web`
fn space_after_dash(line: &Line) -> Option<Attempt> {
    let behind = line.content().strip_prefix('-')?;
    let is_item = behind
        .starts_with(|first: char| first.is_alphanumeric() || matches!(first, '"' | '\'' | '$' | '{' | '[' | '/'));
    let message = format!("a space is missing after the dash of {}", shown_line(line.content()));
    let at = line.content_at() + 1;
    is_item
        .then(|| Attempt::new(at, "no-space-after-dash", 80, message, "write a space after the dash").insert(at, " "))
}

/// `-name: web`, where the lines below show that the dash also has to move one column to the left.
fn dash_before_column(attempts: &mut Attempts, number: usize, line: &Line) {
    let page = attempts.page;
    let below = page.behind(number).next().and_then(|below| page.line(below));
    let is_one_left = below.is_some_and(|below| !below.is_item() && below.column == line.column + 1);
    if let Some(mut attempt) = space_after_dash(line).filter(|_| is_one_left && line.column > 0) {
        attempt.cost -= 5;
        attempts.add(attempt.replace(line.at() - 1, line.at(), ""));
    }
}

/// A long dash or a bullet from a web page or a word processor.
fn foreign_dash(line: &Line) -> Option<Attempt> {
    let first = line.content().chars().next()?;
    let behind = line.content().get(first.len_utf8()..)?;
    if !matches!(first, '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{2022}' | '\u{B7}') {
        return None;
    }
    let message = format!(
        "the dash of {} is not the one on the keyboard",
        shown_line(line.content())
    );
    let text = if behind.starts_with([' ', '\t']) { "-" } else { "- " };
    let at = line.content_at();
    let attempt = Attempt::new(at, "foreign-dash", 40, message, "write - and a space after it");
    Some(attempt.replace(at, at + first.len_utf8(), text))
}

fn foreign_colon(line: &Line) -> Option<Attempt> {
    let (_, body) = line.body();
    let colon = body.find(['\u{FF1A}', '\u{FE55}', '\u{2236}'])?;
    let length = body.get(colon..)?.chars().next()?.len_utf8();
    let is_followed = body.get(colon + length..)?.starts_with(' ') || body.len() == colon + length;
    let at = line.body_at() + colon;
    let message = format!("the colon in {} is not the one on the keyboard", shown_line(body));
    let attempt = Attempt::new(at, "foreign-colon", 40, message, "write : and a space after it");
    Some(attempt.replace(at, at + length, if is_followed { ":" } else { ": " }))
}

/// A stray character before a key, such as `` `name: web `` or the + of a diff.
fn stray_sign(line: &Line) -> Option<Attempt> {
    let content = line.content();
    let first = content.chars().next()?;
    let key = content
        .get(1..)?
        .split_once(':')
        .filter(|(_, rest)| rest.is_empty() || rest.starts_with(' '))?
        .0;
    if !matches!(first, '`' | '\'' | '"' | '+' | '*' | '>' | '|') || !is_word(key.trim_start()) {
        return None;
    }
    let message = format!("there is a {first} before the key {}", excerpt(key.trim_start()));
    let at = line.content_at();
    let attempt = Attempt::new(at, "stray-sign", 80, message, "remove it");
    let instead = if first == '+' { " " } else { "" };
    Some(attempt.replace(at, at + 1, instead))
}

/// `port = 80` and `port => 80`
fn equals_sign(line: &Line) -> Option<Attempt> {
    let (_, body) = line.body();
    let (before, behind) = body.split_once('=')?;
    let key = before.trim_end();
    if !is_word(key) || key.starts_with('-') || behind.starts_with('=') || line.pair().is_some() {
        return None;
    }
    let value = behind.trim_start_matches('>').trim_start();
    if value.ends_with(['(', '{', '[', '`']) || value.ends_with("\"\"\"") || value.is_empty() {
        // the start of a string in program code
        return None;
    }
    let at = line.body_at() + before.len();
    let message = format!("{} has an equals sign, but YAML needs a colon there", shown_line(body));
    let attempt = Attempt::new(at, "equals-sign", 100, message, "write a colon and a space");
    let end = line.body_at() + body.len() - value.len();
    Some(attempt.replace(line.body_at() + key.len(), end, ": "))
}

fn comma_at_end(line: &Line) -> Option<Attempt> {
    let (_, value) = line.value()?;
    let is_in_brackets = line.content().starts_with(['{', '[']);
    if is_in_brackets || !value.ends_with([',', ';']) {
        return None;
    }
    let at = line.end() - 1;
    let message = "there is a comma at the end of this line, as in JSON";
    let message = if value.ends_with(';') {
        "there is a semicolon at the end of this line"
    } else {
        message
    };
    Some(Attempt::new(at, "extra-comma", 90, message, "remove it").replace(at, at + 1, ""))
}

fn missing_colon(attempts: &mut Attempts, number: usize, line: &Line) {
    let page = attempts.page;
    let (column, body) = line.body();
    if line.pair().is_some() || body.is_empty() {
        return;
    }
    let start = line.body_at();
    let shown = before_comment(body);
    let below = page.behind(number).next().and_then(|below| page.line(below));
    let has_value_below = below.is_some_and(|below| {
        below.column > line.column || below.column == line.column && below.is_item() && !line.is_item()
    });
    let above = page.before(number).filter_map(|above| page.line(above));
    let above = above
        .take_while(|above| above.column >= line.column)
        .find(|above| above.column == line.column);
    let is_between_keys = below.is_some() && above.is_some_and(|above| above.is_like_key() && !above.is_item());
    if is_word(shown) && shown.contains(char::is_alphanumeric) && !shown.ends_with(':') {
        let message = format!("a colon is missing after {}", shown_key(shown));
        let is_parent_of_item =
            line.is_item() && below.is_some_and(|below| below.column > column && below.is_like_key());
        let cost = match (has_value_below, is_parent_of_item) {
            (_, true) => 50,
            // a very long word is part of the value above, not a key
            (true, _) if shown.len() > 40 => 140,
            (true, _) => 90,
            _ if is_between_keys && !line.is_item() => 105,
            _ => 170,
        };
        let attempt = Attempt::new(
            start + shown.len(),
            "missing-colon",
            cost,
            message,
            "write a colon at the end of this line",
        );
        attempts.add(attempt.insert(start + shown.len(), ":"));
    }
    if let Some((key, value)) = shown.split_once([' ', '\t']) {
        let is_key = is_word(key) && key.starts_with(char::is_alphabetic) && !key.contains(['/', '(', '.']);
        // the other keys of the item show that the first one was meant as a key too
        let is_first_key = line.is_item() && below.is_some_and(|below| below.column == column && below.is_like_key());
        let cost = if is_first_key { 60 } else { 115 };
        if is_key && !value.trim().is_empty() && (is_first_key || !line.is_item()) {
            let message = format!("a colon is missing after {}", shown_key(key));
            let key = key.to_string();
            attempts.add_everywhere(number, move |line| {
                let (_, body) = line.body();
                let behind = body.strip_prefix(key.as_str())?;
                let is_same = line.pair().is_none() && behind.starts_with(' ') && !behind.trim().is_empty();
                let at = line.body_at() + key.len();
                let attempt = Attempt::new(at, "missing-colon", cost, &message, "write a colon after the key");
                is_same.then(|| attempt.insert(at, ":"))
            });
        }
    }
}

fn missing_dash(attempts: &mut Attempts, number: usize, line: &Line) {
    let page = attempts.page;
    let message = "this line is among the items of a list, but it has no dash";
    let hint = "write - and a space before it";
    let around = page.before(number).take(8).chain(page.behind(number).take(8));
    let body_fits = |other: Line| other.is_item() && other.body().0 == line.column && other.column + 2 == line.column;
    if !line.is_item() && line.pair().is_some() && around.filter_map(|other| page.line(other)).any(body_fits) {
        let attempt = Attempt::new(line.at(), "missing-dash", 125, message, hint);
        attempts.add(attempt.replace(line.at() - 2, line.at(), "- "));
    }
    let above = page.before(number).filter_map(|above| page.line(above));
    let item = above
        .take_while(|above| above.column >= line.column)
        .find(|above| above.column == line.column);
    let below = page.behind(number).next().and_then(|below| page.line(below));
    let is_beside = |other: Option<Line>| other.is_some_and(|other| other.is_item() && other.column == line.column);
    if line.is_item() || line.content().starts_with('-') || !is_beside(item) && !is_beside(below) {
        return;
    }
    let cost = if line.pair().is_some_and(|pair| pair.value.is_empty()) {
        190
    } else {
        130
    };
    attempts.add(Attempt::new(line.at(), "missing-dash", cost, message, hint).insert(line.at(), "- "));
}

/// A second entry got a dash and the first one has none. Both have the same key, so they cannot be one map.
fn first_item_without_dash(attempts: &mut Attempts, number: usize, line: &Line) {
    let Some(pair) = line.pair().filter(|_| line.is_item()) else {
        return;
    };
    let page = attempts.page;
    let lines = page.before(number).filter_map(|above| Some((above, page.line(above)?)));
    let keys: Vec<(usize, Line)> = lines
        .take_while(|(_, above)| above.column >= line.column)
        .filter(|(_, above)| above.column == line.column)
        .take_while(|(_, above)| !above.is_item() && above.pair().is_some())
        .collect();
    let is_same = |(_, above): &(usize, Line)| above.pair().is_some_and(|above| above.key == pair.key);
    let Some((first, top)) = keys.last().filter(|_| keys.iter().any(is_same)) else {
        return;
    };
    let width = line.body().0 - line.column;
    let message = "this line belongs to the first item of the list below, but it has no dash";
    let dash = |hint| {
        let attempt = Attempt::new(top.at(), "missing-dash", 100, message, hint);
        attempt.insert(top.at(), format!("-{}", spaces(width - 1)))
    };
    attempts.add(if first + 1 < number {
        dash("write - and a space before it, and indent its other lines too").move_lines(Move {
            first: first + 1,
            last: number - 1,
            from: 0,
            to: width,
        })
    } else {
        dash("write - and a space before it")
    });
}

/// `- name: a, port: 80`, which needs braces.
fn pairs_on_one_line(line: &Line) -> Option<Attempt> {
    let (_, body) = line.body();
    let pair = line.pair()?;
    let is_key = |text: &str| {
        let key = text.split_once(": ").map_or("", |(key, _)| key.trim());
        is_word(key) || is_quoted(key)
    };
    let mut entries = pair.value.split(", ").skip(1).peekable();
    if pair.value.starts_with(['{', '[']) || entries.peek().is_none() || !entries.all(is_key) {
        return None;
    }
    let start = line.body_at();
    let body = body.trim_end_matches(',');
    let message = "several keys on one line need braces around them";
    let attempt = Attempt::new(
        start,
        "missing-braces",
        85,
        message,
        "write { before them and } after them",
    );
    let (open, close) = if line.is_item() { ("{ ", " }") } else { ("- { ", " }") };
    Some(attempt.replace(start, line.end(), format!("{open}{body}{close}")))
}

/// `base: &base *other`
fn anchor_on_alias(attempts: &mut Attempts, line: &Line) {
    let Some((at, value)) = line.whole_value() else { return };
    let Some((anchor, alias)) = value.split_once(' ') else {
        return;
    };
    if anchor.starts_with('&') && alias.trim_start().starts_with('*') {
        let message = "an alias cannot get an anchor of its own";
        let hint = format!("remove {}", shown_value(anchor));
        let attempt = Attempt::new(at, "anchor-on-alias", 80, message, hint);
        attempts.add(attempt.replace(at, at + value.len() - alias.trim_start().len(), ""));
    }
}

/// A list among keys whose own key is missing. The keys of its items often tell which one.
fn key_above_list(attempts: &mut Attempts, number: usize, line: &Line) {
    const KNOWN: [(&str, &str); 16] = [
        ("task", "steps"),
        ("script", "steps"),
        ("bash", "steps"),
        ("checkout", "steps"),
        ("uses", "steps"),
        ("run", "steps"),
        ("job", "jobs"),
        ("stage", "stages"),
        ("job_name", "scrape_configs"),
        ("containerPort", "ports"),
        ("mountPath", "volumeMounts"),
        ("alert", "rules"),
        ("record", "rules"),
        ("hosts", "rules"),
        ("host", "rules"),
        ("in", "parameters"),
    ];
    let Some(pair) = line.pair().filter(|_| line.is_item()) else {
        return;
    };
    let Some((_, name)) = KNOWN.iter().find(|(first, _)| *first == pair.key) else {
        return;
    };
    let above = attempts
        .page
        .before(number)
        .filter_map(|above| attempts.page.line(above));
    let above = above
        .take_while(|above| above.column >= line.column)
        .find(|above| above.column == line.column);
    if !above.is_some_and(|above| !above.is_item() && above.pair().is_some()) {
        return;
    }
    let newline = first_break(attempts.page.text);
    let message = "a list cannot be beside keys, so the line with its own key is missing";
    let hint = format!("write {} above it, if that is its key", excerpt(&format!("{name}:")));
    let attempt = Attempt::new(line.at(), "missing-key", 105, message, hint);
    attempts.add(attempt.insert(line.start, format!("{}{name}:{newline}", spaces(line.column))));
}

/// `- image: web` among the keys of a map.
fn extra_dash(attempts: &mut Attempts, line: &Line) {
    let width = line.body().0 - line.column;
    if !line.is_item() || width == 0 || line.pair().is_none() {
        return;
    }
    let message = "this line starts with a dash, but the lines around it are keys of a map";
    let at = line.content_at();
    for (cost, instead) in [(160, 0), (175, width)] {
        let attempt = Attempt::new(at, "unexpected-dash", cost, message, "remove the dash");
        attempts.add(attempt.replace(at, at + width, spaces(instead)));
    }
}

/// `ports: - 80`
fn list_on_key_line(attempts: &mut Attempts, line: &Line) {
    let Some(pair) = line.pair().filter(|pair| pair.value.starts_with("- ")) else {
        return;
    };
    let message = "a list cannot start on the line of its key";
    let attempt = Attempt::new(
        pair.value_at,
        "collection-on-key-line",
        70,
        message,
        "start the list on the next line",
    );
    let newline = first_break(attempts.page.text);
    let indentation = spaces(line.body().0 + attempts.page.step);
    attempts.add(attempt.replace(pair.colon + 1, pair.value_at, format!("{newline}{indentation}")));
}

/// `web: image: nginx`
fn map_on_key_line(attempts: &mut Attempts, line: &Line) {
    let Some(pair) = line.pair() else { return };
    let Some((key, _)) = pair.value.split_once(':') else {
        return;
    };
    let is_inner_key = is_word(key) && key.starts_with(char::is_alphabetic);
    let is_pair = pair
        .value
        .get(key.len() + 1..)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
    if !is_inner_key || !is_pair {
        return;
    }
    let message = "two keys cannot be on the same line";
    let hint = "start the second key on the next line";
    let attempt = Attempt::new(pair.value_at, "second-colon", 135, message, hint);
    let newline = first_break(attempts.page.text);
    let indentation = spaces(line.body().0 + attempts.page.step);
    attempts.add(attempt.replace(pair.colon + 1, pair.value_at, format!("{newline}{indentation}")));
}

/// `*base` on its own line among keys, meant as `<<: *base`.
fn alias_as_key(attempts: &mut Attempts, number: usize, line: &Line) {
    let name = line.content();
    let is_alias = name.strip_prefix('*').is_some_and(is_word);
    let page = attempts.page;
    let is_beside_key = |other: Option<usize>| {
        let other = other.and_then(|other| page.line(other));
        other.is_some_and(|other| other.column == line.column && other.pair().is_some())
    };
    if !is_alias || !is_beside_key(page.before(number).next()) && !is_beside_key(page.behind(number).next()) {
        return;
    }
    let message = format!(
        "{} is alone on its line beside keys, so it is not the value of any key",
        shown_value(name)
    );
    let hint = format!("write {}", shown_line(&format!("<<: {name}")));
    attempts.add(Attempt::new(line.at(), "alias-beside-keys", 60, message, hint).insert(line.at(), "<<: "));
}

/// `web: *base` with more keys below, meant as `<<: *base`.
fn alias_with_keys(attempts: &mut Attempts, number: usize, line: &Line) {
    let page = attempts.page;
    let Some(pair) = line.pair().filter(|pair| pair.key != "<<") else {
        return;
    };
    let alias = before_comment(pair.value);
    let below = page.behind(number).next().and_then(|below| page.line(below));
    let Some(below) = below.filter(|below| below.column > line.body().0 && below.pair().is_some()) else {
        return;
    };
    if !alias.strip_prefix('*').is_some_and(is_word) {
        return;
    }
    let message = format!(
        "{} has an alias as its value and keys below it, but it can have only one of them",
        excerpt(pair.key)
    );
    let hint = format!(
        "write {} on a line of its own below it",
        shown_line(&format!("<<: {alias}"))
    );
    let newline = first_break(page.text);
    let attempt = Attempt::new(pair.value_at, "alias-beside-keys", 60, message, hint);
    attempts.add(attempt.replace(
        pair.colon + 1,
        pair.value_at,
        format!("{newline}{}", spaces(below.column)),
    ));
    let Some(attempt) = attempts.list.pop() else { return };
    attempts.add(attempt.insert(pair.value_at, "<<: "));
}

/// `!ImportValue !Join [...]` in CloudFormation, which allows one short form per line.
fn two_tags(attempts: &mut Attempts, line: &Line) {
    let Some((at, value)) = line.whole_value() else { return };
    let mut words = value.split(' ').filter(|word| !word.is_empty());
    let (Some(first), Some(second)) = (words.next(), words.next()) else {
        return;
    };
    let Some(name) = first
        .strip_prefix('!')
        .filter(|name| second.starts_with('!') && is_word(name))
    else {
        return;
    };
    let (Some(pair), Some(rest)) = (line.pair(), value.get(first.len()..)) else {
        return;
    };
    let message = format!("a value can have only one tag, but there are {first} and {second}");
    let long = format!("Fn::{name}:");
    let hint = format!("write {} on the next line in place of {first}", excerpt(&long));
    let newline = first_break(attempts.page.text);
    let indentation = spaces(line.body().0 + attempts.page.step);
    let attempt = Attempt::new(at, "two-tags", 80, message, hint);
    let end = at + value.len() - rest.trim_start().len();
    attempts.add(attempt.replace(pair.colon + 1, end, format!("{newline}{indentation}{long} ")));
}

/// `- AzureCLI@2` and `- actions/checkout@v4` with keys below, where the first key is missing.
fn item_without_key(attempts: &mut Attempts, number: usize, line: &Line) {
    let page = attempts.page;
    let (_, body) = line.body();
    let value = before_comment(body);
    let below = page.behind(number).next().and_then(|below| page.line(below));
    let has_keys_below = below.is_some_and(|below| below.column > line.column && below.pair().is_some());
    let has_version = value
        .split_once('@')
        .is_some_and(|(_, version)| version.contains(|sign: char| sign.is_ascii_digit()));
    if !line.is_item() || line.pair().is_some() || !has_keys_below || !is_word(value) || !has_version {
        return;
    }
    let key = if value.contains('/') { "uses" } else { "task" };
    let message = format!(
        "{} needs a key before it, because keys follow below",
        shown_value(value)
    );
    let hint = format!("write {}", shown_line(&format!("{key}: {value}")));
    let at = line.body_at();
    attempts.add(Attempt::new(at, "missing-key", 45, message, hint).insert(at, format!("{key}: ")));
}

/// `rules: {` with items below and the closing brace on its own line.
fn braces_around_lines(attempts: &mut Attempts, number: usize, line: &Line) {
    let page = attempts.page;
    let Some((at, mark)) = line.value() else { return };
    let close = match mark {
        "{" => "}",
        "[" => "]",
        _ => return,
    };
    let last = page
        .behind(number)
        .take(500)
        .filter_map(|below| page.line(below))
        .find(|below| below.content() == close);
    let Some(last) = last else { return };
    let message = format!("a list with dashes cannot be inside {mark} {close}");
    let attempt = Attempt::new(
        at,
        "mark-in-brackets",
        88,
        message,
        format!("remove the {mark} and the {close}"),
    );
    attempts.add(attempt.replace(at, at + 1, "").replace(last.at(), last.at() + 1, ""));
}

fn open_bracket(attempts: &mut Attempts, number: usize, line: &Line) {
    let Some((at, value)) = line.value() else { return };
    let Some(first @ ('[' | '{')) = value.chars().next() else {
        return;
    };
    let value = before_comment(value);
    let mut open = Vec::new();
    for mark in value.chars() {
        match mark {
            '[' => open.push(']'),
            '{' => open.push('}'),
            ']' | '}' if open.last() == Some(&mark) => drop(open.pop()),
            _ => {}
        }
    }
    if open.is_empty() {
        return;
    }
    let message = format!("the {first} that opens here is never closed");
    let marks: String = open.iter().rev().collect();
    let page = attempts.page;
    let end = at + value.trim_end_matches(',').len();
    let here = Attempt::new(
        at,
        "unclosed-bracket",
        75,
        &message,
        format!("write {marks} at the end of this line"),
    );
    attempts.add(here.replace(end, at + value.len(), &marks));
    // the entries can continue below
    let inside = page.behind(number).take_while(|below| {
        page.line(*below)
            .is_some_and(|below| below.column > line.column || below.content().starts_with([']', '}']))
    });
    for (place, last) in inside.take(12).enumerate() {
        let Some(last) = page.line(last) else { break };
        let cost = 85 + u32::try_from(place).unwrap_or(0);
        let hint = format!("write {marks} at the end of line {LINE}");
        let attempt = Attempt::new(at, "unclosed-bracket", cost, &message, hint).name_line(last.start);
        attempts.add(attempt.insert(last.end(), &marks));
    }
}

/// Attempts for the exact place that the parser reported.
pub(super) fn at_mark(attempts: &mut Attempts, code: &str, at: usize) {
    let text = attempts.page.text;
    let Some(mark) = text.get(at..).and_then(|rest| rest.chars().next()) else {
        return;
    };
    match code {
        "missing-comma" => {
            let end = text.get(..at).unwrap_or_default().trim_end().len();
            if text.get(..end).is_some_and(|before| before.ends_with('$')) {
                // the braces of `${{ x }}` belong to one text
                return;
            }
            let message = "a comma is missing between two entries in brackets";
            attempts.add(Attempt::new(end, "missing-comma", 60, message, "write a comma here").insert(end, ","));
        }
        "extra-comma" if mark == ',' => {
            let message = "this comma has no meaning here";
            attempts.add(Attempt::new(at, "extra-comma", 85, message, "remove it").replace(at, at + 1, ""));
        }
        "extra-bracket" if matches!(mark, ']' | '}') => {
            let message = format!("this {mark} closes nothing");
            attempts.add(Attempt::new(at, "extra-bracket", 85, message, "remove it").replace(at, at + 1, ""));
        }
        "wrong-bracket" if matches!(mark, ']' | '}') => {
            let right = if mark == ']' { '}' } else { ']' };
            let message = format!("this {mark} does not match the open bracket");
            let attempt = Attempt::new(at, "wrong-bracket", 70, message, format!("write {right} here"));
            attempts.add(attempt.replace(at, at + 1, right));
            let message = format!("a {right} is missing before this {mark}");
            attempts
                .add(Attempt::new(at, "wrong-bracket", 80, message, format!("write {right} here")).insert(at, right));
        }
        _ => {}
    }
}
