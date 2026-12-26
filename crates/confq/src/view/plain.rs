//! The view for screen readers and simple terminals: questions and answers, and no line depends on the one before it.

use super::Options;
use super::outline::{EntryId, Holds, first_line};
use super::past::PastQuestion;
use super::pen::clean;
use super::plural_is;
use super::session::{Saved, Session, Tone};
use crate::output::plural;
use confq_core::preview::{Preview, Side};
use confq_core::{Path, ReadAs, Result};
use std::io::{self, BufRead, Write};

const HELP: &str = "\
A number opens an entry. back goes up, top goes to the top.
more goes on with a long list. path PATH goes to a path.
read reads out every line of the open entry, with its comments.
find WORD looks in names, values and comments.
set VALUE changes the open value. text VALUE writes it as a text,
yaml VALUE as a number, a list or another kind.
add KEY: VALUE adds an entry, in a list add VALUE.
delete removes the open entry.
undo takes back the last change, redo makes it again.
traps lists values that programs read differently than people.
apart FOLDER takes the open map apart into files.
history reads out the older values.
repair makes the possible repair of a file that cannot be read.
changes reads out what is changed. save asks and writes the file.
quit ends.
";
const MOST_SHOWN: usize = 30;

enum Next {
    Show,
    Wait,
    End,
}

struct Plain<'a> {
    session: Session,
    options: &'a Options,
    at: EntryId,
    /// The entries that a number opens.
    list: Vec<EntryId>,
    /// How many of them were read out.
    said: usize,
    /// They are from different places, so each one says where it is.
    is_found: bool,
    input: &'a mut dyn BufRead,
    output: &'a mut dyn Write,
}

pub(super) fn run(
    session: Session,
    options: &Options,
    input: &mut dyn BufRead,
    output: &mut dyn Write,
) -> io::Result<()> {
    let mut plain = Plain {
        at: if options.line.is_some() {
            session.here.unwrap_or(0)
        } else {
            0
        },
        session,
        options,
        list: Vec::new(),
        said: 0,
        is_found: false,
        input,
        output,
    };
    plain.welcome()?;
    let mut next = Next::Show;
    loop {
        match next {
            Next::Show => plain.show()?,
            Next::Wait => {}
            Next::End => return Ok(()),
        }
        let Some(line) = plain.ask("> ")? else {
            return plain.output.write_all(b"\n");
        };
        next = plain.answer(&line)?;
    }
}

impl Plain<'_> {
    fn say(&mut self, text: &str) -> io::Result<()> {
        writeln!(self.output, "{}", clean(text))
    }

    fn ask(&mut self, question: &str) -> io::Result<Option<String>> {
        write!(self.output, "{question}")?;
        self.output.flush()?;
        let mut line = String::new();
        let count = self.input.read_line(&mut line)?;
        Ok((count > 0).then(|| line.trim_end_matches(['\n', '\r']).to_string()))
    }

    fn welcome(&mut self) -> io::Result<()> {
        self.session.wait_for_traps();
        if let Some((_, text)) = self.session.message.take() {
            self.say(&text)?;
        }
        let outline = &self.session.outline;
        let traps = match self.session.trapped.len() {
            0 => String::new(),
            count => format!(", {}", plural(count, "trap")),
        };
        let lines = plural(outline.line_count(), "line");
        let text = format!("{}, {lines}{traps}. Type help for the commands.", self.session.name);
        self.say(&text)?;
        if let Some(problem) = self.session.outline.problem.clone() {
            let line = problem.place.map_or(1, |place| place.line);
            let repair = self.session.repair_in_words();
            // the repair says better what to do
            let hint = if repair.is_none() { problem.hint } else { String::new() };
            let text = format!("The file cannot be read from line {line}: {}. {hint}", problem.message);
            self.say(text.trim_end())?;
            if let Some(words) = self.session.looks_like {
                return self.say(&format!("This is not YAML, it looks like {words}."));
            }
            if let Some(words) = repair {
                let text = format!("Possible repair: {words}. Type repair to make it, nothing is written before save.");
                return self.say(&text);
            }
            return Ok(());
        }
        if !self.session.can_save() {
            return self.say("This came from standard input and cannot be saved. changes reads out what is changed.");
        }
        self.say("Nothing is written before you type save. A closed terminal loses your changes.")
    }

    fn show(&mut self) -> io::Result<()> {
        if self.session.outline.entries.is_empty() {
            let has_comments = !self.session.outline.text.trim().is_empty();
            let start = if has_comments {
                "There are only comments here, read reads them out."
            } else {
                "There is no entry here."
            };
            return self.say(&format!("{start} add KEY: VALUE adds the first entry."));
        }
        let outline = &self.session.outline;
        let name = if outline.is_hidden(self.at) {
            "The top".into()
        } else {
            outline.path_for_people(self.at)
        };
        self.list = outline.children(self.at).collect();
        if self.list.is_empty() {
            let line = outline.lines_of(self.at).0 + 1;
            let text = format!("{name}, line {line}: {}", self.describe(self.at, ""));
            return self.say(&text);
        }
        let count = entries(self.list.len());
        self.say(&format!("{name}, {count}:"))?;
        (self.said, self.is_found) = (0, false);
        self.read_out()
    }

    fn read_out(&mut self) -> io::Result<()> {
        self.session.wait_for_traps();
        let next: Vec<_> = self
            .list
            .iter()
            .copied()
            .enumerate()
            .skip(self.said)
            .take(MOST_SHOWN)
            .collect();
        for (number, id) in next {
            let (place, comment) = if self.is_found {
                (
                    self.place_of(id),
                    super::search::comment_of(&self.session.outline, id, &self.session.words),
                )
            } else {
                (String::new(), None)
            };
            let comment = comment
                .map(|comment| format!(", comment {comment}"))
                .unwrap_or_default();
            let text = format!("{}. {}{comment}", number + 1, self.describe(id, &place));
            self.say(&text)?;
            self.said = number + 1;
        }
        match self.list.len().saturating_sub(self.said) {
            0 => Ok(()),
            hidden => self.say(&format!("There are {hidden} more, type more to go on.")),
        }
    }

    fn place_of(&self, id: EntryId) -> String {
        let outline = &self.session.outline;
        let parent = outline.entry(id).parent.filter(|parent| !outline.is_hidden(*parent));
        parent.map_or(String::new(), |parent| {
            format!(" in {}", outline.path_for_people(parent))
        })
    }

    /// With the comments above it.
    fn read_lines(&mut self) -> io::Result<()> {
        const MOST_LINES: usize = 200;
        let outline = &self.session.outline;
        if outline.line_count() == 0 {
            return self.say("There is no line here.");
        }
        let (mut first, last) = if outline.entries.is_empty() {
            (0, outline.line_count() - 1)
        } else {
            outline.lines_of(self.at)
        };
        while first > 0 && outline.line(first - 1).trim_start().starts_with('#') {
            first -= 1;
        }
        let lines: Vec<String> = (first..=last)
            .take(MOST_LINES)
            .map(|line| format!("line {}: {}", line + 1, outline.line(line).trim()))
            .collect();
        for line in lines {
            self.say(&line)?;
        }
        match (last + 1 - first).saturating_sub(MOST_LINES) {
            0 => Ok(()),
            hidden => self.say(&format!("There are {hidden} more lines, open an entry to read less.")),
        }
    }

    fn describe(&self, id: EntryId, place: &str) -> String {
        let outline = &self.session.outline;
        let entry = outline.entry(id);
        let name = match outline.title(id) {
            Some(title) if entry.key.is_none() && !entry.is_document() => format!("item {}, {title}", entry.index),
            _ if entry.key.is_none() && !entry.is_document() => format!("item {}", entry.index),
            _ => outline.name(id),
        };
        let value = match entry.holds {
            _ if entry.has_action => format!("{}, {}", first_line(&entry.text), outline.describe(id)),
            Holds::Text | Holds::Date => first_line(&entry.text),
            Holds::Number => format!("{}, a number", entry.text),
            Holds::Alias => format!("points to another place, {}", entry.text),
            Holds::Switch => entry.text.to_string(),
            Holds::Map | Holds::List | Holds::Nothing => outline.describe(id),
        };
        // a full stop would sound like a part of the value
        let trap = self.session.trap(id).map(|trap| format!(", trap: {}", trap.message));
        let double = if entry.is_double {
            ", this key appears twice"
        } else {
            ""
        };
        format!("{name}{place}: {value}{}{double}", trap.unwrap_or_default())
    }

    fn say_message(&mut self) -> io::Result<()> {
        let Some((tone, text)) = self.session.message.take() else {
            return Ok(());
        };
        let start = if tone == Tone::Bad { "Not possible: " } else { "" };
        self.say(&format!("{start}{text}"))
    }

    fn change(&mut self, change: impl FnOnce(&mut Session, EntryId) -> Result<()>) -> io::Result<Next> {
        let at = self.session.outline.entry(self.at).identity;
        self.session.choose(self.at);
        if let Err(problem) = change(&mut self.session, self.at) {
            self.session.say_problem(&problem);
        }
        let found = self.session.outline.with_identity(at);
        self.at = found.or(self.session.here).unwrap_or(0);
        self.say_message()?;
        Ok(Next::Wait)
    }

    fn answer(&mut self, line: &str) -> io::Result<Next> {
        let line = line.trim();
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        self.session.message = None;
        self.session.wait_for_traps();
        match word {
            "" => return Ok(Next::Show),
            "read" => self.read_lines()?,
            "more" if self.said < self.list.len() => self.read_out()?,
            "more" => self.say("That was all.")?,
            "repair" => {
                if let Err(problem) = self.session.repair() {
                    self.session.say_problem(&problem);
                }
                self.at = 0;
                self.say_message()?;
                return Ok(if self.session.outline.problem.is_none() {
                    Next::Show
                } else {
                    Next::Wait
                });
            }
            "q" | "quit" if self.session.is_changed() && rest != "now" => {
                let text = format!(
                    "{}. Type save to write the file, or quit now to leave without it.",
                    self.session.difference.summary
                );
                self.say(&text)?;
            }
            "q" | "quit" => return Ok(Next::End),
            "b" | "back" => match self.session.outline.entry(self.at).parent {
                Some(parent) => {
                    self.at = parent;
                    return Ok(Next::Show);
                }
                None => self.say("This is the top.")?,
            },
            "top" => {
                self.at = 0;
                return Ok(Next::Show);
            }
            "path" => return self.go_to_path(rest),
            "f" | "find" => {
                self.session.find(rest);
                self.list = self.session.found.clone();
                let lines = self.session.found_lines.clone();
                for line in lines {
                    let text = format!("line {}: {}", line + 1, self.session.outline.line(line).trim());
                    self.say(&text)?;
                }
                return self.read_found("found");
            }
            "traps" => {
                self.list = self.session.trapped.clone();
                return self.read_found("with a trap");
            }
            "set" | "text" | "yaml" => {
                let read_as = match word {
                    "text" => ReadAs::Text,
                    "yaml" => ReadAs::Yaml,
                    _ => ReadAs::LikeBefore,
                };
                if self.session.outline.entry(self.at).is_collection() {
                    self.say("First open a single value with its number.")?;
                } else {
                    return self.change(|session, at| session.set(at, rest, read_as));
                }
            }
            "add" => {
                return self.change(|session, _| {
                    let around = session.place_for_new_entry()?;
                    session.add(around, rest)
                });
            }
            "delete" if self.session.outline.entry(self.at).is_document() => {
                self.say("First open an entry with its number.")?;
            }
            "delete" => {
                let parent = self.session.outline.entry(self.at).parent;
                let parent = parent.map(|parent| self.session.outline.entry(parent).identity);
                let next = self.change(|session, at| session.delete(at))?;
                let around = parent.and_then(|parent| self.session.outline.with_identity(parent));
                self.at = around.unwrap_or(0);
                return Ok(next);
            }
            "u" | "undo" => return self.change(|session, _| session.undo()),
            "redo" => return self.change(|session, _| session.redo()),
            "apart" => return self.take_apart(rest),
            "history" => return self.read_history(),
            "c" | "changes" => self.read_changes()?,
            "s" | "save" => self.save()?,
            "?" | "help" => self.output.write_all(HELP.as_bytes())?,
            number => {
                let chosen = number.parse::<usize>().ok().and_then(|number| number.checked_sub(1));
                if let Some(id) = chosen.and_then(|place| self.list.get(place)) {
                    self.at = *id;
                    return Ok(Next::Show);
                }
                let numbers = match self.list.len() {
                    0 => String::new(),
                    count => format!("a number from 1 to {count}, or "),
                };
                self.say(&format!("I do not know {number}. Type {numbers}help."))?;
            }
        }
        Ok(Next::Wait)
    }

    fn go_to_path(&mut self, typed: &str) -> io::Result<Next> {
        let document = self.session.outline.entry(self.at).document;
        let found = typed
            .parse::<Path>()
            .map(|path| self.session.outline.find(document, &path));
        match found {
            Ok(Some(id)) => {
                self.at = id;
                return Ok(Next::Show);
            }
            Ok(None) => self.say(&format!("There is nothing at {typed}."))?,
            Err(problem) => self.say(&format!("{problem}."))?,
        }
        Ok(Next::Wait)
    }

    fn read_found(&mut self, what: &str) -> io::Result<Next> {
        let count = entries(self.list.len());
        self.say(&format!("{count} {what}."))?;
        (self.said, self.is_found) = (0, true);
        self.read_out()?;
        Ok(Next::Wait)
    }

    fn read_changes(&mut self) -> io::Result<()> {
        if self.session.is_gone() {
            return self.say("The file is gone, save writes it again.");
        }
        if !self.session.is_changed() {
            return self.say("Nothing is changed.");
        }
        let preview = Preview::new(&self.session.saved, &self.session.outline.text, 0);
        let rows = preview.hunks.iter().flat_map(|hunk| &hunk.rows);
        let lines: Vec<String> = rows
            .filter_map(|row| {
                let (line, word) = match row.side {
                    Side::Old => (row.old_line?, "before"),
                    Side::New => (row.new_line?, "now"),
                    Side::Same => return None,
                };
                let text: String = row.pieces.iter().map(|piece| piece.text).collect();
                Some(format!("Line {line}, {word}: {}", text.trim()))
            })
            .collect();
        for line in lines {
            self.say(&line)?;
        }
        self.say(&format!("{}.", self.session.difference.summary.clone()))
    }

    fn save(&mut self) -> io::Result<()> {
        self.session.look_outside(false);
        self.session.message = None;
        self.read_changes()?;
        if !self.session.is_changed() {
            return Ok(());
        }
        if let Some(text) = self.session.what_is_unreadable() {
            self.say(&format!("Line {text}."))?;
        }
        let answer = self.ask("Write the file? yes or no > ")?.unwrap_or_default();
        if !matches!(answer.trim(), "y" | "yes") {
            return self.say("Nothing is written.");
        }
        match self.session.save() {
            Ok(Saved::Written) => self.say_message(),
            Ok(Saved::ChangedOutside) => {
                self.say("Another program has changed the file. Nothing is written.")?;
                let answer = self.ask("Read it again and make your changes there? yes or no > ")?;
                if !matches!(answer.unwrap_or_default().trim(), "y" | "yes") {
                    return self.say("Nothing is written, your changes are still here.");
                }
                let mut misfits = Vec::new();
                loop {
                    match self.session.repeat_on_new_file(&misfits) {
                        Ok(found) if found.is_empty() => break,
                        Ok(found) => misfits = found,
                        Err(problem) => {
                            self.session.say_problem(&problem);
                            break;
                        }
                    }
                    for misfit in &misfits {
                        self.say(&format!("{}.", misfit.reason))?;
                    }
                    let answer = self.ask("Make the other changes there? yes or no > ")?;
                    if !matches!(answer.unwrap_or_default().trim(), "y" | "yes") {
                        return self.say("Nothing is written, your changes are still here.");
                    }
                }
                self.at = self.session.here.unwrap_or(0);
                self.say_message()?;
                self.say("Type save to look at it and to write it.")
            }
            Err(problem) => {
                self.session.say_problem(&problem);
                self.say_message()
            }
        }
    }

    fn take_apart(&mut self, folder: &str) -> io::Result<Next> {
        if self.session.is_changed() {
            self.say("First save your changes, so that the files are made from what is written.")?;
            return Ok(Next::Wait);
        }
        self.session.choose(self.at);
        match super::parts::split_plainly(&mut self.session, folder.trim()) {
            Ok((count, folder)) => {
                self.say(&format!("{} in {folder}.", plural_is(count, "file")))?;
            }
            Err(problem) => {
                self.session.say_problem(&problem);
                self.say_message()?;
            }
        }
        Ok(Next::Wait)
    }

    fn read_history(&mut self) -> io::Result<Next> {
        if self.session.is_top_of_page {
            self.session.say(Tone::Information, super::past::NOT_FOR_A_PAGE);
            self.say_message()?;
            return Ok(Next::Wait);
        }
        let outline = &self.session.outline;
        let (history, file) = (self.options.history, self.session.file());
        let (Some(history), Some(file), Some(path)) = (history, file, outline.path(self.at)) else {
            self.say("There are no older values here.")?;
            return Ok(Next::Wait);
        };
        let past = history(&PastQuestion {
            file: file.to_path_buf(),
            document: outline.has_several_documents().then(|| outline.entry(self.at).document),
            path: path.to_string(),
        });
        let past = match past {
            Ok(past) => past,
            Err(problem) => {
                self.session.say_problem(&problem);
                self.say_message()?;
                return Ok(Next::Wait);
            }
        };
        self.say(&format!(
            "{}, the newest one first.",
            plural(past.changes.len(), "change")
        ))?;
        for change in past.changes.iter().take(MOST_SHOWN) {
            let when = match &change.commit {
                Some(commit) => format!("{}, {}, {}", commit.date, commit.author, commit.subject),
                None => "not committed yet".into(),
            };
            let value = match (&change.old, &change.new) {
                (Some(old), Some(new)) => format!(" from {} to {}", first_line(old), first_line(new)),
                (None, Some(value)) | (Some(value), None) => format!(" {}", first_line(value)),
                (None, None) => String::new(),
            };
            self.say(&format!("{}{value}: {when}.", change.kind))?;
        }
        for note in past.notes {
            self.say(&format!("{note}."))?;
        }
        Ok(Next::Wait)
    }
}

fn entries(count: usize) -> String {
    if count == 1 {
        "1 entry".into()
    } else {
        format!("{count} entries")
    }
}
