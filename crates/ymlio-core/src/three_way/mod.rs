//! The merge of two changed texts with the text that both come from.
//!
//! It works with the entries of the file and not with its lines: changes at different paths are both taken, also if they
//! are next to each other or if one side sorted the file. A different change at the same path is a conflict. Nothing is
//! taken without a proof that the result is the base with exactly the changes of both sides.

mod align;
mod blanks;
mod changes;
mod full;
mod outline;
#[cfg(test)]
mod planted;
mod proof;
mod remark;
mod side;
mod steps;
mod turns;
mod values;
mod weave;
mod whole;
mod writer;

pub use changes::{Changes, MergedChange, Origin};
pub use side::Side;

use crate::lines::{break_kind, lines, next_line, text_start, with_breaks};
use crate::parser::parse;
use crate::problem::{Note, Problem, Result};
use crate::proof::Proof;
use crate::sequence::common;
use crate::text::{BYTE_ORDER_MARK, Span, excerpt};
use crate::tree::{TokenKind, Tree};
use proof::{Merge, prove, prove_lines};
use remark::{Remark, Word};
use side::{Meanings, Source, Three};
use std::borrow::Cow;
use std::collections::HashMap;
use weave::Weaver;
use writer::{Piece, Writer};

/// How a result was found.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Way {
    /// Only one side changed the file, or both did the same. The result is the file of this side, byte for byte.
    OneSide(Side),
    /// Entry by entry, and proven.
    Entries,
    /// Line by line as git does it, and proven.
    Lines,
    /// Line by line as git does it. The file is a template or no valid YAML, so only its lines were counted.
    LinesOnly,
    /// No merge could be proven, so each difference between the two sides is a conflict.
    Nothing,
}

/// What a merge gives.
#[derive(Clone, PartialEq, Debug)]
pub struct Merged {
    /// The three texts as they were compared.
    texts: Three<String>,
    pieces: Vec<Piece>,
    ending: Ending,
    /// How it was found.
    pub way: Way,
    /// What is worth knowing, with the words "ours" and "theirs".
    pub notes: Vec<Note>,
    remarks: Vec<Remark>,
    /// Shows that the result is the base with the changes of both sides, for both ways to decide the conflicts.
    pub proof: Option<Proof>,
}

/// The names behind the marks of a conflict, and how many characters each mark has.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Labels {
    /// The name of the own file.
    pub ours: String,
    /// The name of the other file.
    pub theirs: String,
    /// The length of `<<<<<<<`.
    pub size: usize,
}

impl Default for Labels {
    fn default() -> Labels {
        Labels {
            ours: "ours".into(),
            theirs: "theirs".into(),
            size: 7,
        }
    }
}

/// The start and the end of a text, which have nothing to do with its lines.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Ending {
    has_mark: bool,
    lacks_break: bool,
}

impl Merged {
    /// True if a person has to decide something.
    pub fn has_conflicts(&self) -> bool {
        let is_open = |piece: &Piece| match piece {
            Piece::Undecided { texts, .. } => texts.ours != texts.theirs,
            _ => false,
        };
        self.pieces.iter().any(is_open)
    }

    /// The notes with the names that the two files have for the person who reads them.
    pub fn notes_for(&self, ours: &str, theirs: &str) -> Vec<Note> {
        self.remarks.iter().map(|remark| remark.note(ours, theirs)).collect()
    }

    /// What came from which side, made from the result. `None` if the data of one of the files cannot be read, as in a
    /// template.
    pub fn changes(&self) -> Option<Changes> {
        let results = [Side::Ours, Side::Theirs].map(|side| self.decided(side));
        changes::changes(&self.texts, &results)
    }

    /// The result as it stands in the file, piece by piece.
    fn blocks(&self) -> Vec<Block> {
        let blocks = self.pieces.iter().map(|piece| match piece {
            Piece::Undecided { texts, .. } => blocks(&texts.ours, &texts.theirs),
            other => vec![Block::Same(other.text(Side::Ours).to_string())],
        });
        blocks.flatten().collect()
    }

    /// The number of places with marks in the text.
    pub fn conflicts(&self) -> usize {
        let blocks = self.blocks();
        let conflicts = blocks.iter().filter(|block| matches!(block, Block::Different { .. }));
        conflicts.count()
    }

    /// The result, with marks around each difference that a person has to decide.
    pub fn text(&self, labels: &Labels) -> String {
        let mut text = String::new();
        let newline = self.newline();
        let mark = |text: &mut String, character: char, name: &str| {
            text.extend(std::iter::repeat_n(character, labels.size));
            if !name.is_empty() {
                text.push(' ');
                text.push_str(name);
            }
            text.push_str(newline);
        };
        let lines = |text: &mut String, part: &str| {
            text.push_str(part);
            if !part.is_empty() && !part.ends_with(['\n', '\r']) {
                text.push_str(newline);
            }
        };
        for block in self.blocks() {
            match block {
                Block::Same(same) => text.push_str(&same),
                Block::Different { ours, theirs } => {
                    mark(&mut text, '<', &labels.ours);
                    lines(&mut text, &ours);
                    mark(&mut text, '=', "");
                    lines(&mut text, &theirs);
                    mark(&mut text, '>', &labels.theirs);
                }
            }
        }
        self.ending.put(text)
    }

    fn newline(&self) -> &'static str {
        let own = break_kind(self.pieces.iter().map(|piece| piece.text(Side::Ours)));
        own.or_else(|| break_kind(self.texts.as_ref().into_iter().map(String::as_str)))
            .unwrap_or("\n")
    }

    /// The result with all conflicts decided for one side.
    pub fn decided(&self, side: Side) -> String {
        self.ending
            .put(self.pieces.iter().map(|piece| piece.text(side)).collect())
    }
}

impl Ending {
    fn put(self, mut text: String) -> String {
        if self.lacks_break && !ends_with_block_text(&text) {
            let length = text.trim_end_matches(['\n', '\r']).len();
            let last = text.get(length..).unwrap_or_default();
            let last = lines(last).last().map_or(0, str::len);
            text.truncate(text.len() - last);
        }
        if self.has_mark {
            text.insert_str(0, BYTE_ORDER_MARK);
        }
        text
    }

    /// Says it if the end of the result is not the one that a side wanted.
    fn remark(self, text: &str) -> Option<Remark> {
        let is_kept = text.is_empty() || ends_with_break(&self.put(text.to_string())) != self.lacks_break;
        let last = "the line break at the end of the file is a part of the last text, so it stays as it is";
        (!is_kept).then(|| Remark::new([last.into()]))
    }
}

fn ends_with_break(text: &str) -> bool {
    text.ends_with(['\n', '\r'])
}

/// True if the line break at the end can be a part of a value.
fn ends_with_block_text(text: &str) -> bool {
    let tree = parse(text);
    let tokens = tree.tokens().iter().rev();
    let mut tokens = tokens.filter(|token| !matches!(token.kind, TokenKind::Break | TokenKind::Space));
    tokens
        .next()
        .is_some_and(|token| matches!(token.kind, TokenKind::BlockText | TokenKind::BlockHeader))
}

/// Merges two changed texts with the one that both come from.
///
/// ```
/// use ymlio_core::three_way::{Labels, merge};
///
/// let base = "image: nginx:1.27\nrestart: always\n";
/// let merged = merge(base, "image: nginx:1.29\nrestart: always\n", "image: nginx:1.27\nrestart: no\n");
/// assert!(!merged.has_conflicts());
/// assert_eq!(merged.text(&Labels::default()), "image: nginx:1.29\nrestart: no\n");
/// ```
pub fn merge(base: &str, ours: &str, theirs: &str) -> Merged {
    let texts = Three::new(base, ours, theirs);
    if let Some(side) = texts.decide() {
        return Merged {
            texts: texts.map(String::from),
            pieces: vec![Piece::Text(texts.of(side).to_string())],
            ending: Ending::default(),
            way: Way::OneSide(side),
            notes: Vec::new(),
            remarks: Vec::new(),
            proof: None,
        };
    }
    let (texts, ending) = prepare(texts);
    let newline = break_kind(texts.as_ref().into_iter().map(|text| &**text)).unwrap_or("\n");
    let trees = texts.as_ref().map(|text| parse(text));
    let finish = |writer: Writer, way: Way, mut remarks: Vec<Remark>, proof: Option<Proof>| {
        if way != Way::Nothing {
            remarks.extend(ending.remark(&writer.decided(Side::Ours).0));
        }
        Merged {
            texts: texts.as_ref().map(|text| text.to_string()),
            pieces: writer.pieces,
            ending,
            way,
            notes: remarks.iter().map(|remark| remark.note("ours", "theirs")).collect(),
            remarks,
            proof,
        }
    };
    let mut meanings = Meanings::default();
    let sources = trees.as_ref().map(|tree| Source::new(tree, &mut meanings));
    let weaver = Weaver {
        sources: sources.as_ref(),
    };
    let by_lines = || {
        let mut writer = Writer::new(newline);
        let texts = texts.as_ref().map(|text| &**text);
        weaver.lines(texts, Three::new(0, 0, 0), Three::new(0, 0, 0), 0, &mut writer);
        writer
    };
    if let Some(note) = why_only_lines(&trees) {
        let writer = by_lines();
        return match check_lines(&writer, &sources) {
            Ok(()) => finish(writer, Way::LinesOnly, vec![note], None),
            Err(problem) => {
                let notes = vec![note, not_proven(&problem)];
                finish(all_differences(&texts, newline), Way::Nothing, notes, None)
            }
        };
    }
    let mut writer = Writer::new(newline);
    let by_entries = match weaver.whole(&mut writer) {
        Ok(()) => check(&writer, &sources, &mut meanings),
        Err(_) => Err(Problem::new(
            "unclear-merge",
            "the entries of the files do not fit together",
            "",
        )),
    };
    let problem = match by_entries {
        Ok((proof, remarks)) => {
            let remarks = all_remarks(&writer, &proof, remarks, sources.ours.tree);
            return finish(writer, Way::Entries, remarks, Some(proof));
        }
        Err(problem) => problem,
    };
    let writer = by_lines();
    if let Ok((proof, remarks)) = check(&writer, &sources, &mut meanings) {
        let mut remarks = all_remarks(&writer, &proof, remarks, sources.ours.tree);
        if writer.has_conflicts() {
            let reason = problem.message.as_str().into();
            remarks.insert(0, Remark::new(["the file was merged line by line: ".into(), reason]));
        }
        return finish(writer, Way::Lines, remarks, Some(proof));
    }
    finish(
        all_differences(&texts, newline),
        Way::Nothing,
        vec![not_proven(&problem)],
        None,
    )
}

fn not_proven(problem: &Problem) -> Remark {
    let reason = problem.message.as_str().into();
    Remark::new([
        "no merge could be proven, so every difference is a conflict: ".into(),
        reason,
    ])
}

/// The line breaks of a text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Breaks {
    None,
    Only(&'static str),
    Mixed,
}

impl Breaks {
    fn of(text: &str) -> Breaks {
        match break_kind([text].into_iter()) {
            Some(kind) => Breaks::Only(kind),
            None if next_line(text, 0) < text.len() || ends_with_break(text) => Breaks::Mixed,
            None => Breaks::None,
        }
    }

    /// The other one, if this text has no line break.
    fn or(self, other: Breaks) -> Breaks {
        if self == Breaks::None { other } else { self }
    }
}

/// Gives all three the same kind of line breaks, and takes away what does not belong to a line.
fn prepare(texts: Three<&str>) -> (Three<Cow<'_, str>>, Ending) {
    let has_mark = texts.map(|text| text.starts_with(BYTE_ORDER_MARK));
    let texts = texts.map(|text| text.get(text_start(text)..).unwrap_or_default());
    // a text without any line break takes the one of the others
    let Three { base, ours, theirs } = texts.map(Breaks::of);
    let kinds = Three::new(
        base.or(ours).or(theirs),
        ours.or(base).or(theirs),
        theirs.or(base).or(ours),
    );
    let is_mixed = kinds.into_iter().any(|kind| kind == Breaks::Mixed);
    let kind = match kinds.of(kinds.decide().unwrap_or(Side::Ours)) {
        Breaks::Only(kind) if !is_mixed => Some(kind),
        _ => None,
    };
    let texts = texts.map(|text| match kind {
        Some(kind) if Breaks::of(text) != Breaks::Only(kind) => Cow::Owned(with_breaks(text, kind)),
        _ => Cow::Borrowed(text),
    });
    let lacks_break = texts.as_ref().map(|text| !text.is_empty() && !ends_with_break(text));
    let texts = texts.zip(lacks_break).map(|(text, lacks_break)| {
        if lacks_break && !ends_with_block_text(&text) {
            let own = break_kind([&*text].into_iter());
            let newline = kind.or(own).unwrap_or("\n");
            Cow::Owned(text.into_owned() + newline)
        } else {
            text
        }
    });
    let decided = |three: Three<bool>| three.of(three.decide().unwrap_or(Side::Ours));
    let ending = Ending {
        has_mark: decided(has_mark),
        lacks_break: decided(lacks_break),
    };
    (texts, ending)
}

/// Templates and broken files are merged line by line.
fn why_only_lines(trees: &Three<Tree>) -> Option<Remark> {
    if trees.as_ref().into_iter().any(Tree::is_template) {
        let message = "this is a template, so it was merged line by line as git does it";
        return Some(Remark::new([message.into()]));
    }
    let base = trees.base.text();
    let has_marks = |mark: &str| lines(base).any(|line| line.starts_with(mark));
    if has_marks("<<<<<<<") && has_marks("=======") && has_marks(">>>>>>>") {
        let message = "the common version has the marks of a conflict, as it happens if the two were merged with each \
                       other before, so the file was merged line by line as git does it";
        return Some(Remark::new([message.into()]));
    }
    let names = Three::new("the base".into(), Word::File(Side::Ours), Word::File(Side::Theirs));
    let broken = names
        .zip(trees.as_ref())
        .map(|(name, tree)| Some((name, tree.problems().first()?)));
    let (name, problem) = broken.into_iter().flatten().next()?;
    let reason = format!(" is no valid YAML ({problem}), so the file was merged line by line as git does it");
    Some(Remark::new([name, reason.into()]))
}

/// Proves both ways to decide the conflicts.
fn check(writer: &Writer, sources: &Three<Source>, meanings: &mut Meanings) -> Result<(Proof, Vec<Remark>)> {
    let mut prove_one = |side: Side| {
        let (text, claims) = writer.decided(side);
        let tree = parse(&text);
        let after = Source::new(&tree, meanings);
        prove(&Merge::new(sources.as_ref(), &after, &claims))
    };
    let (proof, mut remarks) = prove_one(Side::Ours)?;
    if writer.has_conflicts() {
        let (_, theirs) = prove_one(Side::Theirs)?;
        let (mut both, ours): (Vec<_>, Vec<_>) = remarks.into_iter().partition(|remark| theirs.contains(remark));
        let theirs: Vec<_> = theirs.into_iter().filter(|remark| !both.contains(remark)).collect();
        for (found, side) in [(ours, Side::Ours), (theirs, Side::Theirs)] {
            both.extend(found.into_iter().map(|mut remark| {
                remark.words.extend([" if you take ".into(), side.into()]);
                remark
            }));
        }
        remarks = both;
    }
    Ok((proof, remarks))
}

/// The lines of a template: all changes are there, and no key is there twice that was not before.
fn check_lines(writer: &Writer, sources: &Three<Source>) -> Result<()> {
    for side in [Side::Ours, Side::Theirs] {
        let (text, claims) = writer.decided(side);
        let tree = parse(&text);
        let after = Source::new(&tree, &mut Meanings::default());
        prove_lines(&Merge::new(sources.as_ref(), &after, &claims))?;
        let problems = sources.as_ref().map(|source| source.tree.problems().len());
        if problems == Three::new(0, 0, 0)
            && let Some(problem) = tree.problems().first()
        {
            return Err(problem.clone());
        }
        let doubles = |tree: &Tree| -> HashMap<String, usize> {
            let mut numbers = HashMap::new();
            for double in tree.double_keys() {
                *numbers.entry(tree.value(double.second).into_owned()).or_insert(0) += 1;
            }
            numbers
        };
        let (ours, theirs) = (doubles(sources.ours.tree), doubles(sources.theirs.tree));
        for (key, number) in doubles(&tree) {
            let before = [&ours, &theirs].map(|numbers| numbers.get(&key).copied().unwrap_or(0));
            if before.into_iter().max() < Some(number) {
                let message = format!("the key {} would be there twice", excerpt(&key));
                return Err(Problem::new("double-key", message, ""));
            }
        }
    }
    Ok(())
}

/// Every difference between the two sides as a conflict.
fn all_differences(texts: &Three<Cow<str>>, newline: &'static str) -> Writer {
    let mut writer = Writer::new(newline);
    writer.push(Piece::Undecided {
        texts: Three::new(String::new(), texts.ours.to_string(), texts.theirs.to_string()),
        from: Three::default(),
    });
    writer
}

/// A piece of a conflict: lines that both sides have, or a difference between them.
enum Block {
    Same(String),
    Different { ours: String, theirs: String },
}

/// Divides a conflict, so that lines that both sides have stand outside of the marks.
fn blocks(ours: &str, theirs: &str) -> Vec<Block> {
    /// So many equal lines between two differences do not divide them.
    const MOST: usize = 2;
    let [ours, theirs] = [ours, theirs].map(|text| lines(text).collect::<Vec<_>>());
    let mut gaps: Vec<[usize; 4]> = Vec::new();
    let (mut start, mut other_start) = (0, 0);
    for (end, other_end) in common(&ours, &theirs).into_iter().chain([(ours.len(), theirs.len())]) {
        if end > start || other_end > other_start {
            match gaps.last_mut() {
                Some([_, before, _, other]) if start - *before <= MOST => (*before, *other) = (end, other_end),
                _ => gaps.push([start, end, other_start, other_end]),
            }
        }
        (start, other_start) = (end + 1, other_end + 1);
    }
    let join = |lines: &[&str], start: usize, end: usize| lines.get(start..end).unwrap_or_default().concat();
    let mut blocks = Vec::new();
    let mut at = 0;
    for [start, end, other_start, other_end] in gaps {
        if start > at {
            blocks.push(Block::Same(join(&ours, at, start)));
        }
        blocks.push(Block::Different {
            ours: join(&ours, start, end),
            theirs: join(&theirs, other_start, other_end),
        });
        at = end;
    }
    if ours.len() > at {
        blocks.push(Block::Same(join(&ours, at, ours.len())));
    }
    blocks
}

/// Says everything that a person should know, also where the layout of one side was not kept.
fn all_remarks(writer: &Writer, proof: &Proof, found: Vec<Remark>, ours: &Tree) -> Vec<Remark> {
    let mut remarks = found;
    remarks.extend(proof.note().map(|note| Remark::new([note.message.into()])));
    let layout = writer.pieces.iter().filter_map(|piece| match piece {
        Piece::Layout { from, lost, .. } => Some((*lost, from.ours)),
        _ => None,
    });
    let place = |(from, lost): &(Three<Span>, Side)| (*lost, from.ours);
    let lines = writer.lost_lines.iter().map(place);
    let columns = writer.lost_columns.iter().map(place);
    let layout = (
        layout.collect::<Vec<_>>(),
        "only quotes or spaces here, so it is written as in ",
    );
    let lines = (lines.collect::<Vec<_>>(), "empty lines here, they are as in ");
    let columns = (
        columns.collect::<Vec<_>>(),
        "the indentation here in another way, it is as in ",
    );
    for (lost, words) in [layout, lines, columns] {
        for side in [Side::Ours, Side::Theirs] {
            let found: Vec<_> = lost.iter().filter(|(lost, _)| *lost == side).collect();
            let Some((_, first)) = found.first() else { continue };
            let more = match found.len() {
                1 => String::new(),
                number => format!(", and at {} more places", number - 1),
            };
            let words = [
                side.into(),
                format!(" changed {words}").into(),
                side.other().into(),
                more.into(),
            ];
            remarks.push(Remark::new(words).at(ours.place(first.start)));
        }
    }
    remarks
}
