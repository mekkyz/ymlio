//! Brings two changed versions of a file together, by the entries and not by the lines.
//!
//! ```
//! use confq_core::three_way::merge;
//!
//! let merged = merge("a: 1\nb: 1\n", "a: 2\nb: 1\n", "a: 1\nb: 2\n")?;
//! assert_eq!(merged.text, "a: 2\nb: 2\n");
//! assert!(merge("a: 1\n", "a: 2\n", "a: 3\n").is_err());
//! # Ok::<(), confq_core::Problem>(())
//! ```

mod edits;
mod json;
mod open;
mod order;

use crate::address::Address;
use crate::compare::{Data, compare};
use crate::parser::{Json, parse, parse_as, template::has_marks};
use crate::problem::{Problem, Result};
use crate::tree::{Kind, NodeId, Tree};
use crate::witness::{self, Doubt};
pub use crate::witness::{Change, Finding, Side};
use edits::{Version, join, refuse};
use json::{Block, with_lines};
use open::Open;
pub use open::OpenPlace;
use std::borrow::Cow;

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
/// use confq_core::{Json, three_way::merge_as};
///
/// let base = "{\n  \"a\": 1\n}\n";
/// let ours = "{\n  \"a\": 1,\n  \"b\": 1\n}\n";
/// let theirs = "{\n  \"a\": 1,\n  \"c\": 1\n}\n";
/// let merged = merge_as(base, ours, theirs, Json::Expected)?;
/// assert_eq!(merged.text, "{\n  \"a\": 1,\n  \"b\": 1,\n  \"c\": 1\n}\n");
/// # Ok::<(), confq_core::Problem>(())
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
    as_json(merged, &base, json)
}

/// Makes JSON out of a merged block.
fn as_json(merged: Merged, base: &Block, json: Json) -> Result<Merged> {
    let text = json::write(&merged.text, &base.indentation).map(|(text, _)| text);
    let text = text.filter(|text| is_same_as_block(text, &merged.text, json));
    Ok(Merged {
        text: text.ok_or_else(|| refuse("the changes of both sides do not fit together"))?,
        changes: merged.changes,
    })
}

/// The places that both sides changed in different ways, in the order of the texts. An error says why nobody can choose a side
/// for each of them.
pub fn open_places(base: &str, ours: &str, theirs: &str, json: Json) -> Result<Vec<OpenPlace>> {
    let texts = [base, ours, theirs];
    check_length(texts)?;
    let places = if are_json(texts, json) {
        let blocks = blocks(texts, json)?;
        find_open(blocks.each_ref().map(|block| block.text.as_str()))?
    } else {
        find_open(texts)?
    };
    let mut found: Vec<OpenPlace> = Vec::new();
    for Open { place, is_comment, .. } in places {
        match found.iter_mut().find(|known| known.place == place) {
            Some(known) => known.is_comment &= is_comment,
            None => found.push(OpenPlace { place, is_comment }),
        }
    }
    Ok(found)
}

fn find_open(texts: [&str; 3]) -> Result<Vec<Open>> {
    let versions = read(texts)?;
    let refused = || refuse("a side can only be chosen in a file with one map, or with one list of named items");
    open::find(versions.each_ref()).ok_or_else(refused)
}

fn read(texts: [&str; 3]) -> Result<[Version<'_>; 3]> {
    let [base, ours, theirs] = texts;
    let [base_name, ours_name, theirs_name] = NAMES;
    Ok([
        Version::read(base, base_name)?,
        Version::read(ours, ours_name)?,
        Version::read(theirs, theirs_name)?,
    ])
}

/// Like [`merge_as`], with a side for each of the [`open_places`]. There, the merge is as if the other side had changed nothing.
///
/// ```
/// use confq_core::{Json, three_way::{Side, merge_with, open_places}};
///
/// let (base, ours, theirs) = ("tag: 1\nport: 80\n", "tag: 2\nport: 80\n", "tag: 3\nport: 81\n");
/// let places = open_places(base, ours, theirs, Json::Never)?;
/// assert_eq!(places[0].place, "tag".parse()?);
/// let merged = merge_with(base, ours, theirs, Json::Never, |_| Side::Ours)?;
/// assert_eq!(merged.text, "tag: 2\nport: 81\n");
/// # Ok::<(), confq_core::Problem>(())
/// ```
pub fn merge_with(
    base: &str,
    ours: &str,
    theirs: &str,
    json: Json,
    side_of: impl Fn(&Address) -> Side,
) -> Result<Merged> {
    let texts = [base, ours, theirs];
    check_length(texts)?;
    let settled = |texts: [&str; 3]| {
        let places = find_open(texts)?;
        let sides: Vec<_> = places.iter().map(|open| side_of(&open.place)).collect();
        let settled = open::settle(read(texts)?.each_ref(), &places, &sides);
        settled.ok_or_else(|| refuse("the first key of an item cannot be taken from one side"))
    };
    let merged = if are_json(texts, json) {
        let [base, ours, theirs] = blocks(texts, json)?;
        let texts = settled([&base.text, &ours.text, &theirs.text])?;
        let [base_text, ours_text, theirs_text] = texts.each_ref().map(String::as_str);
        let merged = merge_blocks([base_text, ours_text, theirs_text], true);
        merged.and_then(|merged| as_json(merged, &base, json))
    } else {
        let texts = settled(texts)?;
        merge_blocks(texts.each_ref().map(String::as_str), false)
    };
    // the lines are the ones of texts that nobody has seen
    merged.map_err(|problem| refuse(problem.message.split(" (line").next().unwrap_or_default()))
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
    let first_mistake = |tree: &Tree| Some(tree.problems().first()?.place.map_or(1, |place| place.line));
    if let Some(line) = first_mistake(&tree) {
        for (text, name) in [(ours, NAMES[1]), (theirs, NAMES[2])] {
            if let Some(line) = first_mistake(&parse_as(text, json)) {
                return Err(refuse(format!("in {name}, line {line} cannot be read")));
            }
        }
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
    let blocks = blocks.and_then(|blocks| Ok((blocks, block_of(joined, "the result", json)?)));
    let ([base_block, ours_block, theirs_block], result) = match blocks {
        Ok(blocks) => blocks,
        Err(reason) => {
            // YAML would take the comments for a part of the keys
            let texts = [base, ours, theirs, joined].map(|text| without_comments(text, json));
            let [base, ours, theirs, joined] = texts.each_ref().map(|text| &**text);
            let has_comments = texts.iter().any(|text| matches!(text, Cow::Owned(_)));
            let left_out = has_comments.then_some(Finding::NotAll(reason.message));
            return Ok(judge(base, ours, theirs, joined)?.or(left_out));
        }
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
    let block = |text, name| block_of(text, name, json);
    let blocks = [block(texts[0], base)?, block(texts[1], ours)?, block(texts[2], theirs)?];
    let [base, sides @ ..] = &blocks;
    if sides.iter().any(|side| side.indentation != base.indentation) {
        return Err(refuse("one side changed the indentation"));
    }
    Ok(blocks)
}

fn block_of(text: &str, name: &str, json: Json) -> Result<Block> {
    // the message of the problem can show a password
    let tree = parse_as(text, json).valid().map_err(|problem| {
        let line = problem.place.map(|place| format!(" in line {}", place.line));
        refuse(format!("{name} has a mistake{}", line.unwrap_or_default()))
    })?;
    json::read(text).map_err(|line| {
        refuse(match tree.first_root() {
            Some(root) if tree.children(root).next().is_none() => format!("{name} has no entries"),
            Some(root) if has_shared_line(&tree, root) => {
                format!("{name} does not have a line of its own for each entry")
            }
            _ => format!(
                "line {} of {name} has a comment, a blank or a line break at an unusual place",
                line + 1
            ),
        })
    })
}

/// True if two entries of a map or a list in several lines share a line, or an entry and a bracket.
fn has_shared_line(tree: &Tree, root: NodeId) -> bool {
    let mut open = vec![root];
    while let Some(id) = open.pop() {
        let node = tree.node(id);
        let first = tree.line(node.span.start);
        let last = tree.line(node.span.end.saturating_sub(1));
        if !node.is_collection() || first == last && id != root || tree.children(id).next().is_none() {
            continue;
        }
        let entries: Vec<_> = if node.kind == Kind::Map {
            tree.entries(id).collect()
        } else {
            tree.children(id).map(|item| (item, item)).collect()
        };
        let mut above = first;
        for (start, end) in entries {
            if tree.line(tree.node(start).span.start) == above {
                return true;
            }
            above = tree.line(tree.node(end).span.end.saturating_sub(1));
            open.push(end);
        }
        if above == last {
            return true;
        }
    }
    false
}

/// The same text with blanks in the place of each comment, so that all lines have their numbers.
fn without_comments(text: &str, json: Json) -> Cow<'_, str> {
    let tree = parse_as(text, json);
    let mut written = String::new();
    let mut at = 0;
    for comment in tree.comments() {
        let range = comment.span.range();
        written.push_str(text.get(at..range.start).unwrap_or_default());
        let comment = text.get(range.clone()).unwrap_or_default().chars();
        written.extend(comment.map(|letter| if matches!(letter, '\r' | '\n') { letter } else { ' ' }));
        at = range.end;
    }
    if at == 0 {
        return text.into();
    }
    written.push_str(text.get(at..).unwrap_or_default());
    written.into()
}

/// Compares the two texts once more, by the block that the JSON gives and by the data in it.
fn is_same_as_block(text: &str, block: &str, json: Json) -> bool {
    let (tree, block_tree) = (parse_as(text, json), parse(block));
    let (Ok(data), Ok(block_data)) = (Data::read(&tree), Data::read(&block_tree)) else {
        return false;
    };
    tree.is_json()
        && json::read(text).is_ok_and(|read| read.text == block)
        && compare(&data, &block_data).differences.is_empty()
}

fn check_length(texts: [&str; 3]) -> Result<()> {
    match texts.into_iter().zip(NAMES).find(|(text, _)| text.len() > LONGEST) {
        Some((_, name)) => Err(refuse(format!("{name} is longer than 5 MB"))),
        None => Ok(()),
    }
}
