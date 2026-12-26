//! Resolves paths.

use crate::entries::Places;
use crate::path::{Path, Position, Step};
use crate::problem::{Problem, Result};
use crate::reader::Meaning;
use crate::template::{check_collection, unreadable_definition};
use crate::text::{MOST_SHOWN, listed, shown_alias};
use crate::tree::{Kind, NodeId, Style, Tree};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

const THE_KEY: &str = "the key";
const MANY_ENTRIES: usize = 32;
/// A key that is written out counts before an alias with the same name.
const KINDS_OF_NAMES: [Kind; 2] = [Kind::Scalar, Kind::Alias];

/// For each large map its entries by their keys. A key can appear twice.
pub(crate) type LargeMaps = HashMap<NodeId, HashMap<String, Vec<(NodeId, NodeId)>>>;

pub(crate) type LargeLists = HashMap<NodeId, Vec<NodeId>>;

/// The target of a path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Found {
    /// `None` for a list item and for a whole document.
    pub key: Option<NodeId>,
    /// Can be an alias.
    pub value: NodeId,
    /// The last alias or merge key on the way. Changing the value then affects every other use of the anchor.
    pub alias: Option<NodeId>,
}

impl Tree<'_> {
    /// For a text without any document.
    pub(crate) fn nothing_there(&self) -> Problem {
        let is_blank = self.text().trim_start_matches('\u{FEFF}').trim().is_empty();
        let message = if is_blank {
            "the file is empty"
        } else {
            "the file has no keys and no values"
        };
        Problem::new("no-such-document", message, "")
    }

    /// Resolves a path in a document, counted from 0. Aliases and merge keys are followed.
    pub fn find(&self, document: usize, path: &Path) -> Result<Found> {
        let Some(root) = self.documents().get(document).and_then(|document| document.root) else {
            if let Some(problem) = unreadable_definition(self).filter(|_| self.documents().is_empty()) {
                return Err(problem);
            }
            if self.documents().is_empty() {
                return Err(self.nothing_there());
            }
            let message = format!(
                "there is no document {}, the text has {}",
                document + 1,
                self.documents().len()
            );
            return Err(Problem::new(
                "no-such-document",
                message,
                "the first document has the number 1",
            ));
        };
        let mut found = Found {
            key: None,
            value: root,
            alias: None,
        };
        for (depth, step) in path.steps().iter().enumerate() {
            let next = self.next(found, step);
            let is_last = depth + 1 == path.steps().len();
            if !is_last && let Some(section) = step.as_key().and_then(|key| self.section_beside_key(found.value, key)) {
                found = section;
                continue;
            }
            found = next.map_err(|problem| {
                let part = |depth: usize| -> Path { path.steps().iter().take(depth).cloned().collect() };
                let is_bare = self.bare_action(found.value).is_some();
                if (is_bare || matches!(problem.code, "not-a-map" | "not-a-list"))
                    && let Some(action) = self.action_in_value(found.value, &part(depth))
                {
                    return Problem {
                        code: problem.code,
                        ..action
                    };
                }
                let here = part(depth + 1);
                let message = match problem.message.strip_prefix(THE_KEY) {
                    Some(twice) if problem.code == "double-key" => format!("{THE_KEY} {here}{twice}"),
                    _ if problem.code == "open-quote" => problem.message,
                    _ => format!("there is nothing at {here}: {}", problem.message),
                };
                Problem { message, ..problem }
            })?;
        }
        Ok(found)
    }

    pub(crate) fn next(&self, found: Found, step: &Step) -> Result<Found> {
        let collection = self.resolve(found.value)?;
        let next = self.child(collection, step)?;
        let through_alias = (collection != found.value).then_some(found.value);
        Ok(Found {
            alias: next.alias.or(through_alias).or(found.alias),
            ..next
        })
    }

    /// Why nobody can know what is in a value that a template writes.
    fn action_in_value(&self, value: NodeId, path: &Path) -> Option<Problem> {
        let is_single = self.is_template() && self.node(value).kind == Kind::Scalar;
        (is_single || self.bare_action(value).is_some())
            .then(|| check_collection(&Places::new(self), value, path).err())
            .flatten()
    }

    /// Follows an alias to its value. Returns any other node unchanged.
    pub fn resolve(&self, id: NodeId) -> Result<NodeId> {
        if self.node(id).kind != Kind::Alias {
            return Ok(id);
        }
        self.anchors().target(id).ok_or_else(|| {
            let message = format!(
                "the alias {} has no anchor before it",
                shown_alias(self.raw(self.node(id).span))
            );
            Problem::new("unknown-alias", message, "check the name").at(self.place_of(id))
        })
    }

    /// True for an unquoted `<<` and for a key tagged `!!merge`.
    pub fn is_merge_key(&self, key: NodeId) -> bool {
        self.reading(key).yaml11 == Meaning::Merge || self.tag(key) == Meaning::Merge.tag()
    }

    /// `collection` must not be an alias.
    pub(crate) fn child(&self, collection: NodeId, step: &Step) -> Result<Found> {
        let node = self.node(collection);
        let problem =
            |code, message: String, hint: &str| Err(Problem::new(code, message, hint).at(self.place(node.span.start)));
        let (is_for_map, position) = (step.as_key().is_some(), step.as_position());
        match (node.kind, step.as_key(), position) {
            // the path stays the same if a second block with this name comes
            (Kind::Map, _, Some(Position::At(0))) if self.is_single_block(collection) => Ok(Found {
                key: None,
                value: collection,
                alias: None,
            }),
            (Kind::Map, _, Some(Position::At(_))) if self.is_single_block(collection) => problem(
                "no-such-item",
                "there is only one block".into(),
                "it is [0] and a new one is [+]",
            ),
            (Kind::Map, Some(key), _) => self.child_of_map(collection, key),
            (Kind::List, _, Some(Position::At(index))) => match self.item(collection, index) {
                Some(value) => Ok(Found {
                    key: None,
                    value,
                    alias: None,
                }),
                None => {
                    let message = format!("the list has {}", plural(self.children(collection).count(), "item"));
                    problem("no-such-item", message, "the first one is [0] and a new one is [+]")
                }
            },
            (Kind::Map, None, Some(Position::End)) if self.is_block(collection) => problem(
                "no-such-item",
                "[+] is a new block, so it has no value yet".into(),
                "use a number such as [0]",
            ),
            (Kind::List, _, Some(Position::End)) => problem(
                "no-such-item",
                "[+] is a new item, so it has no value yet".into(),
                "use a number such as [0]",
            ),
            (_, _, Some(_)) if !is_for_map => problem(
                "not-a-list",
                format!("this is {}, not a list", self.describe(collection)),
                "",
            ),
            _ => problem(
                "not-a-map",
                format!("this is {}, not a map", self.describe(collection)),
                "",
            ),
        }
    }

    /// Looks in the map itself first, then in its merge keys in the order of YAML 1.1.
    fn child_of_map(&self, map: NodeId, wanted: &str) -> Result<Found> {
        let mut visited = HashSet::new();
        // a stack of maps to search
        let mut open = vec![(map, None)];
        while let Some((map, alias)) = open.pop() {
            if !visited.insert(map) {
                continue;
            }
            if let Some((key, value)) = self.entry(map, wanted)? {
                return Ok(Found {
                    key: Some(key),
                    value,
                    alias,
                });
            }
            let merged = self
                .entries(map)
                .filter(|(key, _)| self.is_merge_key(*key))
                .map(|(_, value)| value);
            let mut sources: Vec<_> = merged
                .flat_map(|value| {
                    let alias = alias.or(Some(value));
                    self.merged_maps(value).into_iter().map(move |map| (map, alias))
                })
                .collect();
            sources.reverse();
            open.append(&mut sources);
        }
        Err(self.unknown_key(map, wanted))
    }

    /// The name of a key in a path. An alias as a key stands for the text behind it. `None` for a map or a list.
    pub fn key_name(&self, key: NodeId) -> Option<Cow<'_, str>> {
        let key = self.resolve(key).ok()?;
        (self.node(key).kind == Kind::Scalar).then(|| self.value(key))
    }

    /// False for an alias as a key if its name is written out in the same map too.
    pub(crate) fn counts(&self, map: NodeId, key: NodeId, name: &str) -> bool {
        let is_other = || matches!(self.entry(map, name), Ok(Some((other, _))) if other != key);
        self.node(key).kind != Kind::Alias || !is_other()
    }

    /// A duplicate key is an error, because programs disagree on which one counts.
    pub(crate) fn entry(&self, map: NodeId, wanted: &str) -> Result<Option<(NodeId, NodeId)>> {
        if self.entries(map).nth(MANY_ENTRIES).is_some() {
            let keys = self.large_maps().get(&map).and_then(|keys| keys.get(wanted));
            return match keys.map(Vec::as_slice) {
                Some([first, (second, _), ..]) => Err(self.double_key_problem(THE_KEY, first.0, *second)),
                Some([only]) => Ok(Some(*only)),
                _ => Ok(None),
            };
        }
        for kind in KINDS_OF_NAMES {
            let mut entries = self.entries(map).filter(|(key, _)| {
                self.node(*key).kind == kind && self.key_name(*key).is_some_and(|name| name == wanted)
            });
            let first = entries.next();
            if let (Some((first, _)), Some((second, _))) = (first, entries.next()) {
                return Err(self.double_key_problem(THE_KEY, first, second));
            }
            if first.is_some() {
                return Ok(first);
            }
        }
        Ok(None)
    }

    fn item(&self, list: NodeId, index: usize) -> Option<NodeId> {
        if index < MANY_ENTRIES {
            return self.children(list).nth(index);
        }
        self.large_lists().get(&list)?.get(index).copied()
    }

    /// The items of each large list, because every search for one would go through those before it.
    fn large_lists(&self) -> &LargeLists {
        self.large_lists.get_or_init(|| {
            let lists = self.roots().flat_map(|root| self.below(root));
            let lists = lists.filter(|list| self.node(*list).kind == Kind::List);
            let large = lists.filter(|list| self.children(*list).nth(MANY_ENTRIES).is_some());
            large.map(|list| (list, self.children(list).collect())).collect()
        })
    }

    /// The entries of each large map by their keys, because many searches would go through all of them again.
    fn large_maps(&self) -> &LargeMaps {
        self.large_maps.get_or_init(|| {
            let maps = self.roots().flat_map(|root| self.below(root));
            let large = maps.filter(|map| self.entries(*map).nth(MANY_ENTRIES).is_some());
            let keys = |map: NodeId| {
                let mut keys: HashMap<String, Vec<(NodeId, NodeId)>> = HashMap::new();
                for kind in KINDS_OF_NAMES {
                    let mut own: HashMap<String, Vec<(NodeId, NodeId)>> = HashMap::new();
                    for (key, value) in self.entries(map).filter(|(key, _)| self.node(*key).kind == kind) {
                        if let Some(name) = self.key_name(key) {
                            own.entry(name.into_owned()).or_default().push((key, value));
                        }
                    }
                    for (name, entries) in own {
                        keys.entry(name).or_insert(entries);
                    }
                }
                (map, keys)
            };
            large.map(keys).collect()
        })
    }

    /// A merge key has a map or a list of maps.
    pub(crate) fn merged_maps(&self, value: NodeId) -> Vec<NodeId> {
        let resolve = |id| self.resolve(id).ok();
        let is_map = |id: &NodeId| self.node(*id).kind == Kind::Map;
        match resolve(value) {
            Some(list) if self.node(list).kind == Kind::List => {
                self.children(list).filter_map(resolve).filter(is_map).collect()
            }
            map => map.into_iter().filter(is_map).collect(),
        }
    }

    fn unknown_key(&self, map: NodeId, wanted: &str) -> Problem {
        let wrong = match self.wrong_names(wanted) {
            Ok(wrong) => wrong,
            Err(problem) => return problem,
        };
        let keys = self.entries(map).map(|(key, _)| key);
        let keys = keys.filter(|key| !wrong.contains(&self.node(*key).span.start));
        let keys: Vec<_> = keys.filter_map(|key| self.key_name(key)).collect();
        let show = |key: &str| Path::from_iter([Step::Key(key.into())]).to_string();
        let place = self.place_of(map);
        let hint = match wanted {
            "*" => "every entry is [*]",
            "**" => "any depth is [**]",
            _ => "",
        };
        if let Some(key) = keys
            .iter()
            .find(|key| key.strip_prefix(wanted).is_some_and(|rest| rest.starts_with('.')))
        {
            let message = format!(
                "there is a key {}, write it in double quotes because of the dot",
                show(key)
            );
            return Problem::new("no-such-key", message, "").at(place);
        }
        let shown: Vec<_> = keys.iter().map(|key| show(key)).collect();
        let message = if keys.is_empty() {
            "the map is empty".to_string()
        } else {
            format!("the keys are {}", listed(&shown, MOST_SHOWN))
        };
        Problem::new("no-such-key", message, hint).at(place)
    }

    /// The kind of a node, in words for a message.
    pub fn describe(&self, id: NodeId) -> &'static str {
        let node = self.node(id);
        match node.kind {
            Kind::Map => "a map",
            Kind::List => "a list",
            Kind::Alias => "an alias",
            Kind::Scalar if node.style == Style::Empty => "an empty value",
            Kind::Scalar => "a single value",
        }
    }
}

/// `1 item`, `2 items`
pub(crate) fn plural(count: usize, word: &str) -> String {
    if count == 1 {
        format!("1 {word}")
    } else {
        format!("{count} {word}s")
    }
}

#[cfg(test)]
mod tests {
    use crate::parse;
    use crate::path::{Path, Step};

    fn find(text: &str, path: &str) -> Result<(String, bool), String> {
        let tree = parse(text).valid().unwrap();
        let found = tree
            .find(0, &path.parse().unwrap())
            .map_err(|problem| format!("{}: {problem}", problem.code))?;
        Ok((tree.raw(tree.node(found.value).span).to_string(), found.alias.is_some()))
    }

    #[test]
    fn paths_lead_to_values() {
        let text = "a:\n  b.c: [1, {d: 2}]\n  '0': zero\n\"-\": dash\n";
        for (path, expected) in [
            (r#"a."b.c"[1].d"#, "2"),
            ("/a/b.c/1/d", "2"),
            ("/a/0", "zero"),
            ("a.0", "zero"),
            ("-", "dash"),
            ("", text.trim_end()),
        ] {
            assert_eq!(find(text, path), Ok((expected.into(), false)), "{path}");
        }
    }

    #[test]
    fn a_large_map_is_searched_like_a_small_one() {
        for count in [3, 32, 33, 34, 500] {
            let keys: String = (0..count).map(|number| format!("k{number}: {number}\n")).collect();
            let text = format!("{keys}\"a b\": x\n<<: {{merged: y}}\n? [c]\n: z\ntwice: 1\ntwice: 2\n");
            assert_eq!(find(&text, "k2"), Ok(("2".into(), false)));
            assert_eq!(
                find(&text, &format!("k{}", count - 1)),
                Ok(((count - 1).to_string(), false))
            );
            assert_eq!(find(&text, "\"a b\""), Ok(("x".into(), false)));
            assert_eq!(find(&text, "merged"), Ok(("y".into(), true)));
            assert!(find(&text, "twice").unwrap_err().starts_with("double-key: "), "{count}");
            assert!(find(&text, "none").unwrap_err().starts_with("no-such-key: "), "{count}");
        }
    }

    #[test]
    fn a_large_list_is_searched_like_a_small_one() {
        for count in [31, 32, 33, 34, 500] {
            let items: String = (0..count).map(|number| format!("- [{number}]\n")).collect();
            for index in [0, 30, 31, 32, 33, 499] {
                let found = find(&items, &format!("[{index}][0]"));
                match index < count {
                    true => assert_eq!(found, Ok((index.to_string(), false)), "{count}"),
                    false => assert!(found.unwrap_err().contains(&format!("the list has {count} items"))),
                }
            }
        }
    }

    #[test]
    fn all_items_of_a_long_list_are_found_quickly() {
        const COUNT: usize = 100_000;
        let text = "- 1\n".repeat(COUNT);
        let tree = parse(&text).valid().unwrap();
        let start = std::time::Instant::now();
        for index in 0..COUNT {
            assert!(tree.find(0, &Path::from_iter([Step::Index(index)])).is_ok());
        }
        assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
    }

    #[test]
    fn aliases_and_merge_keys_are_followed() {
        let text = "x: &x {a: 1, b: 2}\ny: &y {b: 3, c: 4}\nz: {<<: [*x, *y], a: 5}\nw: {<<: *x, '<<': no}\nv: *x\n\
                    u: {<<: {<<: *y, d: 6}}\n";
        for (path, expected, is_from_alias) in [
            ("z.a", "5", false),
            ("z.b", "2", true),
            ("z.c", "4", true),
            ("w.a", "1", true),
            ("v.b", "2", true),
            ("v", "*x", false),
            ("u.d", "6", true),
            ("u.c", "4", true),
        ] {
            assert_eq!(find(text, path), Ok((expected.into(), is_from_alias)), "{path}");
        }
    }

    #[test]
    fn an_alias_as_a_key_has_the_name_behind_it() {
        for count in [0, 100] {
            let more: String = (0..count).map(|number| format!("  k{number}: 1\n")).collect();
            let text = format!(
                "a: &x b\nl: &l [1]\nm:\n  *x : 2\n  ? *l\n  : 3\n{more}both:\n  *x : 4\n  b: 5\n{more}\
                 twice:\n  *x : 1\n  *x : 2\n{more}"
            );
            assert_eq!(find(&text, "m.b"), Ok(("2".into(), false)));
            assert_eq!(find(&text, "both.b"), Ok(("5".into(), false)));
            assert!(find(&text, "m.x").unwrap_err().contains("the keys are b"));
            assert!(find(&text, "twice.b").unwrap_err().starts_with("double-key"));
        }
    }

    #[test]
    fn maps_may_merge_themselves_and_each_other_very_often() {
        assert!(find("a: &a {<<: *a}", "a.b").unwrap_err().starts_with("no-such-key"));
        let mut text = String::from("m0: &m0 {end: 1}\n");
        for number in 1..20_000 {
            text.push_str(&format!("m{number}: &m{number} {{<<: *m{}}}\n", number - 1));
        }
        assert_eq!(find(&text, "m19999.end"), Ok(("1".into(), true)));
    }

    #[test]
    fn what_is_missing_is_explained() {
        let text =
            "database.yml:\n  port: 1\nlist: [1, 2]\nname: x\n? [a]\n: 1\nempty:\ntwice: 1\ntwice: 2\nlost: *lost\n";
        for (path, code, expected) in [
            (
                "database.port",
                "no-such-key",
                r#"there is nothing at database: there is a key "database.yml", write it in double"#,
            ),
            (
                "list[2]",
                "no-such-item",
                "line 3, column 7: there is nothing at list[2]: the list has 2 items",
            ),
            ("list[+]", "no-such-item", "a new item"),
            ("/list/-", "no-such-item", "a new item"),
            ("list.a", "not-a-map", "this is a list, not a map"),
            ("name[0]", "not-a-list", "this is a single value, not a list"),
            ("name.x", "not-a-map", "not a map"),
            ("/name/0", "not-a-map", "not a map"),
            ("empty.x", "not-a-map", "this is an empty value"),
            ("nothing", "no-such-key", r#"the keys are "database.yml", list, name"#),
            (
                "*",
                "no-such-key",
                r#"there is nothing at *: the keys are "database.yml", list"#,
            ),
            (
                "/**",
                "no-such-key",
                r#"there is nothing at /**: the keys are "database.yml", list"#,
            ),
            (
                "twice",
                "double-key",
                "line 9, column 1: the key twice appears twice, on line 8 and on line 9",
            ),
            (
                "lost.x",
                "unknown-alias",
                r#"the alias "*lost" has no anchor before it"#,
            ),
        ] {
            let problem = find(text, path).unwrap_err();
            assert!(
                problem.starts_with(code) && problem.contains(expected),
                "{path}: {problem}"
            );
        }
        let many: String = (0..10).map(|number| format!("k{number}: 1\n")).collect();
        assert!(find(&many, "x").unwrap_err().ends_with("k6, k7 and 2 more"));
        assert!(find("{}", "x").unwrap_err().ends_with("the map is empty"));
        for path in ["a.b", "a.b.c", "a[0]"] {
            let problem = find("a: {{ toYaml .Values.a }}\n", path).unwrap_err();
            assert!(
                problem.contains("a: the template action {{ toYaml .Values.a }} on line 1 belongs to this value"),
                "{path}: {problem}"
            );
        }
        let tree = parse("a: 1\n");
        let hint = |path: &str| tree.find(0, &path.parse().unwrap()).unwrap_err().hint;
        assert_eq!(
            (hint("*"), hint("**")),
            ("every entry is [*]".into(), "any depth is [**]".into())
        );
        assert_eq!(
            tree.find(1, &"a".parse().unwrap()).unwrap_err().code,
            "no-such-document"
        );
    }
}
