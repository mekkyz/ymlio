//! Attempts for lines that are no YAML: placeholders, comments of other languages, commands around a file.

use super::attempt::{Attempt, Attempts};
use super::page::{Line, closing_quote, is_quoted, is_word};
use crate::invisible::{is_wide_space, name};
use crate::lines::first_break;
use crate::text::excerpt;

pub(super) fn collect(attempts: &mut Attempts, number: usize) {
    attempts.add_everywhere(number, long_document_mark);
    attempts.add_everywhere(number, placeholder);
    attempts.add_everywhere(number, markdown);
    attempts.add_everywhere(number, foreign_comment);
    attempts.add_everywhere(number, arrow);
    attempts.add_everywhere(number, invisible);
    attempts.add_everywhere(number, entities);
    text_around(attempts, number);
    merge_conflict(attempts, number);
    unknown_line(attempts, number);
}

/// Takes the text of a line out and leaves the line itself, so that all other lines keep their numbers.
fn clear(attempt: Attempt, line: &Line) -> Attempt {
    attempt.replace(line.start, line.start + line.text.len(), "")
}

/// `...`, `(...)`, `<...>` and `[...]`, where something was left out.
fn placeholder(line: &Line) -> Option<Attempt> {
    let content = line.content();
    let dots = content
        .trim_start_matches("- ")
        .trim_matches(['(', ')', '[', ']', '<', '>', '{', '}', ' ', '#', '*']);
    let has_dots = dots.starts_with("..") || dots.starts_with('\u{2026}') || dots == ".";
    let has_line = ["----", "====", "****", "~~~~"]
        .iter()
        .any(|line| content.starts_with(line));
    let is_line = has_line
        || content.len() > 3
            && content
                .chars()
                .all(|character| matches!(character, '-' | '=' | '*' | '~' | '_'));
    if !has_dots && !is_line || dots.starts_with("../") || line.pair().is_some() {
        return None;
    }
    let message = format!(
        "{} is no YAML, it seems to stand for something that was left out",
        excerpt(content)
    );
    Some(clear(
        Attempt::new(line.at(), "placeholder", 50, message, "remove this line"),
        line,
    ))
}

/// `----` between two documents.
fn long_document_mark(line: &Line) -> Option<Attempt> {
    let content = line.text.trim_end();
    let is_mark = content.len() > 3 && content.len() < 8 && content.bytes().all(|byte| byte == b'-') && line.start > 0;
    let message = format!("{} has too many dashes to divide two documents", excerpt(content));
    let attempt = Attempt::new(line.start, "long-document-mark", 35, message, "write ---");
    is_mark.then(|| attempt.replace(line.start, line.start + content.len(), "---"))
}

fn markdown(line: &Line) -> Option<Attempt> {
    let message = "this line is a mark of Markdown and no YAML";
    let attempt = Attempt::new(line.at(), "markdown", 20, message, "remove the lines with ```");
    line.content().starts_with("```").then(|| clear(attempt, line))
}

/// `// why` and `/* why */` on a line of its own or behind a value.
fn foreign_comment(line: &Line) -> Option<Attempt> {
    const MARKS: [&str; 6] = ["//", "/*", "--", ";", "<!--", "*/"];
    let content = line.content();
    let message = "a comment starts with # in YAML";
    if !content.starts_with("---") && MARKS.iter().any(|mark| content.starts_with(mark)) {
        let attempt = Attempt::new(
            line.at(),
            "foreign-comment",
            55,
            message,
            "write # at the start of this line",
        );
        return Some(attempt.insert(line.at(), "# "));
    }
    let (at, value) = line.value()?;
    let place = [" //", " /*", " -- ", " <!--"]
        .iter()
        .filter_map(|mark| value.find(mark))
        .min()?
        + 1;
    // behind a value that is already complete, it can be nothing else
    let is_behind_quotes = value.get(..place).is_some_and(|before| is_quoted(before.trim_end()));
    let attempt = Attempt::new(
        at + place,
        "foreign-comment",
        if is_behind_quotes { 35 } else { 90 },
        message,
        "write # before this comment",
    );
    Some(attempt.insert(at + place, "# "))
}

/// `key: value <--- why`, as people mark a line in a question.
fn arrow(line: &Line) -> Option<Attempt> {
    const ARROWS: [&str; 10] = [
        "<--", "<==", "<<<", "-->", "==>", "--->", "\u{2190}", "\u{2192}", "<- ", "^",
    ];
    let content = line.content();
    let message = "this remark is no YAML";
    if content.starts_with("<<:") || content.starts_with("<<<<<<<") {
        return None;
    }
    if ARROWS.iter().any(|arrow| content.starts_with(arrow)) {
        let attempt = Attempt::new(
            line.at(),
            "foreign-comment",
            60,
            message,
            "write # before it, then it is a comment",
        );
        return Some(attempt.insert(line.at(), "# "));
    }
    if let Some((at, value)) = line.value()
        && let Some(end) = closing_quote(value)
        && let Some(rest) = value
            .get(end + 1..)
            .filter(|rest| rest.trim_start().starts_with(['<', '(']))
    {
        let place = at + value.len() - rest.trim_start().len();
        let attempt = Attempt::new(
            place,
            "foreign-comment",
            65,
            message,
            "write # before it, then it is a comment",
        );
        return Some(attempt.insert(place, if rest.starts_with(' ') { "# " } else { " # " }));
    }
    let place = ARROWS
        .iter()
        .filter_map(|arrow| line.text.find(&format!(" {arrow}")))
        .min()?
        + 1;
    let attempt = Attempt::new(
        line.start + place,
        "foreign-comment",
        65,
        message,
        "write # before it, then it is a comment",
    );
    let is_comment = line.text.get(..place).is_some_and(|before| before.contains(" #"));
    (!is_comment).then(|| attempt.insert(line.start + place, "# "))
}

/// Characters that look like a space or like nothing.
fn invisible(line: &Line) -> Option<Attempt> {
    let (place, character) = line
        .text
        .char_indices()
        .find(|(_, character)| name(*character).is_some() || character.is_control() && *character != '\t')?;
    let is_space = is_wide_space(character);
    let what = name(character).unwrap_or("control character");
    let message = if is_space {
        format!(
            "there are characters that look like a space but are none (U+{:04X}, {what})",
            u32::from(character)
        )
    } else {
        format!(
            "there is a character that nobody sees (U+{:04X}, {what})",
            u32::from(character)
        )
    };
    let hint = if is_space { "write normal spaces" } else { "remove it" };
    let replaced = |character: char| {
        if is_wide_space(character) {
            Some(' ')
        } else {
            (name(character).is_none() && (!character.is_control() || character == '\t')).then_some(character)
        }
    };
    let new: String = line.text.chars().filter_map(replaced).collect();
    let code = if is_space {
        "foreign-space"
    } else {
        "invisible-character"
    };
    let attempt = Attempt::new(line.start + place, code, 40, message, hint);
    Some(attempt.replace(line.start, line.start + line.text.len(), new))
}

/// `&quot;web&quot;`, copied from the source of a web page.
fn entities(line: &Line) -> Option<Attempt> {
    const ENTITIES: [(&str, &str); 6] = [
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&apos;", "'"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&amp;", "&"),
    ];
    let place = ENTITIES.iter().filter_map(|(entity, _)| line.text.find(entity)).min()?;
    let new = ENTITIES
        .iter()
        .fold(line.text.to_string(), |text, (entity, sign)| text.replace(entity, sign));
    let message = "there are signs from the source of a web page, such as &quot;";
    let attempt = Attempt::new(
        line.start + place,
        "web-page-signs",
        50,
        message,
        "write the signs themselves",
    );
    Some(attempt.replace(line.start, line.start + line.text.len(), new))
}

/// A line that could be the first one of a file.
fn is_start(line: &Line) -> bool {
    line.content() == "---" || line.is_like_key() || line.is_item()
}

/// A line that has a key behind some signs, so it is more than a text around the file.
fn is_almost_key(line: &Line) -> bool {
    let content = line.content();
    let rest = content.trim_start_matches(['{', '[', '"', '\'', '`', '+', ' ']);
    rest.split_once(':').is_some_and(|(key, value)| {
        is_word(key.trim_matches(['"', '\''])) && (value.is_empty() || value.starts_with(' '))
    })
}

/// Commands, file names and outputs of programs above and below the YAML, as in `cat <<EOF`.
fn text_around(attempts: &mut Attempts, number: usize) {
    const MOST_LINES: usize = 12;
    let page = attempts.page;
    let Some(line) = page.line(number) else { return };
    let before = page.before(number).count();
    if before < MOST_LINES {
        let mut solid = page
            .solid
            .iter()
            .filter_map(|solid| page.line(*solid).map(|line| (*solid, line)));
        let first = solid.next();
        let start = solid.take(MOST_LINES).find(|(_, line)| is_start(line));
        if let (Some((top, first)), Some((start, _))) = (first, start)
            && !is_start(&first)
        {
            let message = format!(
                "{} is no YAML, it does not belong to the file",
                excerpt(first.content())
            );
            let hint = if start == top + 1 {
                "remove this line".to_string()
            } else {
                format!("remove the lines {} to {start}", top + 1)
            };
            let is_file_name = first.content().ends_with([':', 'l']) && first.content().contains(".y");
            let cost = match (is_file_name, is_almost_key(&first)) {
                (true, _) => 55,
                (_, true) => 140,
                _ => 85,
            };
            let mut attempt = Attempt::new(first.at(), "text-around", cost, message, hint);
            for line in (top..start).filter_map(|number| page.line(number)) {
                attempt = clear(attempt, &line);
            }
            attempts.add(attempt.clone());
            // the line that ends the command
            let last = page.solid.last().and_then(|last| page.line(*last));
            if let Some(last) = last.filter(|last| !is_start(last) && last.at() > line.start) {
                attempt.cost += 2;
                attempts.add(clear(attempt, &last));
            }
        }
    }
    let rest: Vec<Line> = page
        .behind(number)
        .take(MOST_LINES)
        .filter_map(|below| page.line(below))
        .collect();
    let is_end = rest.len() < MOST_LINES && !rest.iter().any(is_start) && !line.is_like_key() && !line.is_item();
    if is_end && before > 0 {
        let message = format!("{} is no YAML, it does not belong to the file", excerpt(line.content()));
        let hint = if rest.is_empty() {
            "remove this line"
        } else {
            "remove everything from this line on"
        };
        let cost = if is_almost_key(&line) { 160 } else { 110 };
        let mut attempt = Attempt::new(line.at(), "text-around", cost, message, hint);
        for line in [line].iter().chain(&rest) {
            attempt = clear(attempt, line);
        }
        attempts.add(attempt);
    }
}

/// Keeps the first version of each conflict.
fn merge_conflict(attempts: &mut Attempts, number: usize) {
    let page = attempts.page;
    let is_mark = |line: &Line, mark: &str| line.text.starts_with(mark);
    if !page.line(number).is_some_and(|line| {
        ["<<<<<<<", "=======", ">>>>>>>"]
            .iter()
            .any(|mark| is_mark(&line, mark))
    }) {
        return;
    }
    let Some(first) = page.lines.iter().find(|line| is_mark(line, "<<<<<<<")) else {
        return;
    };
    let message = "git left a conflict in this file that nobody has solved yet";
    for (keeps_first, cost) in [(true, 30), (false, 35)] {
        let hint = if keeps_first {
            "this keeps the first version of each conflict and removes the other one"
        } else {
            "this keeps the second version of each conflict and removes the other one"
        };
        let mut attempt = Attempt::new(first.start, "merge-conflict", cost, message, hint);
        let mut side = None;
        for line in &page.lines {
            let (is_start, is_end) = (is_mark(line, "<<<<<<<"), is_mark(line, ">>>>>>>"));
            if is_start {
                side = Some(true);
            } else if is_mark(line, "|||||||") || is_mark(line, "=======") && side.is_some() {
                side = Some(false);
            }
            let is_word = is_start || is_end || is_mark(line, "=======") || is_mark(line, "|||||||");
            if is_word || side.is_some_and(|is_first| is_first != keeps_first) {
                attempt = clear(attempt, line);
            }
            if is_end {
                side = None;
            }
        }
        attempts.add(attempt);
    }
}

/// The last way out: a line that is neither a key nor an item.
fn unknown_line(attempts: &mut Attempts, number: usize) {
    let page = attempts.page;
    let Some(line) = page.line(number) else { return };
    if line.is_like_key() || line.is_item() || line.content().starts_with('-') {
        return;
    }
    let message = format!(
        "{} is neither a key with a value nor an item of a list",
        excerpt(line.content())
    );
    let attempt = Attempt::new(
        line.at(),
        "unknown-line",
        210,
        message,
        "remove this line, or write # before it",
    );
    attempts.add(attempt.insert(line.at(), "# "));
}

/// Attempts for the marks at the start of a document.
pub(super) fn between_documents(attempts: &mut Attempts, code: &str, number: usize) {
    let page = attempts.page;
    let Some(line) = page.line(number) else { return };
    let newline = first_break(page.text);
    match code {
        "directive-without-document" => {
            let directives = page.solid.iter().filter_map(|solid| page.line(*solid));
            let Some(last) = directives.take_while(|line| line.text.starts_with('%')).last() else {
                return;
            };
            if !line.text.starts_with("%YAML ") && !line.text.starts_with("%TAG ") {
                return;
            }
            let message = "a line that starts with % needs a line with --- below it";
            let attempt = Attempt::new(line.at(), code_name(code), 50, message, "write --- on the next line");
            attempts.add(attempt.insert(last.end(), format!("{newline}---")));
        }
        "second-value" => {
            let message = "a second text starts here, but the first one is already complete";
            let attempt = Attempt::new(
                line.at(),
                code_name(code),
                170,
                message,
                "write a line with --- before it",
            );
            attempts.add(attempt.insert(line.start, format!("---{newline}")));
        }
        "collection-on-key-line" => {
            let Some(value) = line.text.strip_prefix("--- ") else {
                return;
            };
            let start = line.start + line.text.len() - value.trim_start().len();
            let message = "a map cannot start on the line of the ---";
            let attempt = Attempt::new(start, code_name(code), 50, message, "start it on the next line");
            attempts.add(attempt.replace(line.start + 3, start, newline));
        }
        "blank-line-too-deep" => {
            let message = "this empty line has more spaces than the text below it";
            let mut attempt = Attempt::new(
                line.start,
                code_name(code),
                30,
                message,
                "remove the spaces on this line",
            );
            for line in page
                .lines
                .iter()
                .filter(|line| line.is_blank() && !line.text.is_empty())
            {
                attempt = clear(attempt, line);
            }
            attempts.add(attempt);
        }
        _ => {}
    }
}

fn code_name(code: &str) -> &'static str {
    [
        "directive-without-document",
        "second-value",
        "collection-on-key-line",
        "blank-line-too-deep",
    ]
    .into_iter()
    .find(|name| *name == code)
    .unwrap_or("second-value")
}
