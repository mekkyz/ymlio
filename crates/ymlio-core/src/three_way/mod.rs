//! Brings two changed versions of a file together, by the entries and not by the lines.
//!
//! ```
//! use ymlio_core::three_way::merge;
//!
//! let merged = merge("a: 1\nb: 1\n", "a: 2\nb: 1\n", "a: 1\nb: 2\n")?;
//! assert_eq!(merged.text, "a: 2\nb: 2\n");
//! assert!(merge("a: 1\n", "a: 2\n", "a: 3\n").is_err());
//! # Ok::<(), ymlio_core::Problem>(())
//! ```

mod edits;
mod json;

use crate::compare::{Data, compare};
use crate::parser::{Json, parse, parse_as, template::has_marks};
use crate::problem::{Problem, Result};
use crate::witness::{self, Doubt};
pub use crate::witness::{Change, Finding, Side};
use edits::{join, refuse};
use json::{Block, with_lines};

/// How messages call the three versions.
const NAMES: [&str; 3] = ["the base", "ours", "theirs"];

/// Longer texts are left to git.
const LONGEST: usize = 5_000_000;

/// A proved merge.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Merged {
    /// Every line of it comes from one of the two sides.
    pub text: String,
    /// What the two sides changed, in the order of the text.
    pub changes: Vec<Change>,
}

/// Merges by entries. It refuses, with a reason, whatever it cannot prove.
pub fn merge(base: &str, ours: &str, theirs: &str) -> Result<Merged> {
    check_length([base, ours, theirs])?;
    merge_blocks([base, ours, theirs], false)
}

fn merge_blocks([base, ours, theirs]: [&str; 3], is_json: bool) -> Result<Merged> {
    let prove = |ours: &str, theirs: &str, result: &str| {
        witness::prove(base, ours, theirs, result, is_json).map_err(|Doubt(reason)| refuse(reason))
    };
    let [text, swapped] = join(base, ours, theirs)?;
    // nobody has seen this text
    let explain = |problem: Problem| {
        if problem.message.contains("the result") {
            refuse("the changes of both sides do not fit together")
        } else {
            problem
        }
    };
    let changes = prove(ours, theirs, &text).map_err(explain)?;
    // the answer may not depend on which side is called ours
    if swapped != text {
        prove(theirs, ours, &swapped).map_err(explain)?;
    }
    Ok(Merged { text, changes })
}

/// Like [`merge`], for a file that is read in this way. In JSON, each entry needs a line of its own.
///
/// ```
/// use ymlio_core::{Json, three_way::merge_as};
///
/// let base = "{\n  \"a\": 1\n}\n";
/// let ours = "{\n  \"a\": 1,\n  \"b\": 1\n}\n";
/// let theirs = "{\n  \"a\": 1,\n  \"c\": 1\n}\n";
/// let merged = merge_as(base, ours, theirs, Json::Expected)?;
/// assert_eq!(merged.text, "{\n  \"a\": 1,\n  \"b\": 1,\n  \"c\": 1\n}\n");
/// # Ok::<(), ymlio_core::Problem>(())
/// ```
pub fn merge_as(base: &str, ours: &str, theirs: &str, json: Json) -> Result<Merged> {
    let texts = [base, ours, theirs];
    if !are_json(texts, json) {
        return merge(base, ours, theirs);
    }
    check_length(texts)?;
    let [base, ours, theirs] = blocks(texts, json)?;
    let merged = merge_blocks([&base.text, &ours.text, &theirs.text], true);
    let merged = merged.map_err(|problem| refuse(with_lines(&problem.message, [&base, &ours, &theirs, &base])))?;
    let text = json::write(&merged.text, &base.layout).map(|(text, _)| text);
    let text = text.filter(|text| is_same_as_block(text, &merged.text, json));
    Ok(Merged {
        text: text.ok_or_else(|| refuse("the changes of both sides do not fit together"))?,
        changes: merged.changes,
    })
}

/// Proves that `result` is `base` with exactly the changes of both sides, each one at its place.
pub fn prove(base: &str, ours: &str, theirs: &str, result: &str) -> Result<Vec<Change>> {
    witness::prove(base, ours, theirs, result, false).map_err(|Doubt(reason)| refuse(reason))
}

/// Looks at a text that git joined from the lines of both sides. An error means that not everything in it can be judged.
pub fn judge(base: &str, ours: &str, theirs: &str, joined: &str) -> Result<Option<Finding>> {
    let texts = [base, ours, theirs];
    check_length(texts)?;
    let is_template = |(text, _): &(&str, &str)| has_marks(text) && parse(text).is_template();
    if let Some((_, name)) = texts.into_iter().zip(NAMES).find(is_template) {
        return Err(refuse(format!("{name} is a template")));
    }
    witness::judge(base, ours, theirs, joined).map_err(|Doubt(reason)| refuse(reason))
}

/// Like [`judge`], for a file that is read in this way.
pub fn judge_as(base: &str, ours: &str, theirs: &str, joined: &str, json: Json) -> Result<Option<Finding>> {
    let texts = [base, ours, theirs];
    if !are_json(texts, json) {
        return judge(base, ours, theirs, joined);
    }
    check_length(texts)?;
    let tree = parse_as(joined, json);
    if let Some(problem) = tree.problems().first() {
        let line = problem.place.map_or(1, |place| place.line);
        let mistake = format!("the result cannot be used: line {line} cannot be read");
        return Ok(Some(Finding::Mistake(mistake)));
    }
    let blocks = blocks(texts, json);
    let has_no_last_commas = |text: &&str| parse_as(text, json).last_commas().is_empty();
    if let Some(comma) = tree
        .last_commas()
        .first()
        .filter(|_| texts.iter().all(has_no_last_commas))
    {
        let line = tree.place(comma.start).line;
        let mistake = format!("in line {line} there is a comma behind the last entry");
        return Ok(Some(Finding::Mistake(mistake)));
    }
    let (Ok([base_block, ours_block, theirs_block]), Some(result)) = (blocks, json::read(joined)) else {
        return judge(base, ours, theirs, joined);
    };
    let blocks = [&base_block, &ours_block, &theirs_block, &result];
    let [base, ours, theirs, joined] = blocks.map(|block| block.text.as_str());
    let shown = |message: String| with_lines(&message, blocks);
    let found = judge(base, ours, theirs, joined).map_err(|problem| refuse(shown(problem.message)))?;
    Ok(found.map(|finding| match finding {
        Finding::Mistake(message) => Finding::Mistake(shown(message)),
        Finding::Look(message) => Finding::Look(shown(message)),
        Finding::NotAll(message) => Finding::NotAll(shown(message)),
    }))
}

/// A `.json` file can have YAML in it, and a file with another name can have JSON.
fn are_json(texts: [&str; 3], json: Json) -> bool {
    let is_json = |text: &&str| {
        let tree = parse_as(text, json);
        tree.is_json() && (json.is_named() || tree.problems().is_empty())
    };
    !matches!(json, Json::Never | Json::Lines) && texts.iter().all(is_json)
}

fn blocks(texts: [&str; 3], json: Json) -> Result<[Block; 3]> {
    let [base, ours, theirs] = NAMES;
    let block = |text: &str, name: &str| {
        // the message of the problem can show a password
        parse_as(text, json).valid().map_err(|problem| {
            let line = problem.place.map(|place| format!(" in line {}", place.line));
            refuse(format!("{name} has a mistake{}", line.unwrap_or_default()))
        })?;
        let reason = || refuse(format!("{name} does not have a line of its own for each entry"));
        json::read(text).ok_or_else(reason)
    };
    let blocks = [block(texts[0], base)?, block(texts[1], ours)?, block(texts[2], theirs)?];
    let [base, sides @ ..] = &blocks;
    if sides.iter().any(|side| side.layout != base.layout) {
        return Err(refuse(
            "one side changed the indentation, or if there are commas behind the last entries",
        ));
    }
    Ok(blocks)
}

/// Compares the two texts once more, by the block that the JSON gives and by the data in it.
fn is_same_as_block(text: &str, block: &str, json: Json) -> bool {
    let (tree, block_tree) = (parse_as(text, json), parse(block));
    let (Ok(data), Ok(block_data)) = (Data::read(&tree), Data::read(&block_tree)) else {
        return false;
    };
    tree.is_json()
        && json::read(text).is_some_and(|read| read.text == block)
        && compare(&data, &block_data).differences.is_empty()
}

fn check_length(texts: [&str; 3]) -> Result<()> {
    match texts.into_iter().zip(NAMES).find(|(text, _)| text.len() > LONGEST) {
        Some((_, name)) => Err(refuse(format!("{name} is longer than 5 MB"))),
        None => Ok(()),
    }
}
