//! The messages that wait. A text is left out if a newer one of the same file waits right behind it.

use super::message::{Field, Incoming, parse};
use super::whole_text;
use std::collections::VecDeque;
use std::sync::mpsc::Receiver;
use std::time::Duration;

/// Longer texts are not needed to know what a message is about.
const LONG: usize = 10_000;

pub(super) struct Waiting<'m> {
    messages: &'m Receiver<Incoming>,
    taken: VecDeque<Incoming>,
}

impl<'m> Waiting<'m> {
    pub(super) fn new(messages: &'m Receiver<Incoming>) -> Waiting<'m> {
        Waiting {
            messages,
            taken: VecDeque::new(),
        }
    }

    /// The next message. `None` if there is none in this time, or never one again.
    pub(super) fn next(&mut self, time: Option<Duration>) -> Option<Incoming> {
        let mut next = self.taken.pop_front().or_else(|| match time {
            Some(time) => self.messages.recv_timeout(time).ok(),
            None => self.messages.recv().ok(),
        })?;
        self.taken.extend(self.messages.try_iter());
        if self.taken.is_empty() {
            return Some(next);
        }
        let changed = changed_file(&next);
        while changed.is_some() && self.taken.front().and_then(changed_file) == changed {
            next = self.taken.pop_front()?;
            self.taken.extend(self.messages.try_iter());
        }
        Some(next)
    }
}

/// The file whose whole text a message changes.
fn changed_file(incoming: &Incoming) -> Option<String> {
    let Incoming::Message(content) = incoming else {
        return None;
    };
    let outline = String::from_utf8(without_long_texts(content)).ok()?;
    let tree = parse(&outline)?;
    let message = Field::of(&tree)?;
    let is_change = message.get("method")?.text()? == "textDocument/didChange" && message.get("id").is_none();
    whole_text(message).filter(|_| is_change)?;
    let uri = message.get("params.textDocument.uri")?.text()?;
    (!uri.is_empty()).then_some(uri)
}

/// A message of 5 MB is read ten times as fast without the text in it.
fn without_long_texts(content: &[u8]) -> Vec<u8> {
    let mut found = Vec::new();
    let mut rest = content;
    while let Some(quote) = rest.iter().position(|byte| *byte == b'"') {
        let (before, text) = rest.split_at(quote + 1);
        let (text, behind) = text.split_at(length_of_text(text));
        found.extend_from_slice(before);
        if text.len() < LONG {
            found.extend_from_slice(text);
        }
        let end = behind.len().min(1);
        let (quote, behind) = behind.split_at(end);
        found.extend_from_slice(quote);
        rest = behind;
    }
    found.extend_from_slice(rest);
    found
}

/// How far it is to the quote at the end.
fn length_of_text(text: &[u8]) -> usize {
    let mut length = 0;
    while let Some(rest) = text.get(length..)
        && let Some(sign) = rest.iter().position(|byte| matches!(byte, b'"' | b'\\'))
    {
        length += sign;
        if text.get(length) == Some(&b'"') {
            return length;
        }
        // the sign behind it is never the end
        length += 2;
    }
    text.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    fn change(uri: &str, text: &str) -> String {
        let document = format!(r#"{{"uri":"{uri}","version":1}}"#);
        format!(
            r#"{{"method":"textDocument/didChange","params":{{"contentChanges":[{{"text":"{text}"}}],"textDocument":{document}}}}}"#
        )
    }

    /// What is left of messages that all wait at once.
    fn left(messages: &[String]) -> Vec<String> {
        let (sender, receiver) = channel();
        for message in messages {
            sender.send(Incoming::Message(message.clone().into_bytes())).unwrap();
        }
        drop(sender);
        let mut waiting = Waiting::new(&receiver);
        let mut left = Vec::new();
        while let Some(Incoming::Message(content)) = waiting.next(Some(Duration::ZERO)) {
            left.push(String::from_utf8(content).unwrap());
        }
        left
    }

    #[test]
    fn an_old_text_is_left_out_if_a_newer_one_waits() {
        let long = r#"a: \"b\\\" \\"#.repeat(LONG);
        let texts = [
            change("a", "1"),
            change("a", &long),
            change("a", r#"\"}"#),
            change("a", "4"),
        ];
        assert_eq!(left(&texts), texts[3..]);
        assert_eq!(left(&texts[..2]), texts[1..2]);
        assert_eq!(left(&texts[..1]), texts[..1]);
    }

    #[test]
    fn nothing_else_is_left_out() {
        let part = change("a", "x").replace(r#"{"text""#, r#"{"range":{},"text""#);
        let hover = r#"{"id":1,"method":"textDocument/hover","params":{"textDocument":{"uri":"a"}}}"#;
        let close = r#"{"method":"textDocument/didClose","params":{"textDocument":{"uri":"a"}}}"#;
        let far = "x".repeat(LONG);
        for messages in [
            // the answer is about the text before it
            [change("a", "1"), hover.into(), change("a", "2")],
            [change("a", "1"), change("b", "1"), change("a", "2")],
            [change("a", "1"), part.clone(), part],
            [change("a", "1"), close.into(), change("a", "2")],
            [change("a", "1"), "no JSON".into(), change("a", "2")],
            [change(&far, "1"), change(&far, "2"), change("", "3")],
        ] {
            assert_eq!(left(&messages), messages);
        }
    }

    #[test]
    fn only_long_texts_are_taken_out() {
        let long = r#"\"\\"#.repeat(LONG);
        for (message, expected) in [
            (
                format!(r#"{{"a":"{long}","b":["c\"","{long}"]}}"#),
                r#"{"a":"","b":["c\"",""]}"#,
            ),
            (format!(r#"{{"a":"{long}"#), r#"{"a":""#),
            (r#"{"a\\":1,"#.to_string(), r#"{"a\\":1,"#),
            (r#""\"#.to_string(), r#""\"#),
            (String::new(), ""),
        ] {
            let outline = without_long_texts(message.as_bytes());
            assert_eq!(String::from_utf8(outline).unwrap(), expected);
        }
    }
}
