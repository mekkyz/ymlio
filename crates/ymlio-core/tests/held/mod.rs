//! What must hold for every text. The fuzz targets try it with random texts, and the test `found` with every text that once
//! broke it. Nothing here asks the library whether it was right: the data is read and compared here, if possible by a
//! parser from somebody else.
#![allow(
    dead_code,
    unreachable_pub,
    reason = "each target uses only a part of it, some of them from another crate"
)]
#![allow(
    clippy::indexing_slicing,
    clippy::expect_used,
    clippy::panic,
    clippy::string_slice,
    clippy::unwrap_used,
    reason = "a broken promise has to stop the test"
)]

pub mod changes;
pub mod circle;
pub mod data;
pub mod merging;
pub mod repairs;
pub mod templates;

use std::collections::HashMap;
use ymlio_core::{Kind, NodeId, Options, Path, Step as PathStep, Style, Templates, Tree, Visit, parse_with, reader};

/// What a node or the end of a collection holds.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Step {
    /// `None` for the end of a collection.
    pub kind: Option<Kind>,
    pub value: String,
    pub style: Option<Style>,
    pub anchor: Option<String>,
    pub tag: Option<String>,
    /// The first byte, with anchor and tag.
    pub start: usize,
}

pub const LEAVE: Step = Step {
    kind: None,
    value: String::new(),
    style: None,
    anchor: None,
    tag: None,
    start: 0,
};

/// A parser that says what is right.
#[derive(Clone, Copy)]
pub struct Judge {
    /// Reads all documents of a text, `None` if it cannot.
    pub read: fn(&str) -> Option<Vec<Vec<Step>>>,
    /// True for a text where its rules are known to be others than those of YAML 1.2.
    pub has_other_rules: fn(&str) -> bool,
}

/// A text as YAML, also if it has marks of a template.
pub fn yaml(text: &str) -> Tree<'_> {
    let templates = Templates::Never;
    parse_with(
        text,
        Options {
            templates,
            ..Options::default()
        },
    )
}

/// The documents as our parser reads them.
pub fn steps(tree: &Tree) -> Vec<Vec<Step>> {
    let step = |visit| {
        let Visit::Enter(id) = visit else { return LEAVE };
        let node = tree.node(id);
        Step {
            kind: Some(node.kind),
            value: tree.value(id).into_owned(),
            style: Some(if node.style == Style::Empty {
                Style::Plain
            } else {
                node.style
            }),
            anchor: tree.anchor(id).map(String::from),
            tag: tree.explicit_tag(id),
            start: node.outer_start as usize,
        }
    };
    let documents = tree.documents().iter();
    documents
        .map(|document| {
            document
                .root
                .into_iter()
                .flat_map(|root| tree.walk(root))
                .map(step)
                .collect()
        })
        .collect()
}

/// Our own parser as a judge.
pub const OURSELVES: Judge = Judge {
    read: |text| {
        let tree = yaml(text);
        tree.problems().is_empty().then(|| steps(&tree))
    },
    has_other_rules: |_| false,
};

/// A node with everything below it. The keys and values of a map take turns.
#[derive(Clone, PartialEq, Debug)]
pub struct Value {
    pub kind: Kind,
    pub text: String,
    pub style: Style,
    pub anchor: Option<String>,
    pub tag: Option<String>,
    pub below: Vec<Value>,
}

impl Value {
    fn new(step: Step) -> Value {
        Value {
            kind: step.kind.unwrap(),
            text: step.value,
            style: step.style.unwrap(),
            anchor: step.anchor,
            tag: step.tag,
            below: Vec::new(),
        }
    }

    /// What programs make of a single value: the same text in quotes and without them can be something else.
    fn meaning(&self) -> String {
        let is_plain = self.style == Style::Plain;
        match &self.tag {
            Some(tag) if tag != "!" => format!("!<{tag}> {:?}", self.text),
            None if is_plain => {
                let reading = reader::read(&self.text);
                match reading.form {
                    reader::Form::Null => "null".into(),
                    form => format!("{form:?} {:?}", self.text),
                }
            }
            _ => format!("Text {:?}", self.text),
        }
    }

    /// The data without anchors, with the names of aliases. Two values are the same data if this is the same.
    pub fn data(&self) -> String {
        let below = || self.below.iter().map(Value::data).collect::<Vec<_>>().join(", ");
        let tag = self.tag.as_ref().map_or(String::new(), |tag| format!("!<{tag}> "));
        match self.kind {
            Kind::Map => format!("{tag}{{{}}}", below()),
            Kind::List => format!("{tag}[{}]", below()),
            Kind::Alias => format!("*{}", self.text),
            Kind::Scalar => self.meaning(),
        }
    }

    /// The node at a place, which counts the children on the way.
    pub fn at(&self, place: &[usize]) -> Option<&Value> {
        place.iter().try_fold(self, |value, number| value.below.get(*number))
    }
}

fn value_of(steps: Vec<Step>) -> Option<Value> {
    let mut open: Vec<Value> = Vec::new();
    for step in steps {
        let done = match step.kind {
            None => open.pop()?,
            Some(Kind::Map | Kind::List) => {
                open.push(Value::new(step));
                continue;
            }
            Some(_) => Value::new(step),
        };
        match open.last_mut() {
            Some(around) => around.below.push(done),
            None => return Some(done),
        }
    }
    None
}

/// The documents of a text as a judge reads them.
pub fn documents(judge: Judge, text: &str) -> Option<Vec<Value>> {
    (judge.read)(text)?.into_iter().map(value_of).collect()
}

/// The judges that read a text in the same way as we do. Where their rules are others, they have no say.
pub fn fair(judges: &[Judge], text: &str) -> Vec<(Judge, Vec<Value>)> {
    let Some(ours) = documents(OURSELVES, text) else {
        return Vec::new();
    };
    let judges = judges.iter().filter(|judge| !(judge.has_other_rules)(text));
    let read = judges.filter_map(|judge| Some((*judge, documents(*judge, text)?)));
    read.filter(|(_, theirs)| *theirs == ours).collect()
}

/// The anchors of a document with their data, aliases written out.
#[derive(Default)]
pub struct WrittenOut {
    anchors: HashMap<String, String>,
    size: usize,
}

impl WrittenOut {
    const LARGEST: usize = 200_000;

    /// The data of a value with all aliases written out, in the order of the text. `None` if it becomes very large or if an
    /// alias leads nowhere.
    pub fn read(&mut self, value: &Value) -> Option<String> {
        let tag = value.tag.as_ref().map_or(String::new(), |tag| format!("!<{tag}> "));
        let data = match value.kind {
            Kind::Alias => self.anchors.get(&value.text)?.clone(),
            Kind::Scalar => value.meaning(),
            kind => {
                let below = value.below.iter().map(|below| self.read(below));
                let below = below.collect::<Option<Vec<_>>>()?.join(", ");
                if kind == Kind::Map {
                    format!("{tag}{{{below}}}")
                } else {
                    format!("{tag}[{below}]")
                }
            }
        };
        self.size += data.len();
        if self.size > Self::LARGEST {
            return None;
        }
        if let Some(anchor) = &value.anchor {
            self.anchors.insert(anchor.clone(), data.clone());
        }
        Some(data)
    }
}

/// Each node of a document with its place and its data.
pub type AllData = Vec<(Vec<usize>, String)>;

/// Each node of a document with its place and its data, aliases written out.
pub fn all_data(document: &Value) -> Option<AllData> {
    fn go(value: &Value, place: &mut Vec<usize>, known: &mut WrittenOut, all: &mut AllData) -> Option<()> {
        for (number, below) in value.below.iter().enumerate() {
            place.push(number);
            go(below, place, known, all)?;
            place.pop();
        }
        // a collection is read again after its values, so the anchors in it are known and stay the same
        let data = known.read(value)?;
        all.push((place.clone(), data));
        Some(())
    }
    let mut all = Vec::new();
    go(document, &mut Vec::new(), &mut WrittenOut::default(), &mut all)?;
    Some(all)
}

/// A node that a path can name.
#[derive(Clone, Debug)]
pub struct Target {
    pub document: usize,
    pub path: Path,
    /// The numbers of the children on the way, where a key and its value count as two.
    pub place: Vec<usize>,
    pub node: NodeId,
}

/// All nodes that a path can name, without following aliases.
pub fn targets(tree: &Tree) -> Vec<Target> {
    let mut found = Vec::new();
    for (document, root) in tree.documents().iter().enumerate() {
        let Some(root) = root.root else { continue };
        let mut open = vec![Target {
            document,
            path: Path::default(),
            place: Vec::new(),
            node: root,
        }];
        while let Some(target) = open.pop() {
            let children: Vec<NodeId> = tree.children(target.node).collect();
            let below = |step: PathStep, number: usize| Target {
                document,
                path: target.path.join(step),
                place: target.place.iter().copied().chain([number]).collect(),
                node: children[number],
            };
            match tree.node(target.node).kind {
                Kind::List => open.extend((0..children.len()).map(|number| below(PathStep::Index(number), number))),
                Kind::Map => {
                    let name = |id: NodeId| tree.value(id).into_owned();
                    let mut count: HashMap<String, usize> = HashMap::new();
                    let keys = children
                        .iter()
                        .step_by(2)
                        .filter(|key| tree.node(**key).kind == Kind::Scalar);
                    keys.for_each(|key| *count.entry(name(*key)).or_default() += 1);
                    for number in (0..children.len()).step_by(2) {
                        let key = children[number];
                        if tree.node(key).kind == Kind::Scalar && count[&name(key)] == 1 {
                            open.push(below(PathStep::Key(name(key)), number + 1));
                        }
                    }
                }
                _ => {}
            }
            found.push(target);
        }
    }
    found
}

/// The comments of a text, sorted.
pub fn comments(tree: &Tree) -> Vec<String> {
    let mut found: Vec<_> = tree
        .comments()
        .map(|comment| tree.raw(comment.span).trim_end().to_string())
        .collect();
    found.sort();
    found
}

/// Fails if something that has to be there often enough is not.
pub fn none_is_lost(wanted: &[String], found: &[String], what: &str) {
    let mut left = found.to_vec();
    for one in wanted {
        match left.iter().position(|other| other == one) {
            Some(number) => drop(left.swap_remove(number)),
            None => panic!("{one:?} is lost, {what}"),
        }
    }
}

/// The parts of an input are divided by a line with four equal signs.
pub const DIVIDER: &str = "\n====\n";

/// The numbers at the start of an input, and the texts behind them. `None` if there are not enough of them.
pub fn parts<const NUMBERS: usize, const TEXTS: usize>(input: &[u8]) -> Option<([usize; NUMBERS], [&str; TEXTS])> {
    let (numbers, rest) = input.split_at_checked(NUMBERS)?;
    let rest = ymlio_core::text::decode(rest).ok()?;
    let mut texts = rest.splitn(TEXTS, DIVIDER);
    let mut found = [""; TEXTS];
    for text in &mut found {
        *text = texts.next()?;
    }
    Some((std::array::from_fn(|number| numbers[number] as usize), found))
}

/// The lines of a text before and behind a piece, with their line breaks.
pub fn lines_around(text: &str, start: usize, end: usize) -> (&str, &str) {
    let first = text[..start].rfind(['\n', '\r']).map_or(0, |at| at + 1);
    let end = end.max(start);
    let is_behind_break = end > first && text[..end].ends_with(['\n', '\r']);
    let last = match text[end..].find(['\n', '\r']) {
        _ if is_behind_break => end,
        None => text.len(),
        Some(at) if text[end + at..].starts_with("\r\n") => end + at + 2,
        Some(at) => end + at + 1,
    };
    (&text[..first], &text[last..])
}
