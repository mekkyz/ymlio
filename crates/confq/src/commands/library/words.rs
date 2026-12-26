//! What an answer says. It can end in a log, so it has the words of the language and no value or comment of a file.

use super::language::Language;
use crate::failure::{Cause, Failure, Message};
use confq_core::program::PROGRAM;
use confq_core::text::visible;
use confq_core::{Advice, Json, Note, json};

/// The codes of problems whose messages name only paths, lines and documents.
const OPEN_CODES: &[&str] = &[
    "bare-pair",
    "comment-in-brackets",
    "directive",
    "double-key",
    "empty-value",
    "endless-alias",
    "json-comment",
    "long-key",
    "lost-anchor",
    "merge-without-map",
    "no-null",
    "no-place",
    "no-such-document",
    "no-such-item",
    "no-such-key",
    "not-a-list",
    "not-a-map",
    "not-a-table",
    "open-quote",
    "other-action",
    "other-package",
    "other-type",
    "several-documents",
    "several-items",
    "several-places",
    "template",
    "template-action",
    "through-alias",
    "too-deep",
    "too-large",
    "wrong-character",
    "wrong-path",
    "wrong-step",
    "whole-table",
    "wrong-value",
];

const MORE_DOCUMENTS: &str = "this is more than one document";

/// The key is there, and only the path is wrong.
const KEY_WITH_DOT: &str = ", write it in double quotes because of the dot";

pub(super) fn is_key_with_dot(message: &str) -> bool {
    message.contains(KEY_WITH_DOT)
}

/// What the program says in front of all names in a list.
const ITEM_NAMES: &str = ": the items have the ";

/// Leaves out what a message can show of a file or a new value.
pub(super) fn without_values(mut failure: Failure, path: &str, file: &str) -> Failure {
    let start = if path.is_empty() { "" } else { &format!("{path}: ") };
    for message in &mut failure.messages {
        if let Some((text, line)) = without_action(&message.text) {
            message.text = text;
            // only the template knows if something is there
            message.cause = Cause {
                code: "template-action",
                line,
                is_missing: false,
            };
            continue;
        }
        if is_key_with_dot(&message.text) {
            message.cause.is_missing = false;
        }
        let Cause { code, line, .. } = message.cause;
        message.text = match code {
            "" => continue,
            "broken" if Json::of_name(file).is_named() => {
                format!("this is not valid JSON (line {})", line.unwrap_or(1))
            }
            "broken" => format!("this is not valid YAML (line {})", line.unwrap_or(1)),
            "broken-toml" => format!("this is not valid TOML (line {})", line.unwrap_or(1)),
            "broken-hcl" => format!("this is not valid HCL (line {})", line.unwrap_or(1)),
            "broken-env" => format!("this is not a valid .env file (line {})", line.unwrap_or(1)),
            "broken-ini" => format!("this is not a valid INI file (line {})", line.unwrap_or(1)),
            "deep-toml" => {
                let limit = message.text.rsplit(": ").next().unwrap_or_default();
                format!("{limit} (line {})", line.unwrap_or(1))
            }
            "broken-value" => format!("{start}the new value is not valid YAML"),
            "other-comment" => format!("{start}a comment would be lost"),
            "unknown-alias" => format!("{start}an alias has no anchor before it"),
            code if OPEN_CODES.contains(&code) => match message.text.split_once(ITEM_NAMES) {
                Some((before, _)) => format!("{before}: no item of the list has this value"),
                None => continue,
            },
            _ => match message.text.split_once(" cannot be read: ") {
                Some((definition, _)) if definition.contains("the definition around line ") => {
                    format!("{definition} cannot be read")
                }
                _ => format!("{start}this is not possible here"),
            },
        };
    }
    failure
}

/// The same sentence without the action, because a password can stand in it, and the line that it names.
fn without_action(text: &str) -> Option<(String, Option<usize>)> {
    let (before, rest) = text.split_once("the template action ")?;
    let (_, rest) = rest.rsplit_once(" on line ")?;
    let (line, rest) = rest.split_once(' ')?;
    // nothing can be added below an action
    let rest = rest.split_once(". The rest").map_or(rest, |(rest, _)| rest);
    // the path of the whole document is empty
    let before = before
        .strip_suffix(": : ")
        .map_or(before.into(), |name| format!("{name}: "));
    let before = before.strip_prefix(": ").unwrap_or(&before);
    Some((
        format!("{before}a template action on line {line} {rest}"),
        line.parse().ok(),
    ))
}

/// The sentence of the program, with the words of the language in place of its flags.
pub(super) fn error_text(message: &Message, language: Language) -> String {
    let create = language.switch("create");
    let mut text = message.text.replace("--create adds ", &format!("{create} adds "));
    if let Some((sentence, list)) = text.split_once(", choose one with --document:\n") {
        text = match list.split_whitespace().next() {
            Some(first) => {
                let argument = language.argument("document", first);
                format!("{sentence}, choose one such as {argument}:\n{list}")
            }
            None => MORE_DOCUMENTS.into(),
        };
    }
    if text.ends_with(MORE_DOCUMENTS) {
        text = "the new value has more than one document".into();
    }
    // nobody wants to create it below a wrong key
    if let Some((before, _)) = text
        .split_once(". The rest of the path")
        .filter(|_| is_key_with_dot(&text))
    {
        text = before.into();
    }
    if text.contains(" in place of [-") {
        text.push_str(", items cannot be counted from the end");
    }
    let names_the_right_one = text.contains(" typo of ") || text.contains(", but there is ");
    // the whole text would show the old one
    let hides_tip = names_the_right_one || message.cause.code == "other-package";
    for tip in &message.tips {
        if [
            "if it is mounted into a container",
            "close the quote ",
            "check the quotes ",
        ]
        .iter()
        .any(|start| tip.starts_with(start))
        {
            text.push_str(&format!(", {tip}"));
        } else if tip.starts_with("--create adds") {
            text.push_str(&format!(", {create} adds it as a new key"));
        } else if let Some(example) = tip.strip_prefix("name a key in it, or write all of it as ") {
            let what = match (example.starts_with('['), language) {
                (true, Language::Python) => "a list of dicts",
                (true, Language::JavaScript) => "a list of objects",
                (false, Language::Python) => "a dict",
                (false, Language::JavaScript) => "an object",
            };
            text.push_str(&format!(", so name a key in it, or pass {what}"));
        } else if tip.starts_with("name a key in it") {
            text.push_str(", so name a key in it");
        } else if tip == "delete it instead" {
            text.push_str(", so delete it instead");
        } else if tip.starts_with("every entry is [*]") {
            text.push_str(", every entry is [*]");
        } else if tip.starts_with("did you mean ") && !hides_tip {
            text.push_str(&format!(", {tip}"));
        }
    }
    text
}

pub(super) fn note_text(note: &Note, language: Language) -> String {
    let parse = language.switch("parse");
    // a comment comes last, and so does a tip for the shell
    let command = format!(", {PROGRAM} set ");
    let ends = [": #", ": //", ": /*", ", and in bash", &command]
        .into_iter()
        .filter_map(|end| note.message.find(end));
    let text = ends.min().and_then(|end| note.message.get(..end));
    let text = text.unwrap_or(&note.message);
    match note.advice {
        // a password such as !a1 is a type for YAML
        _ if text.contains(" of the type ") => "the value has another type now".into(),
        None => text.into(),
        Some(Advice::ChangeComment) => format!("{text}, 'VALUE # COMMENT' with {parse} changes both"),
        Some(Advice::KeepAsText) if text.starts_with("the value was ") => text.into(),
        Some(Advice::KeepAsText) if text.ends_with(" is read as a comment") => {
            "the end of the new value is read as a comment".into()
        }
        Some(_) => format!("not every program reads the new value as it looks, without {parse} it is a text"),
    }
}

/// A note in JSON.
pub(super) fn note(text: &str, line: Option<usize>) -> String {
    format!("{{{}}}", with_line(text, line))
}

/// An answer that says what is wrong.
pub(super) fn error(text: &str, line: Option<usize>, code: &str) -> String {
    let message = with_line(text, line);
    format!("{{\"error\": {{{message}, \"code\": \"{code}\"}}}}")
}

/// The code for a script. The pages promise these words, so they stay when a message changes.
pub(super) fn code(cause: Cause, is_saving: bool) -> &'static str {
    match cause.code {
        "changed" => "file-changed",
        _ if is_saving => "not-written",
        _ if cause.is_missing => "missing",
        "broken" | "broken-toml" | "broken-hcl" | "broken-env" | "broken-ini" => "not-valid",
        "broken-value" | "no-null" | "not-a-table" | "other-package" | "too-deep" | "wrong-value" => "wrong-value",
        "double-key" | "several-documents" | "several-items" | "several-places" => "several-places",
        "no-such-document" | "no-such-item" | "no-such-key" | "wrong-path" | "wrong-step" => "wrong-path",
        "other-type" => "other-type",
        "template" | "template-action" => "template",
        "through-alias" => "alias",
        _ => "not-possible",
    }
}

fn with_line(text: &str, line: Option<usize>) -> String {
    let line = line.map_or("null".to_string(), |line| line.to_string());
    format!("\"message\": {}, \"line\": {line}", json::string(&visible(text)))
}
