//! What went wrong, in words for people.

use crate::broken::{Broken, Row};
use crate::command_line::command_in;
use crate::files::Problems;
use crate::output::{Colour, Ink, say_line, tip_line};
use confq_core::text::visible;
use confq_core::{Problem, json};

/// What the exit code says about a command that worked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Answer {
    Fine,
    /// A difference or a finding.
    Different,
}

pub(crate) type Result<Value, Error = Failure> = std::result::Result<Value, Error>;

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Message {
    pub(crate) text: String,
    /// For `--format json`, so that a script does not have to read the text.
    pub(crate) code: Option<&'static str>,
    /// Lines that show more, such as a possible repair.
    pub(crate) rows: Vec<Row>,
    pub(crate) tips: Vec<String>,
    pub(crate) cause: Cause,
}

/// What a program has to know about a message.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct Cause {
    /// As in a [`Problem`], empty if the message only names paths.
    pub(crate) code: &'static str,
    pub(crate) line: Option<usize>,
    /// True if a path leads to nothing.
    pub(crate) is_missing: bool,
}

impl Cause {
    pub(crate) const MISSING: Cause = Cause {
        code: "",
        line: None,
        is_missing: true,
    };

    pub(crate) fn of(code: &'static str) -> Cause {
        Cause {
            code,
            ..Cause::default()
        }
    }
}

impl From<&Problem> for Cause {
    fn from(problem: &Problem) -> Cause {
        Cause {
            code: problem.code,
            line: problem.place.map(|place| place.line),
            is_missing: problem.is_missing(),
        }
    }
}

impl Message {
    /// Everything below the sentence.
    pub(crate) fn lines(&self, ink: Ink) -> Vec<String> {
        let rows = self.rows.iter().map(|row| match row {
            Row::Tip(text) => tip_line(text, ink),
            Row::Old(_) => ink.paint(Colour::Red, &row.to_string()).into_owned(),
            Row::New(_) => ink.paint(Colour::Green, &row.to_string()).into_owned(),
            Row::Text(_) | Row::Stop(_) => row.to_string(),
        });
        rows.chain(self.tips.iter().map(|tip| tip_line(tip, ink))).collect()
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Failure {
    pub(crate) messages: Vec<Message>,
    /// Adds a line about the help of the command.
    pub(crate) is_wrong_use: bool,
    /// No error, so the exit code is 1.
    pub(crate) is_difference: bool,
}

impl Failure {
    pub(crate) fn new(text: impl Into<String>) -> Failure {
        let message = Message {
            text: text.into(),
            code: None,
            rows: Vec::new(),
            tips: Vec::new(),
            cause: Cause::default(),
        };
        Failure {
            messages: vec![message],
            ..Failure::default()
        }
    }

    pub(crate) fn wrong_use(text: impl Into<String>) -> Failure {
        Failure {
            is_wrong_use: true,
            ..Failure::new(text)
        }
    }

    pub(crate) fn because(mut self, cause: impl Into<Cause>) -> Failure {
        if let Some(message) = self.messages.last_mut() {
            message.cause = cause.into();
        }
        self
    }

    /// Adds a tip, unless it is empty.
    pub(crate) fn tip(mut self, tip: impl Into<String>) -> Failure {
        let tip = tip.into();
        if let Some(message) = self.messages.last_mut().filter(|_| !tip.is_empty()) {
            message.tips.push(tip);
        }
        self
    }

    pub(crate) fn only_tip(mut self, tip: impl Into<String>) -> Failure {
        if let Some(message) = self.messages.last_mut() {
            message.tips.clear();
        }
        self.tip(tip)
    }

    /// Marks a value that is not the one that a `--where` or a test of a patch wants.
    pub(crate) fn has_other_value(mut self, has_other_value: bool) -> Failure {
        if let Some(message) = self.messages.last_mut().filter(|_| has_other_value) {
            message.code = Some("other-value");
        }
        self
    }

    pub(crate) fn in_file(mut self, name: &str) -> Failure {
        for message in &mut self.messages {
            message.text = format!("{name}: {}", message.text);
        }
        self
    }

    /// Joins several failures, none of them is `Ok`.
    pub(crate) fn all(failures: Vec<Failure>) -> Result<()> {
        let mut all = Failure::default();
        for mut failure in failures {
            all.is_wrong_use |= failure.is_wrong_use;
            all.messages.append(&mut failure.messages);
        }
        if all.messages.is_empty() { Ok(()) } else { Err(all) }
    }

    pub(crate) fn show(&self, command: &str) {
        let ink = Ink::for_messages();
        let mut has_more = false;
        for message in &self.messages {
            if has_more {
                say_line("");
            }
            let heading = ink.paint(Colour::Red, "error:");
            say_line(&format!("{heading} {}", visible(&message.text)));
            let lines = message.lines(ink);
            has_more = !lines.is_empty();
            if has_more {
                say_line("");
            }
            lines.iter().for_each(|line| say_line(line));
        }
        if self.is_wrong_use {
            say_line("");
            say_line(&format!("See '{command} --help' for examples."));
        }
    }
}

impl Failure {
    pub(crate) fn as_json(&self) -> String {
        let error = |message: &Message| {
            let tips: Vec<String> = message.tips.iter().map(|tip| json::string(tip)).collect();
            let command = message.tips.iter().find_map(|tip| command_in(tip));
            format!(
                "    {{\"message\": {}, \"code\": {}, \"tips\": [{}], \"command\": {}}}",
                json::string(&message.text),
                message.code.map_or("null".into(), json::string),
                tips.join(", "),
                command.map_or("null".into(), |command| json::string(&command))
            )
        };
        let errors: Vec<String> = self.messages.iter().map(error).collect();
        format!("{{\n  \"errors\": [\n{}\n  ]\n}}\n", errors.join(",\n"))
    }
}

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Failure {
        let cause = Cause::from(&problem);
        // a message that names a line already says enough
        let place = cause.line.filter(|_| !names_a_line(&problem.message));
        let text = match place {
            Some(line) if line > 1 => format!("{} (line {line})", problem.message),
            _ => problem.message,
        };
        Failure::new(text).tip(problem.hint).because(cause)
    }
}

/// True for `on line 12` and `lines 3 and 7`, and not for a name such as `pipeline` or `line 2.yml`.
fn names_a_line(message: &str) -> bool {
    let words = message.split(' ');
    words.clone().zip(words.skip(1)).any(|(word, number)| {
        let number = number.trim_end_matches([',', ':', ')']);
        let is_number = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
        is_number && matches!(word.trim_start_matches('('), "line" | "lines")
    })
}

impl From<Broken> for Failure {
    fn from(broken: Broken) -> Failure {
        let cause = Cause {
            code: "broken",
            line: Some(broken.line),
            is_missing: false,
        };
        let mut failure = Failure::new(broken.message).because(cause);
        if let Some(message) = failure.messages.last_mut() {
            message.rows = broken.rows;
        }
        failure
    }
}

impl From<Problems> for Failure {
    fn from(problems: Problems) -> Failure {
        const MOST_SHOWN: usize = 10;
        if problems.0.iter().any(|problem| problem.code == "stopped") {
            return Failure::new("stopped, nothing was changed").tip("run the command again to write the files");
        }
        let hidden = problems.0.len().saturating_sub(MOST_SHOWN);
        let mut all = Failure::default();
        for problem in problems.0.into_iter().take(MOST_SHOWN) {
            all.messages.append(&mut Failure::from(problem).messages);
        }
        if hidden > 0 {
            all.messages
                .append(&mut Failure::new(format!("and {hidden} more problems")).messages);
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use confq_core::Place;

    #[test]
    fn a_problem_shows_its_line_once() {
        let place = |line| Place {
            offset: 0,
            line,
            column: 1,
        };
        for (message, line, expected) in [
            ("the list has 2 items", 9, "the list has 2 items (line 9)"),
            ("line 2 uses the anchor &x", 1, "line 2 uses the anchor &x"),
            ("the map is empty", 1, "the map is empty"),
            ("a is there (lines 3 and 7)", 7, "a is there (lines 3 and 7)"),
            ("a is there on line 3, and b", 7, "a is there on line 3, and b"),
            // a name can have the word too
            ("pipeline is a number", 4, "pipeline is a number (line 4)"),
            (
                "the file line 2.yml is empty",
                4,
                "the file line 2.yml is empty (line 4)",
            ),
            ("\"line 2\" is a number", 4, "\"line 2\" is a number (line 4)"),
        ] {
            let failure = Failure::from(Problem::new("code", message, "").at(place(line)));
            assert_eq!(failure.messages[0].text, expected);
            assert!(failure.messages[0].tips.is_empty());
            assert_eq!(failure.messages[0].cause.line, Some(line));
        }
    }

    #[test]
    fn a_failure_keeps_its_cause_with_another_name_and_tips() {
        let problem = Problem::new("no-such-key", "there is nothing at a", "add it");
        let failure = Failure::from(problem).in_file("web.yml").only_tip("look at it");
        let cause = failure.messages[0].cause;
        assert_eq!((cause.code, cause.is_missing), ("no-such-key", true));
        assert_eq!(Failure::new("nothing").messages[0].cause, Cause::default());
    }

    #[test]
    fn many_problems_are_cut_and_a_stop_says_only_that() {
        let many = Problems(
            (0..12)
                .map(|number| Problem::new("x", format!("{number}"), ""))
                .collect(),
        );
        let failure = Failure::from(many);
        assert_eq!(
            (failure.messages.len(), failure.messages[10].text.as_str()),
            (11, "and 2 more problems")
        );
        let stopped = Failure::from(Problems(vec![Problem::new("stopped", "stopped", "")]));
        assert_eq!(stopped.messages[0].text, "stopped, nothing was changed");
    }
}
