//! The paths and texts of all versions. Each one is kept once and known by a number, so comparing is quick.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use ymlio_core::{Path, Problem, Result, Step as CoreStep, is_bare_toml_key};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct TextId(u32);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub(super) struct PathId(u32);

pub(super) const WHOLE_FILE: PathId = PathId(0);

/// What an entry of a list is known by.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Field {
    Name,
    Id,
    /// The part before the first `=` of a text such as `PORT=80`.
    Variable,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum DocumentName {
    Only,
    /// Kind and name of a Kubernetes object, such as `Deployment/web`.
    Object(TextId),
    /// The first one is 1.
    Number(u32),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Step {
    Document(DocumentName),
    Key(TextId),
    Entry(Field, TextId),
    /// An entry of a list without a name, the first one is 0.
    Number(u32),
    /// An unnamed entry that this version lacks: its contents, and a number if the same contents are missing again.
    Missing(u64, u32),
    /// The same key again in one map. The last one counts and has no number, the first one is 1.
    Again(u32),
    Comment,
}

#[derive(Debug)]
struct Link {
    parent: PathId,
    step: Step,
    depth: u32,
    /// The closest key, which can be this step itself.
    key: Option<TextId>,
}

#[derive(Debug)]
pub(super) struct Names {
    texts: HashMap<Rc<str>, TextId>,
    text_list: Vec<Rc<str>>,
    links: Vec<Link>,
    children: HashMap<(PathId, Step), PathId>,
    /// Keys such as `environment`. An entry of their lists is known by its name, even `HOST` alone.
    variable_keys: HashSet<TextId>,
    /// Where any version has several blocks of the same name in HCL. A single one is the first of them there.
    repeated_blocks: HashSet<PathId>,
    single_blocks: HashSet<PathId>,
    /// Keys whose lists were read with numbers.
    numbered_keys: HashSet<TextId>,
    /// Some versions were read with numbers where names are needed.
    pub(super) is_outdated: bool,
    /// A version was TOML, so keys are written with the quotes that TOML needs.
    pub(super) has_toml: bool,
    /// Nothing is read again, so the numbers stay.
    pub(super) is_last_attempt: bool,
}

fn number(length: usize) -> u32 {
    u32::try_from(length).unwrap_or(u32::MAX)
}

impl Names {
    pub(super) fn new() -> Names {
        Names {
            texts: HashMap::new(),
            text_list: Vec::new(),
            links: vec![Link {
                parent: WHOLE_FILE,
                step: Step::Document(DocumentName::Only),
                depth: 0,
                key: None,
            }],
            children: HashMap::new(),
            variable_keys: HashSet::new(),
            repeated_blocks: HashSet::new(),
            single_blocks: HashSet::new(),
            numbered_keys: HashSet::new(),
            is_outdated: false,
            has_toml: false,
            is_last_attempt: false,
        }
    }

    pub(super) fn add_variable_keys(&mut self, keys: &HashSet<TextId>) {
        for key in keys {
            let is_late = self.variable_keys.insert(*key) && self.numbered_keys.contains(key);
            self.is_outdated |= is_late && !self.is_last_attempt;
        }
    }

    pub(super) fn add_repeated_block(&mut self, path: PathId) {
        let is_late = self.repeated_blocks.insert(path) && self.single_blocks.contains(&path);
        self.is_outdated |= is_late && !self.is_last_attempt;
    }

    /// True if it is read as the first of several.
    pub(super) fn add_single_block(&mut self, path: PathId) -> bool {
        self.single_blocks.insert(path);
        self.is_repeated_block(path)
    }

    pub(super) fn is_repeated_block(&self, path: PathId) -> bool {
        self.repeated_blocks.contains(&path)
    }

    pub(super) fn is_single_block(&self, path: PathId) -> bool {
        self.single_blocks.contains(&path) && !self.is_repeated_block(path)
    }

    pub(super) fn variable_keys(&self) -> &HashSet<TextId> {
        &self.variable_keys
    }

    pub(super) fn add_numbered_key(&mut self, key: TextId) {
        self.numbered_keys.insert(key);
    }

    /// True if the path is in a list that would have names if one of its entries were a text such as `PORT=80`.
    pub(super) fn has_numbered_key(&self, path: PathId) -> bool {
        let key = self.key_above(path);
        key.is_some_and(|key| self.numbered_keys.contains(&key) && !self.variable_keys.contains(&key))
    }

    pub(super) fn add_text(&mut self, text: &str) -> TextId {
        if let Some(id) = self.texts.get(text) {
            return *id;
        }
        let id = TextId(number(self.text_list.len()));
        let text: Rc<str> = text.into();
        self.text_list.push(Rc::clone(&text));
        self.texts.insert(text, id);
        id
    }

    pub(super) fn text(&self, id: TextId) -> &str {
        self.text_list.get(id.0 as usize).map_or("", |text| text)
    }

    pub(super) fn add(&mut self, parent: PathId, step: Step) -> PathId {
        if let Some(id) = self.children.get(&(parent, step)) {
            return *id;
        }
        let id = PathId(number(self.links.len()));
        let depth = self.depth(parent) + 1;
        let key = match step {
            Step::Key(key) => Some(key),
            _ => self.key_above(parent),
        };
        self.links.push(Link {
            parent,
            step,
            depth,
            key,
        });
        self.children.insert((parent, step), id);
        id
    }

    fn link(&self, path: PathId) -> Option<&Link> {
        self.links.get(path.0 as usize)
    }

    fn depth(&self, path: PathId) -> u32 {
        self.link(path).map_or(0, |link| link.depth)
    }

    /// `None` for the whole file.
    pub(super) fn last_step(&self, path: PathId) -> Option<Step> {
        self.link(path).filter(|link| link.depth > 0).map(|link| link.step)
    }

    /// `None` for the whole file.
    pub(super) fn parent(&self, path: PathId) -> Option<PathId> {
        self.link(path).filter(|link| link.depth > 0).map(|link| link.parent)
    }

    pub(super) fn key_above(&self, path: PathId) -> Option<TextId> {
        self.link(path)?.key
    }

    pub(super) fn is_numbered(&self, path: PathId) -> bool {
        matches!(self.last_step(path), Some(Step::Number(_) | Step::Missing(..)))
    }

    /// True if this place, or an unnamed entry around it, is not in the version.
    pub(super) fn is_missing(&self, path: PathId) -> bool {
        let mut steps = self.upwards(path).map(|path| self.last_step(path));
        steps.any(|step| matches!(step, Some(Step::Missing(..))))
    }

    pub(super) fn is_document(&self, path: PathId) -> bool {
        matches!(self.last_step(path), Some(Step::Document(_)))
    }

    /// The path itself comes first.
    pub(super) fn upwards(&self, path: PathId) -> impl Iterator<Item = PathId> + '_ {
        std::iter::successors(Some(path), |path| self.parent(*path))
    }

    /// A path contains itself.
    pub(super) fn contains(&self, around: PathId, inner: PathId) -> bool {
        let Some(levels) = self.depth(inner).checked_sub(self.depth(around)) else {
            return false;
        };
        self.upwards(inner).nth(levels as usize) == Some(around)
    }

    pub(super) fn steps_between(&self, around: PathId, inner: PathId) -> Vec<Step> {
        let mut steps: Vec<_> = self
            .upwards(inner)
            .take_while(|path| *path != around)
            .filter_map(|path| self.last_step(path))
            .collect();
        steps.reverse();
        steps
    }

    /// The place below `to` that is where `path` is below `from`.
    pub(super) fn transfer(&mut self, path: PathId, from: PathId, to: PathId) -> PathId {
        let steps = self.steps_between(from, path);
        steps.into_iter().fold(to, |parent, step| self.add(parent, step))
    }

    /// A path for people, and its document if the file has several.
    pub(super) fn show(&self, path: PathId) -> (Option<String>, String) {
        let mut document = None;
        let mut shown = String::new();
        for step in self.steps_between(WHOLE_FILE, path) {
            match step {
                Step::Document(DocumentName::Only) => {}
                Step::Document(DocumentName::Object(name)) => document = Some(self.text(name).to_string()),
                Step::Document(DocumentName::Number(number)) => document = Some(number.to_string()),
                Step::Key(key) if self.has_toml && !is_bare_toml_key(self.text(key)) => {
                    let dot = if shown.is_empty() { "" } else { "." };
                    shown.push_str(&format!("{dot}\"{}\"", escaped(self.text(key))));
                }
                Step::Key(key) => shown.push_str(&show_key(self.text(key), shown.is_empty())),
                Step::Entry(field, name) => shown.push_str(&show_entry(field, self.text(name))),
                Step::Number(number) => shown.push_str(&format!("[{number}]")),
                Step::Missing(..) => shown.push_str("[?]"),
                Step::Again(number) => shown.push_str(&format!("{AGAIN}{number})")),
                Step::Comment => {}
            }
        }
        (document, shown)
    }
}

fn show_key(key: &str, is_first: bool) -> String {
    let key = CoreStep::Key(key.to_string());
    if is_first {
        return Path::from_iter([key]).to_string();
    }
    // only the first key needs quotes because of a / at its start
    let path = Path::from_iter([CoreStep::Key("a".into()), key]).to_string();
    path.strip_prefix('a').unwrap_or(&path).to_string()
}

fn show_entry(field: Field, name: &str) -> String {
    let key = match field {
        Field::Name => "name",
        Field::Id => "id",
        Field::Variable => return format!("[{}=]", quote_if_needed(name)),
    };
    format!("[{key}={}]", quote_if_needed(name))
}

fn quote_if_needed(name: &str) -> String {
    if name.contains(['"', '\\', ']', '[', '=']) || name.chars().any(|character| character.is_control()) {
        format!("\"{}\"", escaped(name))
    } else {
        name.to_string()
    }
}

fn escaped(name: &str) -> String {
    name.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Comes after a key that is there again.
const AGAIN: &str = " (key number ";

/// Only the history knows such a path.
pub(crate) fn has_key_number(path: &str) -> bool {
    matches!(find_entry(path, path), Ok(Some(_))) && path.contains(AGAIN)
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Wanted {
    Key(String),
    Number(usize),
    Entry(Field, String),
    /// One of several same keys, but not the last one.
    Again(u32),
}

impl Wanted {
    /// A position in a list can be another entry in another version.
    pub(super) fn is_number(&self) -> bool {
        match self {
            Wanted::Key(key) => key.parse::<usize>().is_ok(),
            Wanted::Number(_) => true,
            Wanted::Entry(..) | Wanted::Again(_) => false,
        }
    }
}

/// Reads a path such as `spec.containers[name=web].env[PORT=]`.
pub(super) fn read_path(text: &str) -> Result<Vec<Wanted>> {
    let mut wanted = Vec::new();
    let mut rest = text;
    loop {
        let next = if text.starts_with('/') {
            None
        } else {
            find_entry(text, rest)?
        };
        let before = rest
            .get(..next.as_ref().map_or(rest.len(), |next| next.start))
            .unwrap_or_default();
        let before = match before.strip_prefix('.') {
            Some(inner) if !wanted.is_empty() && !inner.is_empty() => inner,
            _ if !wanted.is_empty() && !before.is_empty() && !before.starts_with('[') => {
                let message = format!("the path {text} needs a dot after the bracket");
                return Err(Problem::new("wrong-path", message, "write a dot before each key"));
            }
            _ => before,
        };
        for step in before.parse::<Path>()?.steps() {
            wanted.push(match step {
                CoreStep::Key(key) | CoreStep::Pointer(key) => Wanted::Key(key.clone()),
                CoreStep::Index(number) => Wanted::Number(*number),
                CoreStep::NewItem => {
                    let message = "[+] is a new entry, so it has no history".to_string();
                    return Err(Problem::new("wrong-path", message, "use a number such as [0]"));
                }
            });
        }
        let Some(next) = next else {
            return Ok(wanted);
        };
        wanted.push(next.wanted);
        rest = rest.get(next.end..).unwrap_or_default();
    }
}

struct FoundEntry {
    start: usize,
    end: usize,
    wanted: Wanted,
}

/// `text` is the rest of `path`. Finds the next `[name=...]`, `[id=...]`, `[NAME=]` or ` (key number 1)` outside of quotes.
fn find_entry(path: &str, text: &str) -> Result<Option<FoundEntry>> {
    let mut is_quoted = false;
    let mut characters = text.char_indices();
    while let Some((start, character)) = characters.next() {
        match character {
            '\\' if is_quoted => {
                characters.next();
            }
            '"' => is_quoted = !is_quoted,
            ' ' if !is_quoted => {
                let behind = text.get(start..).and_then(|text| text.strip_prefix(AGAIN));
                let number = behind
                    .and_then(|behind| behind.split_once(')'))
                    .map(|(number, _)| number);
                if let Some((digits, number)) = number.and_then(|digits| Some((digits, digits.parse().ok()?))) {
                    return Ok(Some(FoundEntry {
                        start,
                        end: start + AGAIN.len() + digits.len() + 1,
                        wanted: Wanted::Again(number),
                    }));
                }
            }
            '[' if !is_quoted => {
                let inside = text.get(start + 1..).unwrap_or_default();
                if let Some((wanted, length)) = read_entry(inside) {
                    return Ok(Some(FoundEntry {
                        start,
                        end: start + 1 + length,
                        wanted,
                    }));
                }
                let word = inside.split_once(']').map(|(word, _)| word);
                if word.is_some_and(|word| word.contains('=')) {
                    let message = format!("the path {path} has brackets that cannot be read");
                    let hint = "write [name=web] or [id=web], and [PORT=] for a text such as PORT=80";
                    return Err(Problem::new("wrong-path", message, hint));
                }
                if let Some(word) = word.filter(|word| is_name(word)) {
                    let start = path.len() - text.len() + start;
                    let (before, after) = path.split_at_checked(start).unwrap_or_default();
                    let after = after.get(word.len() + 2..).unwrap_or_default();
                    let message = format!("the path {path} has [{word}], but an entry needs a number or a name");
                    let hint = format!(
                        "write {before}[{word}=]{after} for the text {word} or {word}=1, \
                         and {before}[name={word}]{after} for an entry with this name"
                    );
                    return Err(Problem::new("wrong-path", message, hint));
                }
            }
            _ => {}
        }
    }
    Ok(None)
}

fn is_name(word: &str) -> bool {
    let is_usual = |character: char| character.is_alphanumeric() || "_-./:".contains(character);
    word.chars().all(is_usual) && word.contains(char::is_alphabetic)
}

/// Reads the text after a bracket up to the closing one.
fn read_entry(text: &str) -> Option<(Wanted, usize)> {
    let (first, after_first) = read_word(text, '=')?;
    let (second, rest) = read_word(after_first, ']')?;
    let length = text.len() - rest.len();
    let wanted = match first.as_str() {
        "" => return None,
        _ if second.is_empty() => Wanted::Entry(Field::Variable, first),
        "name" => Wanted::Entry(Field::Name, second),
        "id" => Wanted::Entry(Field::Id, second),
        _ => return None,
    };
    Some((wanted, length))
}

/// Reads a word, which may be in double quotes, and the mark after it.
fn read_word(text: &str, end: char) -> Option<(String, &str)> {
    let Some(quoted) = text.strip_prefix('"') else {
        let (word, rest) = text.split_once(end)?;
        return (!word.contains(['[', ']'])).then(|| (word.to_string(), rest));
    };
    let mut word = String::new();
    let mut characters = quoted.chars();
    loop {
        match characters.next()? {
            '"' => return characters.as_str().strip_prefix(end).map(|rest| (word, rest)),
            '\\' => word.push(characters.next()?),
            character => word.push(character),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_kept_once_and_shown_as_it_is_typed() {
        let mut names = Names::new();
        let document = names.add(WHOLE_FILE, Step::Document(DocumentName::Only));
        let spec = names.add_text("spec.x");
        let spec = names.add(document, Step::Key(spec));
        let web = names.add_text("web");
        let web = names.add(spec, Step::Entry(Field::Name, web));
        let port = names.add_text("PORT");
        let port = names.add(web, Step::Entry(Field::Variable, port));
        assert_eq!(names.show(port), (None, r#""spec.x"[name=web][PORT=]"#.to_string()));
        assert_eq!(names.add(document, Step::Key(TextId(0))), spec);
        assert!(names.contains(spec, port) && names.contains(WHOLE_FILE, spec) && names.contains(web, web));
        assert!(!names.contains(port, spec));
        let other = names.add(document, Step::Number(3));
        let moved = names.transfer(port, spec, other);
        assert_eq!(names.show(moved).1, "[3][name=web][PORT=]");
    }

    #[test]
    fn typed_paths_know_entries_by_name() {
        let entry = |field, name: &str| Wanted::Entry(field, name.into());
        let key = |key: &str| Wanted::Key(key.into());
        for (text, expected) in [
            ("", vec![]),
            ("a.b[0]", vec![key("a"), key("b"), Wanted::Number(0)]),
            ("/a/b~1c", vec![key("a"), key("b/c")]),
            (
                "a[name=web].b[0][id=7]",
                vec![
                    key("a"),
                    entry(Field::Name, "web"),
                    key("b"),
                    Wanted::Number(0),
                    entry(Field::Id, "7"),
                ],
            ),
            ("env[PORT=]", vec![key("env"), entry(Field::Variable, "PORT")]),
            (
                r#"a[name="x ] \"y\""].b"#,
                vec![key("a"), entry(Field::Name, "x ] \"y\""), key("b")],
            ),
            (r#""a[name=b]".c"#, vec![key("a[name=b]"), key("c")]),
            (
                r#"web."a b" (key number 2).c"#,
                vec![key("web"), key("a b"), Wanted::Again(2), key("c")],
            ),
            ("a (key number x)", vec![key("a (key number x)")]),
        ] {
            assert_eq!(read_path(text).unwrap(), expected, "{text}");
        }
        for text in ["a[b=c]", "a[name=b]c", "a[=b]", "a[+]", "a..b", "a[x]"] {
            assert!(!read_path(text).unwrap_err().hint.is_empty(), "{text}");
        }
        for (text, expected) in [
            ("web.env[MODE]", "web.env[MODE=]"),
            ("a[name=b].env[MODE][0]", "a[name=b].env[MODE=][0]"),
        ] {
            let hint = read_path(text).unwrap_err().hint;
            assert!(hint.starts_with(&format!("write {expected} for")), "{hint}");
        }
    }
}
