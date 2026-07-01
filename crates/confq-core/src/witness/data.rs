//! The data of a text, with aliases, merge keys and tags put in.

use super::Doubt;
use super::read::{Content, DEEPEST, Node, Source};
use crate::reader::{Meaning, read};
use std::collections::{BTreeMap, HashMap, HashSet};

const MOST_VALUES: usize = 200_000;
/// More text than this does not come out of aliases.
const MOST_COPIED: usize = 20_000_000;

/// The fields that can name an item of a list.
pub(super) const NAMING_FIELDS: [&str; 7] = ["name", "id", "key", "path", "alias", "title", "host"];
/// These tell items with the same name apart: mounts and devices of Kubernetes, parameters of OpenAPI, tolerations and
/// selectors of Kubernetes.
pub(super) const SECOND_NAMES: [&str; 5] = ["mountPath", "devicePath", "in", "effect", "operator"];

/// So many single values can name an item, such as in `- from: {app: web}`.
const LONGEST_NAME: usize = 4;

const MAP_TAG: &str = "tag:yaml.org,2002:map";
const LIST_TAG: &str = "tag:yaml.org,2002:seq";
const TEXT_TAG: &str = "tag:yaml.org,2002:str";

/// How programs read a single value.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum ReadAs {
    Text,
    /// Without quotes, and at least one program reads it as something else than text.
    Word,
    Tagged(String),
    /// The name of an anchor.
    Alias,
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct Key {
    pub(super) text: String,
    is_word: bool,
}

/// `None` is the usual tag.
type Tag = Option<String>;

/// The first key of a map. The order of the keys is no data, so two of them are always equal.
#[derive(Clone, Eq, Debug)]
pub(super) struct First(Option<Key>);

impl PartialEq for First {
    fn eq(&self, _: &First) -> bool {
        true
    }
}

impl std::hash::Hash for First {
    fn hash<H: std::hash::Hasher>(&self, _: &mut H) {}
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) enum Data {
    Text {
        read_as: ReadAs,
        value: String,
    },
    List {
        tag: Tag,
        items: Vec<Data>,
    },
    Map {
        tag: Tag,
        entries: BTreeMap<Key, Data>,
        first: First,
    },
    /// A map with a key that is there twice. Programs read different things in it.
    Unclear,
}

/// What distinguishes a Kubernetes object: kind, name and namespace.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(super) struct Title {
    kind: String,
    name: String,
    namespace: Option<String>,
}

impl Title {
    pub(super) fn show(&self) -> String {
        match &self.namespace {
            Some(namespace) => format!("{} {namespace}/{}", self.kind, self.name),
            None => format!("{} {}", self.kind, self.name),
        }
    }
}

impl Data {
    pub(super) fn is_null(&self) -> bool {
        matches!(self, Data::Text { read_as: ReadAs::Word, value } if read(value).yaml12 == Meaning::Null)
    }

    /// Nothing gets lost if other data takes its place.
    pub(super) fn is_nothing(&self) -> bool {
        match self {
            Data::Text { .. } => self.is_null(),
            Data::List { tag, items } => tag.is_none() && items.is_empty(),
            Data::Map { tag, entries, .. } => tag.is_none() && entries.is_empty(),
            Data::Unclear => false,
        }
    }

    pub(super) fn tag(&self) -> Option<&str> {
        match self {
            Data::Text { .. } | Data::Unclear => None,
            Data::List { tag, .. } | Data::Map { tag, .. } => tag.as_deref(),
        }
    }

    pub(super) fn items(&self) -> &[Data] {
        match self {
            Data::List { items, .. } => items,
            _ => &[],
        }
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &Key> {
        self.entries().into_iter().flat_map(BTreeMap::keys)
    }

    /// In the order of [`Data::keys`].
    pub(super) fn values(&self) -> impl Iterator<Item = &Data> {
        self.entries().into_iter().flat_map(BTreeMap::values)
    }

    pub(super) fn text(&self) -> Option<&str> {
        match self {
            Data::Text { value, .. } => Some(value),
            _ => None,
        }
    }

    pub(super) fn entry(&self, key: &Key) -> Option<&Data> {
        self.entries()?.get(key)
    }

    fn entries(&self) -> Option<&BTreeMap<Key, Data>> {
        match self {
            Data::Map { entries, .. } => Some(entries),
            _ => None,
        }
    }

    fn below(&self, name: &str) -> Option<&Data> {
        self.entry(&Key {
            text: name.into(),
            is_word: false,
        })
    }

    pub(super) fn is_alias(&self) -> bool {
        matches!(
            self,
            Data::Text {
                read_as: ReadAs::Alias,
                ..
            }
        )
    }

    /// What stands behind `<<`.
    pub(super) fn merge_keys(&self) -> Option<&Data> {
        self.entry(&Key {
            text: "<<".into(),
            is_word: true,
        })
    }

    /// True if an alias is somewhere in it.
    pub(super) fn has_aliases(&self) -> bool {
        match self {
            Data::Text { .. } => self.is_alias(),
            Data::List { items, .. } => items.iter().any(Data::has_aliases),
            Data::Map { entries, .. } => entries.values().any(Data::has_aliases),
            Data::Unclear => false,
        }
    }

    /// The only value of a map, such as the one of `job` in `- job: {name: web}`.
    pub(super) fn only_value(&self) -> Option<&Data> {
        let entries = self.entries()?;
        entries.values().next().filter(|_| entries.len() == 1)
    }

    /// The text of a single value in a map, `None` if it is empty.
    pub(super) fn field(&self, name: &str) -> Option<&str> {
        match self.below(name)? {
            Data::Text { read_as, value } if !value.is_empty() && !matches!(read_as, ReadAs::Tagged(_)) => Some(value),
            _ => None,
        }
    }

    /// How people know an item: by a field with its name, or by its first entry, such as `alert` and `web is down`.
    pub(super) fn known_by(&self) -> Option<(&str, String)> {
        let named = NAMING_FIELDS.iter().find_map(|field| {
            let inner = self.only_value().or_else(|| self.below("metadata"));
            let name = self.field(field).or_else(|| inner?.field(field))?;
            Some((*field, name.to_string()))
        });
        named.or_else(|| {
            let Data::Map {
                first: First(first), ..
            } = self
            else {
                return None;
            };
            let key = first.as_ref()?;
            let value = self.entry(key)?;
            // a longer one is the content of the item, and no name
            let is_short = value.text().is_some() || self.only_value().is_none() && value.count_texts() <= LONGEST_NAME;
            is_short.then(|| (key.text.as_str(), value.in_words()))
        })
    }

    fn count_texts(&self) -> usize {
        let below: usize = self.items().iter().chain(self.values()).map(Data::count_texts).sum();
        below + usize::from(self.text().is_some())
    }

    fn in_words(&self) -> String {
        match self {
            Data::Text { value, .. } => value.clone(),
            Data::List { items, .. } => items.iter().map(Data::in_words).collect::<Vec<_>>().join(" "),
            Data::Map { entries, .. } => {
                let entries = entries
                    .iter()
                    .map(|(key, value)| format!("{}: {}", key.text, value.in_words()));
                entries.collect::<Vec<_>>().join(", ")
            }
            Data::Unclear => String::new(),
        }
    }

    pub(super) fn title(&self) -> Option<Title> {
        let about = self.below("metadata").unwrap_or(self);
        Some(Title {
            kind: self.field("kind")?.into(),
            name: about.field("name")?.into(),
            namespace: about.field("namespace").map(String::from),
        })
    }

    /// True for a map or a list whose entries have addresses of their own.
    pub(super) fn is_open(&self) -> bool {
        match self {
            Data::Text { .. } | Data::Unclear => false,
            Data::List { tag, items } => tag.is_none() && names(items, "name").is_some(),
            Data::Map { tag, entries, .. } => tag.is_none() && !entries.is_empty(),
        }
    }
}

/// The names of the items, if each one has a name of its own.
pub(super) fn names<'data>(items: &'data [Data], field: &str) -> Option<Vec<&'data str>> {
    let names: Vec<_> = items.iter().map(|item| item.field(field)).collect::<Option<_>>()?;
    let is_clear = names.iter().collect::<HashSet<_>>().len() == names.len();
    (!names.is_empty() && is_clear).then_some(names)
}

/// The titles of the documents, if each one has a title of its own.
pub(super) fn titles(documents: &[Data]) -> Option<Vec<Title>> {
    let titles: Vec<_> = documents.iter().map(Data::title).collect::<Option<_>>()?;
    let is_clear = titles.iter().collect::<HashSet<_>>().len() == titles.len();
    (!titles.is_empty() && is_clear).then_some(titles)
}

/// Something that some program takes this key for.
#[derive(PartialEq, Eq, Hash, Debug)]
enum Reading<'text> {
    Text(&'text str),
    Null,
    /// Also true and false, which are 1 and 0 in Python.
    Whole(i128),
    Fraction(u64),
    /// Seconds, and the digits behind the point.
    Time(i64, &'text str),
}

/// All readings of a key.
fn readings(text: &str, is_plain: bool) -> Vec<Reading<'_>> {
    let mut found = vec![Reading::Text(text)];
    if is_plain {
        let reading = read(text);
        let others = [reading.yaml11, reading.yaml12].map(|meaning| match meaning {
            Meaning::Null => Some(Reading::Null),
            Meaning::Boolean(is_true) => Some(Reading::Whole(is_true.into())),
            Meaning::Integer(Some(number)) => Some(Reading::Whole(number)),
            Meaning::Float(number) => Some(fraction(number)),
            Meaning::Date => time(text),
            _ => None,
        });
        for reading in others.into_iter().flatten() {
            if !found.contains(&reading) {
                found.push(reading);
            }
        }
    }
    found
}

/// Some programs take `1.0` and `1` for the same key.
#[expect(
    clippy::cast_possible_truncation,
    reason = "only whole numbers that fit are converted"
)]
fn fraction<'text>(number: f64) -> Reading<'text> {
    const LARGEST: f64 = 9_007_199_254_740_992.0;
    if number.fract() == 0.0 && number.abs() <= LARGEST {
        Reading::Whole(number as i128)
    } else {
        Reading::Fraction(number.to_bits())
    }
}

/// The same for each way to write a time.
fn time(word: &str) -> Option<Reading<'_>> {
    const PRECISION: usize = 6;
    let is_blank = [' ', '\t'];
    let (date, rest) = word.split_once(['T', 't', ' ', '\t']).unwrap_or((word, ""));
    let rest = rest.trim_start_matches(is_blank);
    let zone_start = rest.find(['Z', '+', '-', ' ', '\t']).unwrap_or(rest.len());
    let (clock, zone) = rest.split_at_checked(zone_start)?;
    let (clock, fraction) = clock.split_once('.').unwrap_or((clock, ""));
    let numbers = |text: &str, separator: char| -> Vec<i64> {
        text.split(separator).filter_map(|part| part.parse().ok()).collect()
    };
    let seconds = |parts: &[i64]| {
        parts
            .iter()
            .zip([3600, 60, 1])
            .map(|(part, unit)| part * unit)
            .sum::<i64>()
    };
    let [year, month, day] = numbers(date, '-').try_into().ok()?;
    // March is the first month here, so that a leap day is the last one
    let (year, month) = if month < 3 {
        (year - 1, month + 9)
    } else {
        (year, month - 3)
    };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (month * 306 + 5) / 10 + day;
    let zone = zone.trim_start_matches(is_blank);
    let offset = zone.trim_start_matches(['Z', '+', '-']);
    let offset = match offset
        .len()
        .checked_sub(2)
        .and_then(|middle| offset.split_at_checked(middle))
    {
        Some((hours, minutes)) if !offset.contains(':') && !hours.is_empty() => {
            seconds(&numbers(&format!("{hours}:{minutes}"), ':'))
        }
        _ => seconds(&numbers(offset, ':')),
    };
    let offset = if zone.starts_with('-') { -offset } else { offset };
    let fraction = fraction.get(..PRECISION).unwrap_or(fraction).trim_end_matches('0');
    Some(Reading::Time(
        days * 86_400 + seconds(&numbers(clock, ':')) - offset,
        fraction,
    ))
}

/// Reads a key. Other nodes than single values are no keys that an address can have.
pub(super) fn key(source: &Source, node: &Node) -> Result<Key, Doubt> {
    match &node.content {
        Content::Text { value, is_plain } if node.tag.is_none() && !node.is_block => Ok(Key {
            text: value.clone(),
            is_word: *is_plain && read(value).needs_quotes(),
        }),
        _ => Err(no_word(source, node)),
    }
}

pub(super) fn no_word(source: &Source, key: &Node) -> Doubt {
    let line = key.line + 1;
    Doubt::new(if source.line(key.line).contains("{{") {
        format!("line {line} has {{{{ }}}} without quotes")
    } else {
        format!("the key in line {line} is no plain word")
    })
}

pub(super) fn is_merge_key(key: &Key) -> bool {
    key.is_word && key.text == "<<"
}

/// A key that is there twice for at least one program, with both lines.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct DoubleKey {
    /// The keys that lead to it, without the numbers of items.
    pub(super) place: Vec<String>,
    pub(super) name: String,
    pub(super) lines: [usize; 2],
}

impl DoubleKey {
    pub(super) fn show(&self) -> String {
        twice("key", &self.name, self.lines)
    }
}

/// Such as `the key type is there twice (lines 5 and 7)`.
pub(super) fn twice(what: &str, name: &str, [first, second]: [usize; 2]) -> String {
    let lines = if first == second {
        format!("line {}", first + 1)
    } else {
        format!("lines {} and {}", first + 1, second + 1)
    };
    format!("the {what} {name} is there twice ({lines})")
}

#[derive(Debug)]
pub(super) struct DataReader<'source, 'text> {
    source: &'source Source<'text>,
    /// False if the data behind an alias is put in its place.
    keeps_aliases: bool,
    count: usize,
    /// How many aliases lead here.
    aliases: usize,
    /// The length of the texts that came out of aliases.
    copied: usize,
    path: Vec<&'source str>,
    double_keys: Vec<DoubleKey>,
}

impl<'source, 'text> DataReader<'source, 'text> {
    pub(super) fn new(source: &'source Source<'text>, keeps_aliases: bool) -> Self {
        DataReader {
            source,
            keeps_aliases,
            count: 0,
            aliases: 0,
            copied: 0,
            path: Vec::new(),
            double_keys: Vec::new(),
        }
    }

    pub(super) fn documents(mut self) -> Result<(Vec<Data>, Vec<DoubleKey>), Doubt> {
        let roots = self.source.roots.iter();
        let documents = roots.map(|root| self.read_at(root.node, 0)).collect::<Result<_, _>>()?;
        Ok((documents, self.double_keys))
    }

    fn read_at(&mut self, number: usize, depth: usize) -> Result<Data, Doubt> {
        self.count += 1;
        if self.count > MOST_VALUES || depth > DEEPEST {
            return Err(Doubt::new("it has too many values or levels"));
        }
        let source = self.source;
        let node = source.node(number).ok_or_else(Doubt::no_data)?;
        if let Content::Text { value, .. } = &node.content
            && self.aliases > 0
        {
            self.copied += value.len();
            if self.copied > MOST_COPIED {
                return Err(Doubt::new("it has too much text behind its aliases"));
            }
        }
        let own_tag = |usual: &str| node.tag.clone().filter(|tag| tag != usual);
        Ok(match &node.content {
            Content::Alias { name, .. } if self.keeps_aliases => Data::Text {
                read_as: ReadAs::Alias,
                value: name.clone(),
            },
            Content::Alias { target, .. } => {
                let count = self.double_keys.len();
                self.aliases += 1;
                let data = self.read_at(*target, depth + 1)?;
                self.aliases -= 1;
                // its own place has them already
                self.double_keys.truncate(count);
                data
            }
            Content::Text { value, is_plain } => Data::Text {
                read_as: match &node.tag {
                    Some(tag) if tag != TEXT_TAG && tag != "!" => ReadAs::Tagged(tag.clone()),
                    None if *is_plain && read(value).needs_quotes() => ReadAs::Word,
                    _ => ReadAs::Text,
                },
                value: value.clone(),
            },
            Content::List(items) => {
                let items = items.iter().map(|item| self.read_at(*item, depth + 1));
                Data::List {
                    items: items.collect::<Result<_, _>>()?,
                    tag: own_tag(LIST_TAG),
                }
            }
            Content::Map(children) => {
                let entries = self.entries(children, depth)?;
                let first = children
                    .first()
                    .and_then(|first| key(source, source.node(*first)?).ok());
                entries.map_or(Data::Unclear, |entries| Data::Map {
                    first: First(first.filter(|key| entries.contains_key(key))),
                    entries,
                    tag: own_tag(MAP_TAG),
                })
            }
        })
    }

    /// `None` if a key is there twice.
    fn entries(&mut self, children: &[usize], depth: usize) -> Result<Option<BTreeMap<Key, Data>>, Doubt> {
        let source = self.source;
        let mut is_clear = true;
        let mut own = BTreeMap::new();
        let mut merged: BTreeMap<Key, Data> = BTreeMap::new();
        let mut seen: HashMap<Reading<'source>, usize> = HashMap::new();
        for [name, value] in children.as_chunks::<2>().0 {
            let Some(node) = source.node(*name) else { continue };
            let key = key(source, node)?;
            if let Content::Text { value, is_plain } = &node.content {
                self.path.push(value);
                let first = readings(value, *is_plain)
                    .into_iter()
                    .fold(None, |first, reading| first.or(seen.insert(reading, node.line)));
                if let Some(first) = first {
                    is_clear = false;
                    self.double_keys.push(DoubleKey {
                        place: self.path.iter().map(ToString::to_string).collect(),
                        name: value.clone(),
                        lines: [first, node.line],
                    });
                }
            }
            let data = self.read_at(*value, depth + 1)?;
            self.path.pop();
            if self.keeps_aliases || !is_merge_key(&key) {
                own.insert(key, data);
                continue;
            }
            let maps = match data {
                Data::List { items, .. } => items,
                one => vec![one],
            };
            for map in maps {
                if map == Data::Unclear {
                    is_clear = false;
                    continue;
                }
                let Data::Map { entries, .. } = map else {
                    return Err(Doubt::new(format!(
                        "line {} merges something that is no map",
                        node.line + 1
                    )));
                };
                for (key, value) in entries {
                    merged.entry(key).or_insert(value);
                }
            }
        }
        merged.extend(own);
        Ok(is_clear.then_some(merged))
    }
}
