//! Paths to a value, in our own syntax or as a JSON Pointer.

use crate::problem::{Problem, Result};
use crate::text::{excerpt, is_dangerous, on_one_line};
use std::fmt;
use std::str::FromStr;

/// One step of a path.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Step {
    /// A key of a map.
    Key(String),
    /// An item of a list, counted from 0.
    Index(usize),
    /// A new item at the end of a list, written `[+]`.
    NewItem,
    /// A step of a JSON Pointer, where `0` can be a key or an index.
    Pointer(String),
}

/// A position in a list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Position {
    /// An existing item, counted from 0.
    At(usize),
    /// After the last item.
    End,
}

impl Step {
    /// What this step means in a map.
    pub fn as_key(&self) -> Option<&str> {
        match self {
            Step::Key(key) | Step::Pointer(key) => Some(key),
            Step::Index(_) | Step::NewItem => None,
        }
    }

    /// What this step means in a list.
    pub fn as_position(&self) -> Option<Position> {
        match self {
            Step::Index(index) => Some(Position::At(*index)),
            Step::NewItem => Some(Position::End),
            Step::Pointer(token) if token == "-" => Some(Position::End),
            Step::Pointer(token) if token == "0" || !token.starts_with('0') => parse_index(token).map(Position::At),
            Step::Pointer(_) | Step::Key(_) => None,
        }
    }
}

/// The path to a value in a document, such as `"database.yml".ports[0]`. Empty for the whole document.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Path(Vec<Step>);

impl Path {
    /// The steps from the root to the value.
    pub fn steps(&self) -> &[Step] {
        &self.0
    }

    /// True for the whole document.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn name(&self) -> String {
        if self.is_empty() {
            "the document".into()
        } else {
            self.to_string()
        }
    }

    /// A copy of the path with one more step.
    pub fn join(&self, step: Step) -> Path {
        self.0.iter().cloned().chain([step]).collect()
    }

    /// Adds a step.
    pub fn push(&mut self, step: Step) {
        self.0.push(step);
    }

    /// Takes the last step away.
    pub fn pop(&mut self) -> Option<Step> {
        self.0.pop()
    }

    /// The path of the parent and the last step. `None` for the whole document.
    pub fn split_last(&self) -> Option<(Path, &Step)> {
        self.0.split_last().map(|(last, before)| (Path(before.to_vec()), last))
    }

    /// Parses a JSON Pointer (RFC 6901) such as `/paths/~1pets/0`.
    pub fn from_pointer(text: &str) -> Result<Path> {
        if text.is_empty() {
            return Ok(Path::default());
        }
        let Some(tokens) = text.strip_prefix('/') else {
            let message = format!("the JSON Pointer {} does not start with a /", excerpt(text));
            return Err(Problem::new("wrong-path", message, "add a / at the start"));
        };
        tokens
            .split('/')
            .map(|token| unescape_token(token).map(Step::Pointer))
            .collect()
    }
}

impl FromIterator<Step> for Path {
    fn from_iter<Steps: IntoIterator<Item = Step>>(steps: Steps) -> Path {
        Path(steps.into_iter().collect())
    }
}

fn unescape_token(token: &str) -> Result<String> {
    let mut parts = token.split('~');
    let mut key = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let (character, rest) = match (part.strip_prefix('0'), part.strip_prefix('1')) {
            (Some(rest), _) => ('~', rest),
            (_, Some(rest)) => ('/', rest),
            _ => {
                let message = format!("the ~ in {} needs a 0 or a 1 after it", excerpt(token));
                return Err(Problem::new("wrong-path", message, "write ~0 for a ~ and ~1 for a /"));
            }
        };
        key.push(character);
        key.push_str(rest);
    }
    Ok(key)
}

fn parse_index(digits: &str) -> Option<usize> {
    // usize::from_str would accept a sign
    digits
        .bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| digits.parse().ok())?
}

impl FromStr for Path {
    type Err = Problem;

    /// Parses `a.b[0].c`, `"a key".b`, `list[+]`, or a JSON Pointer if the text starts with `/`.
    fn from_str(text: &str) -> Result<Path> {
        let step = |step| match step {
            Typed::Step(step) => Ok(step),
            Typed::Item { key, value } => Err(no_number(text, &format!("{key}={value}"))),
            Typed::Every | Typed::Anywhere => {
                let message = format!("the path {text} means several values, and here only one is possible");
                Err(Problem::new("several-places", message, "name one of them"))
            }
        };
        read_steps(text)?.into_iter().map(step).collect()
    }
}

/// A step as typed, before it is matched with a document.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Typed {
    Step(Step),
    /// The list item with this value, `[name=web]`, or the text that is or starts with the key, `[PORT=]`.
    Item {
        key: String,
        value: String,
    },
    /// Every entry of a map or a list, `[*]`.
    Every,
    /// Any number of steps, `[**]`. A key follows.
    Anywhere,
}

fn no_number(path: &str, inside: &str) -> Problem {
    let message = format!("the path {path} needs a number such as [0] in place of [{inside}]");
    let is_from_end = inside
        .strip_prefix('-')
        .is_some_and(|number| number.parse::<usize>().is_ok());
    let is_star = !inside.is_empty() && inside.bytes().all(|byte| matches!(byte, b'*' | b' '));
    let hint = if is_from_end {
        "items count from the first one, which is [0]"
    } else if is_star {
        "[*] is every entry, and [**] is any depth"
    } else if inside.starts_with('+') || inside.ends_with('+') {
        "[+] adds an item at the end, and add in a JSON Patch puts one in front of another"
    } else if inside.starts_with('=') || !inside.contains('=') {
        "[name=web] is the item with this name, and a key with brackets needs double quotes"
    } else {
        "put a key with brackets in double quotes"
    };
    Problem::new("wrong-path", message, hint)
}

pub(crate) fn read_steps(text: &str) -> Result<Vec<Typed>> {
    if text.starts_with('/') {
        let path = Path::from_pointer(text)?;
        return Ok(path.0.into_iter().map(Typed::Step).collect());
    }
    let wrong = |message: String, hint: &str| Err(Problem::new("wrong-path", message, hint));
    let mut steps = Vec::new();
    let mut rest = text;
    loop {
        let mut characters = rest.chars();
        let first = characters.next();
        if steps.last() == Some(&Typed::Anywhere) && (first != Some('.') || rest.starts_with(".[")) {
            let message = format!("the path {text} needs a key behind [**]");
            return wrong(message, "[**].image finds every image, however deep");
        }
        let Some(first) = first else {
            return Ok(steps);
        };
        let at = text.len() - rest.len() + 1;
        if first == '[' {
            let inside = characters.as_str();
            if let Some((step, after)) = read_item(inside) {
                steps.push(step);
                rest = after;
                continue;
            }
            let Some((inside, after)) = inside.split_once(']') else {
                return wrong(format!("the path {text} has a [ without a ]"), "add a ]");
            };
            steps.push(match inside {
                "*" => Typed::Every,
                "**" => Typed::Anywhere,
                "+" => Typed::Step(Step::NewItem),
                _ => Typed::Step(Step::Index(parse_index(inside).ok_or_else(|| no_number(text, inside))?)),
            });
            rest = after;
            continue;
        }
        if first == '.' {
            if steps.is_empty() {
                let message = format!("the path {text} must not start with a dot");
                return wrong(message, "put a key that starts with a dot in double quotes");
            }
            rest = characters.as_str();
            if rest.is_empty() {
                return wrong(
                    format!("the path {text} ends with a dot"),
                    "add a key or leave the dot out",
                );
            }
            if rest.starts_with(['.', '[']) {
                let message = format!("the path {text} has no key after the dot at position {at}");
                return wrong(message, "add a key or leave the dot out");
            }
        } else if !steps.is_empty() {
            let message = format!("the path {text} needs a dot or a bracket at position {at}");
            return wrong(message, "write a dot before each key");
        }
        let (key, after) = if rest.starts_with('"') {
            let Some(quoted) = quoted_key(rest) else {
                return wrong(
                    format!("the path {text} has an opening quote without a closing one"),
                    "add a \"",
                );
            };
            quoted
        } else {
            let (key, after) = rest.split_at(rest.find(['.', '[']).unwrap_or(rest.len()));
            (key.to_string(), after)
        };
        steps.push(Typed::Step(Step::Key(key)));
        rest = after;
    }
}

/// Splits `path=value` at the first `=` that is not part of the path, as in `list[name=web].on=a[0]`.
pub(crate) fn split_value(text: &str) -> Option<(&str, &str)> {
    let mut rest = text;
    while !text.starts_with('/') && !rest.starts_with('=') {
        rest = if rest.starts_with('"') {
            quoted_key(rest)?.1
        } else if let Some(inside) = rest.strip_prefix('[') {
            read_item(inside).map_or_else(|| Some(inside.split_once(']')?.1), |(_, after)| Some(after))?
        } else if let Some(after) = rest.strip_prefix('.') {
            after
        } else {
            rest.get(rest.find(['.', '[', '='])?..)?
        };
    }
    let end = text.len() - rest.len() + rest.find('=')?;
    Some((text.get(..end)?, text.get(end + 1..)?))
}

/// Parses `name=web]` and returns the rest. Both parts may be in double quotes.
fn read_item(text: &str) -> Option<(Typed, &str)> {
    let (key, rest) = if text.starts_with('"') {
        let (key, after) = quoted_key(text)?;
        (key, after.strip_prefix('=')?)
    } else {
        let (key, rest) = text.split_once('=')?;
        (key.to_string(), rest)
    };
    if key.is_empty() || !text.starts_with('"') && key.contains([']', '[', '"']) {
        return None;
    }
    let (value, after) = if rest.starts_with('"') {
        let (value, after) = quoted_key(rest)?;
        (value, after.strip_prefix(']')?)
    } else {
        let (value, after) = rest.split_once(']')?;
        (value.to_string(), after)
    };
    Some((Typed::Item { key, value }, after))
}

/// Reads the escape after a `\`. Before an unknown letter the `\` is kept.
fn escaped(text: &str) -> Option<(char, &str)> {
    let mut characters = text.chars();
    let character = characters.next()?;
    let digits = match character {
        '"' | '\\' => return Some((character, characters.as_str())),
        'n' => return Some(('\n', characters.as_str())),
        'r' => return Some(('\r', characters.as_str())),
        't' => return Some(('\t', characters.as_str())),
        'x' => 2,
        'u' => 4,
        'U' => 8,
        _ => return None,
    };
    let (number, after) = characters.as_str().split_at_checked(digits)?;
    let number = u32::from_str_radix(number, 16).ok().and_then(char::from_u32)?;
    Some((number, after))
}

fn quoted_key(text: &str) -> Option<(String, &str)> {
    let mut key = String::new();
    let mut characters = text.chars();
    characters.next();
    loop {
        match characters.next()? {
            '"' => return Some((key, characters.as_str())),
            '\\' => match escaped(characters.as_str()) {
                Some((character, after)) => {
                    key.push(character);
                    characters = after.chars();
                }
                None => key.push('\\'),
            },
            character => key.push(character),
        }
    }
}

impl fmt::Display for Path {
    /// The output parses back to the same path.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let tokens: Option<Vec<_>> = self
            .0
            .iter()
            .map(|step| {
                match step {
                    // a pointer cannot express a line break without breaking the line
                    Step::Pointer(token) if !token.contains(is_dangerous) => Some(token),
                    _ => None,
                }
            })
            .collect();
        if let Some(tokens) = tokens {
            return tokens
                .iter()
                .try_for_each(|token| write!(formatter, "/{}", token.replace('~', "~0").replace('/', "~1")));
        }
        for (number, step) in self.0.iter().enumerate() {
            match step {
                Step::Index(index) => write!(formatter, "[{index}]")?,
                Step::NewItem => formatter.write_str("[+]")?,
                Step::Key(key) | Step::Pointer(key) => {
                    let is_first = number == 0;
                    formatter.write_str(if is_first { "" } else { "." })?;
                    // a leading / is reserved for JSON Pointer
                    if needs_quotes(key) || is_first && key.starts_with('/') {
                        let key = key.replace('\\', "\\\\").replace('"', "\\\"");
                        write!(formatter, "\"{}\"", on_one_line(&key))?;
                    } else {
                        formatter.write_str(key)?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn needs_quotes(key: &str) -> bool {
    let is_special = |character: char| {
        !character.is_ascii_alphanumeric()
            && (".[]\"\\".contains(character) || character.is_whitespace() || is_dangerous(character))
    };
    key.is_empty() || key.contains(is_special)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(text: &str) -> Step {
        Step::Key(text.into())
    }

    #[test]
    fn paths_are_read_and_written() {
        let cases = [
            ("", vec![]),
            ("a", vec![key("a")]),
            ("a.b[0].c", vec![key("a"), key("b"), Step::Index(0), key("c")]),
            (
                r#""database.yml".production.port"#,
                vec![key("database.yml"), key("production"), key("port")],
            ),
            (r#""./.env".__RAW"#, vec![key("./.env"), key("__RAW")]),
            ("[2][10]", vec![Step::Index(2), Step::Index(10)]),
            ("a.:url", vec![key("a"), key(":url")]),
            ("a.<<.b", vec![key("a"), key("<<"), key("b")]),
            ("größe.日本", vec![key("größe"), key("日本")]),
            (r#""say \"hi\"".x"#, vec![key("say \"hi\""), key("x")]),
            (r#""a\\b""#, vec![key("a\\b")]),
            (
                r#""a\nb\tc\x1b\u2028\U000e0041""#,
                vec![key("a\nb\tc\x1b\u{2028}\u{e0041}")],
            ),
            (r#""a\wb\x1""#, vec![key("a\\wb\\x1")]),
            (r#"a."[0]""#, vec![key("a"), key("[0]")]),
            (r#""""#, vec![key("")]),
            (r#""/pets"./x"#, vec![key("/pets"), key("/x")]),
            ("a[+].b", vec![key("a"), Step::NewItem, key("b")]),
            ("with space.x", vec![key("with space"), key("x")]),
        ];
        for (text, steps) in cases {
            let path: Path = text.parse().unwrap();
            assert_eq!(path.steps(), steps, "{text}");
            assert_eq!(
                path.to_string().parse::<Path>().unwrap(),
                path,
                "{text} is written as {path}"
            );
        }
    }

    #[test]
    fn a_value_begins_behind_its_whole_path() {
        for (text, expected) in [
            ("kind=Deployment", Some(("kind", "Deployment"))),
            ("a.b=c=d", Some(("a.b", "c=d"))),
            ("list[name=web].on=x", Some(("list[name=web].on", "x"))),
            (
                "a[*].path=spec.rules[0].name",
                Some(("a[*].path", "spec.rules[0].name")),
            ),
            ("a[*].path=x[k=v]", Some(("a[*].path", "x[k=v]"))),
            ("command=[\"a\", \"b\"]", Some(("command", "[\"a\", \"b\"]"))),
            ("[**].\"a=b]\".c=\"d", Some(("[**].\"a=b]\".c", "\"d"))),
            ("env[\"a]=b\"=].x=1", Some(("env[\"a]=b\"=].x", "1"))),
            ("a[0]=]", Some(("a[0]", "]"))),
            ("/a[0/b=c]=d", Some(("/a[0/b", "c]=d"))),
            ("a=", Some(("a", ""))),
            ("=a", Some(("", "a"))),
            ("list[name=web].on", None),
            ("\"a=b\"", None),
            ("a[b=c", None),
            ("a", None),
            ("", None),
        ] {
            assert_eq!(split_value(text), expected, "{text}");
        }
    }

    #[test]
    fn mistakes_in_a_path_are_explained() {
        let cases = [
            (".a", "must not start with a dot"),
            ("a.", "ends with a dot"),
            ("a..b", "no key after the dot at position 2"),
            ("a.[0]", "no key after the dot"),
            ("a[0]b", "needs a dot or a bracket at position 5"),
            ("a[x]", "needs a number"),
            ("a[-1]", "needs a number"),
            ("a[name=web]", "needs a number such as [0] in place of [name=web]"),
            ("a[-1]", "needs a number such as [0] in place of [-1]"),
            ("a[PORT=]", "needs a number such as [0] in place of [PORT=]"),
            ("a[+1]", "needs a number such as [0] in place of [+1]"),
            ("a[99999999999999999999999]", "needs a number"),
            ("a[0", "without a ]"),
            (r#""a.b"#, "without a closing one"),
            (r#""a"b"#, "needs a dot or a bracket"),
            ("/a~2", "needs a 0 or a 1"),
            ("/a~", "needs a 0 or a 1"),
            ("a[*].b", "the path a[*].b means several values"),
            ("[**].b", "the path [**].b means several values"),
            ("a[**]", "the path a[**] needs a key behind [**]"),
            ("[**][0]", "needs a key behind [**]"),
            ("[**][*].a", "needs a key behind [**]"),
            ("[**].[0]", "needs a key behind [**]"),
            ("[**]a", "needs a key behind [**]"),
            ("[**].", "ends with a dot"),
            ("a[***]", "needs a number"),
            ("a[*]b", "needs a dot or a bracket at position 5"),
        ];
        for (text, expected) in cases {
            let problem = text.parse::<Path>().unwrap_err();
            assert!(problem.message.contains(expected), "{text}: {problem}");
            assert!(!problem.hint.is_empty(), "{text}");
        }
        assert!(
            Path::from_pointer("a")
                .unwrap_err()
                .message
                .contains("does not start with a /")
        );
    }

    #[test]
    fn json_pointers_are_read_and_written() {
        for (text, token) in [
            ("/foo", "foo"),
            ("/", ""),
            ("/a~1b", "a/b"),
            ("/m~0n", "m~n"),
            ("/ ", " "),
            ("/~01", "~1"),
        ] {
            let path: Path = text.parse().unwrap();
            assert_eq!(path.steps(), [Step::Pointer(token.into())], "{text}");
            assert_eq!(path.to_string(), text);
        }
        assert!(Path::from_pointer("").unwrap().is_empty());
    }

    #[test]
    fn a_step_of_a_pointer_fits_to_maps_and_lists() {
        let position = |token: &str| Step::Pointer(token.into()).as_position();
        assert_eq!(
            [position("0"), position("12"), position("-")],
            [Some(Position::At(0)), Some(Position::At(12)), Some(Position::End)]
        );
        assert_eq!(
            [
                position("01"),
                position("+1"),
                position("1e0"),
                position(""),
                position("a")
            ],
            [None; 5]
        );
        assert_eq!(Step::Pointer("0".into()).as_key(), Some("0"));
        assert_eq!((key("0").as_position(), Step::Index(0).as_key()), (None, None));
    }

    #[test]
    fn a_path_grows_and_shrinks() {
        let path: Path = "a[0]".parse().unwrap();
        assert_eq!(path.join(key("b.c")).to_string(), r#"a[0]."b.c""#);
        let (around, last) = path.split_last().unwrap();
        assert_eq!((around.to_string().as_str(), last), ("a", &Step::Index(0)));
        assert!(Path::default().split_last().is_none());
        let mut grown = path.clone();
        grown.push(key("b"));
        assert_eq!(grown.to_string(), "a[0].b");
        assert_eq!((grown.pop(), &grown), (Some(key("b")), &path));
        let mixed = Path::from_pointer("/a~1b").unwrap().join(Step::Index(0));
        assert_eq!(mixed.to_string(), "a/b[0]");
    }
}
