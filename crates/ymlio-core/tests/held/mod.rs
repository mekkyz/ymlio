//! Promises for every text, used by the fuzz targets and by `found.rs`. The data is read and compared here.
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
pub mod long_texts;
pub mod places;
pub mod random;
pub mod repairs;
pub mod several;
pub mod templates;

use std::collections::HashMap;
use ymlio_core::second_opinion::{self, SecondOpinion};
use ymlio_core::{Kind, NodeId, Options, Path, Step as PathStep, Style, Templates, Tree, Visit, parse_with, reader};

/// What a node or the end of a collection contains.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Step {
    /// `None` for the end of a collection.
    pub kind: Option<Kind>,
    pub value: String,
    pub style: Option<Style>,
    pub anchor: Option<String>,
    pub tag: Option<String>,
    /// The first byte, including anchor and tag.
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

/// A parser that decides what is right.
#[derive(Clone, Copy)]
pub struct Judge {
    /// Reads all documents of a text, `None` if it cannot.
    pub read: fn(&str) -> Option<Vec<Vec<Step>>>,
    /// True for text on which it is known to differ from YAML 1.2.
    pub has_other_rules: fn(&str) -> bool,
}

/// Never reads the text as a template.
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

/// Reads what we read, but only if the second parser agrees with it.
pub const SECOND_PARSER: Judge = Judge {
    read: |text| {
        let tree = yaml(text);
        let agrees = matches!(second_opinion::ask(&tree), Ok(SecondOpinion::Agrees));
        (tree.problems().is_empty() && agrees).then(|| steps(&tree))
    },
    has_other_rules: |_| false,
};

/// A node with everything below it. A map alternates keys and values.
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

    /// The same text can have another meaning with quotes.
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

    /// The data without anchors, but with alias names. Equal values give equal strings.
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

    /// `place` holds the child index for each level.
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

pub fn documents(judge: Judge, text: &str) -> Option<Vec<Value>> {
    (judge.read)(text)?.into_iter().map(value_of).collect()
}

/// Only the judges that follow the same rules as we do for this text.
pub fn fair(judges: &[Judge], text: &str) -> Vec<(Judge, Vec<Value>)> {
    let Some(ours) = documents(OURSELVES, text) else {
        return Vec::new();
    };
    let judges = judges.iter().filter(|judge| !(judge.has_other_rules)(text));
    let read = judges.filter_map(|judge| Some((*judge, documents(*judge, text)?)));
    read.filter(|(_, theirs)| *theirs == ours).collect()
}

/// The anchors of a document with their data, aliases expanded.
#[derive(Default)]
pub struct WrittenOut {
    /// `None` inside of the value with this anchor.
    anchors: HashMap<String, Option<String>>,
    size: usize,
}

impl WrittenOut {
    const LARGEST: usize = 200_000;

    /// The data in source order, aliases expanded. `None` if it gets too large or an alias is unknown.
    pub fn read(&mut self, value: &Value) -> Option<String> {
        self.read_all(value, &mut Vec::new(), &mut Vec::new())
    }

    /// Visits every value once, because an anchor name can occur again further down.
    fn read_all(&mut self, value: &Value, place: &mut Vec<usize>, all: &mut AllData) -> Option<String> {
        let tag = value.tag.as_ref().map_or(String::new(), |tag| format!("!<{tag}> "));
        if let Some(anchor) = &value.anchor {
            self.anchors.insert(anchor.clone(), None);
        }
        let mut parts = Vec::new();
        for (number, below) in value.below.iter().enumerate() {
            place.push(number);
            parts.push(self.read_all(below, place, all)?);
            place.pop();
        }
        let data = match value.kind {
            Kind::Alias => self.anchors.get(&value.text)?.clone()?,
            Kind::Scalar => value.meaning(),
            Kind::Map => format!("{tag}{{{}}}", parts.join(", ")),
            Kind::List => format!("{tag}[{}]", parts.join(", ")),
        };
        self.size += data.len();
        if self.size > Self::LARGEST {
            return None;
        }
        if let Some(anchor) = &value.anchor {
            // the same anchor inside of the value comes later and counts
            let known = self.anchors.entry(anchor.clone()).or_default();
            known.get_or_insert_with(|| data.clone());
        }
        all.push((place.clone(), data.clone()));
        Some(data)
    }
}

/// Every node of a document as its place and its data.
pub type AllData = Vec<(Vec<usize>, String)>;

/// Aliases are expanded.
pub fn all_data(document: &Value) -> Option<AllData> {
    let mut all = Vec::new();
    WrittenOut::default().read_all(document, &mut Vec::new(), &mut all)?;
    Some(all)
}

/// A node that a path can name.
#[derive(Clone, Debug)]
pub struct Target {
    pub document: usize,
    pub path: Path,
    /// The child index for each level, where keys count as children too.
    pub place: Vec<usize>,
    pub node: NodeId,
}

/// Does not follow aliases.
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

/// Sorted.
pub fn comments(tree: &Tree) -> Vec<String> {
    let mut found: Vec<_> = tree
        .comments()
        .map(|comment| tree.raw(comment.span).trim_end().to_string())
        .collect();
    found.sort();
    found
}

/// Every wanted string must be found at least as often.
pub fn none_is_lost(wanted: &[String], found: &[String], what: &str) {
    let mut left = found.to_vec();
    for one in wanted {
        match left.iter().position(|other| other == one) {
            Some(number) => drop(left.swap_remove(number)),
            None => panic!("{one:?} is lost, {what}"),
        }
    }
}

/// Every byte of the input decides something.
pub struct Decisions<'i>(pub std::slice::Iter<'i, u8>);

impl Decisions<'_> {
    pub fn below(&mut self, limit: usize) -> usize {
        self.0.next().map_or(0, |byte| *byte as usize) % limit.max(1)
    }

    pub fn pick<T: Copy>(&mut self, parts: &[T]) -> T {
        parts[self.below(parts.len())]
    }
}

pub fn random_inputs(count: usize, check: impl Fn(&[u8])) {
    let mut numbers = random::Numbers(random::start() + 7);
    for _ in 0..count {
        check(&std::array::from_fn::<u8, 60, _>(|_| numbers.below(256) as u8));
    }
}

/// Everyday files with a place and a new value for each.
pub fn random_files(count: usize, check: impl Fn(&[u8])) {
    let mut numbers = random::Numbers(random::start() + 13);
    for _ in 0..count {
        let mut input = vec![numbers.below(256) as u8, numbers.below(256) as u8];
        let value = numbers.pick(random::NEW_VALUES);
        let text = random::Maker::new(&mut numbers).file();
        input.extend(format!("{value}{DIVIDER}{text}").bytes());
        check(&input);
    }
}

/// Separates the parts of an input.
pub const DIVIDER: &str = "\n====\n";

/// The numbers at the start of an input and the texts after them. `None` if there are too few.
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

/// The whole lines before and after a span.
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
