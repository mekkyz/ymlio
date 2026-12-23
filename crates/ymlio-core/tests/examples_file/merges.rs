//! Reads `merges.txt`: three versions of a file, and what comes out when they are merged.

use crate::examples_file::text_of;

pub(crate) struct Case {
    pub(crate) title: String,
    pub(crate) base: String,
    pub(crate) ours: String,
    pub(crate) theirs: String,
    pub(crate) answer: Answer,
}

#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Answer {
    /// The proved text, and the one with the two sides swapped.
    Merged(String, String),
    /// Git has a conflict, and ymlio does not solve it for this reason.
    LikeGit(String),
    /// Git joins the lines into this text, and this is what ymlio says about it.
    Joined(String, String),
}

/// All cases of the file.
pub(crate) fn read(file: &str) -> Vec<Case> {
    let cases = file.trim_start_matches("=== ").split("\n=== ");
    cases.map(case).collect()
}

fn case(written: &str) -> Case {
    let (title, rest) = written.split_once('\n').unwrap();
    let mut parts = vec![("base", String::new())];
    for line in rest.lines() {
        match line.strip_prefix("-> ") {
            Some(name) => parts.push((name, String::new())),
            None => parts.last_mut().unwrap().1 += &(line.to_string() + "\n"),
        }
    }
    let part = |wanted: &str| {
        let found = parts.iter().find(|(name, _)| *name == wanted);
        found.map(|(_, text)| text_of(text).replace("<NO LINE BREAK>\n", ""))
    };
    let said = parts.last().unwrap().0;
    let answer = match (part("merged"), part("git joins them")) {
        (Some(text), _) => Answer::Merged(text.clone(), part("merged the other way round").unwrap_or(text)),
        (_, Some(text)) => Answer::Joined(text, said.into()),
        _ => Answer::LikeGit(said.strip_prefix("like git: ").unwrap().into()),
    };
    Case {
        title: title.into(),
        base: part("base").unwrap(),
        ours: part("ours").unwrap(),
        theirs: part("theirs").unwrap(),
        answer,
    }
}
