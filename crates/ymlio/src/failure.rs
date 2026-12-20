//! What went wrong, in words for people.

use crate::broken::{Broken, Row};
use crate::files::Problems;
use crate::output::{Colour, Ink, say_line};
use ymlio_core::Problem;
use ymlio_core::text::visible;

/// What a command says at its end.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Answer {
    Fine,
    /// A difference or a finding.
    Different,
}

pub(crate) type Result<Value, Error = Failure> = std::result::Result<Value, Error>;

/// One sentence on what is wrong, and what helps.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Message {
    pub(crate) text: String,
    /// Lines that show more, such as a possible repair.
    pub(crate) rows: Vec<Row>,
    pub(crate) tips: Vec<String>,
}

impl Message {
    /// What stands below the sentence, in colours and without characters that could change the terminal.
    pub(crate) fn lines(&self, ink: Ink) -> Vec<String> {
        let tip = |tip: &str| format!("  {} {}", ink.paint(Colour::Green, "tip:"), visible(tip));
        let rows = self.rows.iter().map(|row| match row {
            Row::Tip(text) => tip(text),
            Row::Old(_) => ink.paint(Colour::Red, &row.to_string()).into_owned(),
            Row::New(_) => ink.paint(Colour::Green, &row.to_string()).into_owned(),
            Row::Text(_) | Row::Stop(_) => row.to_string(),
        });
        rows.chain(self.tips.iter().map(|text| tip(text))).collect()
    }
}

/// Everything that kept a command from its work.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Failure {
    pub(crate) messages: Vec<Message>,
    /// The command was used in a wrong way, so its help can be of use.
    pub(crate) is_wrong_use: bool,
    /// A check that failed as it should, and no error.
    pub(crate) is_difference: bool,
}

impl Failure {
    pub(crate) fn new(text: impl Into<String>) -> Failure {
        let message = Message {
            text: text.into(),
            rows: Vec::new(),
            tips: Vec::new(),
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

    /// Adds something that helps, an empty text adds nothing.
    pub(crate) fn tip(mut self, tip: impl Into<String>) -> Failure {
        let tip = tip.into();
        if let Some(message) = self.messages.last_mut().filter(|_| !tip.is_empty()) {
            message.tips.push(tip);
        }
        self
    }

    /// Puts other tips in place of the ones that are there.
    pub(crate) fn only_tip(mut self, tip: impl Into<String>) -> Failure {
        if let Some(message) = self.messages.last_mut() {
            message.tips.clear();
        }
        self.tip(tip)
    }

    /// The same failure with the name of a file in front.
    pub(crate) fn in_file(mut self, name: &str) -> Failure {
        for message in &mut self.messages {
            message.text = format!("{name}: {}", message.text);
        }
        self
    }

    /// Joins everything that went wrong. Fine if nothing did.
    pub(crate) fn all(failures: Vec<Failure>) -> Result<()> {
        let mut all = Failure::default();
        for mut failure in failures {
            all.is_wrong_use |= failure.is_wrong_use;
            all.messages.append(&mut failure.messages);
        }
        if all.messages.is_empty() { Ok(()) } else { Err(all) }
    }

    /// Shows everything on standard error.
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

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Failure {
        let line = problem.place.map(|place| place.line);
        // a message that names a line already says enough
        let place = line.filter(|_| !problem.message.contains("line "));
        let text = match place {
            Some(line) if line > 1 => format!("{} (line {line})", problem.message),
            _ => problem.message,
        };
        Failure::new(text).tip(problem.hint)
    }
}

impl From<Broken> for Failure {
    fn from(broken: Broken) -> Failure {
        let mut failure = Failure::new(broken.message);
        if let Some(message) = failure.messages.last_mut() {
            message.rows = broken.rows;
        }
        failure
    }
}

impl From<Problems> for Failure {
    fn from(problems: Problems) -> Failure {
        const MOST_SHOWN: usize = 10;
        let hidden = problems.0.len().saturating_sub(MOST_SHOWN);
        let is_stopped = problems.0.iter().any(|problem| problem.code == "stopped");
        let mut all = Failure::default();
        for problem in problems.0.into_iter().take(MOST_SHOWN) {
            all.messages.append(&mut Failure::from(problem).messages);
        }
        if is_stopped {
            return Failure::new("stopped, nothing was changed").tip("run the command again to write the files");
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
    use ymlio_core::Place;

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
        ] {
            let failure = Failure::from(Problem::new("code", message, "").at(place(line)));
            assert_eq!(failure.messages[0].text, expected);
            assert!(failure.messages[0].tips.is_empty());
        }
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
