//! Values that programs read in another way than people, and other traps.

mod exceptions;
mod format;
mod hidden;
mod plain;

pub use format::{Checked, Format};
pub(crate) use plain::{check as trap_in_word, show_float};

use crate::parser::{Options, Templates, parse_with};
use crate::problem::{Problem, Result};
use crate::suggest::closest;
use crate::text::{Lines, Place, Span, decode, excerpt, line_start};
use crate::tree::{Kind, NodeId, Style, Tree, Visit};
use exceptions::Exceptions;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::str::FromStr;

/// The name of a trap.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum Rule {
    /// `no` is false for some programs.
    BooleanWord,
    /// `3.10` becomes 3.1.
    LostZero,
    /// `007` becomes 7, and `010` can become 8.
    LeadingZero,
    /// `12:30:00` becomes 45000 for some programs.
    Base60,
    /// `1e-5`, `1_000` and `0o17` are numbers for some programs and text for others.
    NumberOrText,
    /// `12345678901234567890` is more than some programs can hold.
    RoundedNumber,
    /// `color: #fff` has no value.
    LostColor,
    /// The same key twice in one map.
    DuplicateKey,
    /// `*name` without `&name` before it.
    UnknownAlias,
    /// A character that nobody sees.
    InvisibleCharacter,
    /// This is not YAML.
    Syntax,
}

impl Rule {
    /// All rules.
    pub const ALL: [Rule; 11] = [
        Rule::BooleanWord,
        Rule::LostZero,
        Rule::LeadingZero,
        Rule::Base60,
        Rule::NumberOrText,
        Rule::RoundedNumber,
        Rule::LostColor,
        Rule::DuplicateKey,
        Rule::UnknownAlias,
        Rule::InvisibleCharacter,
        Rule::Syntax,
    ];

    /// The name that people write in an exception. It stays the same in all versions.
    pub fn name(self) -> &'static str {
        match self {
            Rule::BooleanWord => "boolean-word",
            Rule::LostZero => "lost-zero",
            Rule::LeadingZero => "leading-zero",
            Rule::Base60 => "base-60",
            Rule::NumberOrText => "number-or-text",
            Rule::RoundedNumber => "rounded-number",
            Rule::LostColor => "lost-color",
            Rule::DuplicateKey => "duplicate-key",
            Rule::UnknownAlias => "unknown-alias",
            Rule::InvisibleCharacter => "invisible-character",
            Rule::Syntax => "syntax",
        }
    }

    /// What the rule finds, in a few words.
    pub fn summary(self) -> &'static str {
        match self {
            Rule::BooleanWord => "yes, no, on or off without quotes",
            Rule::LostZero => "A version that loses its last zero",
            Rule::LeadingZero => "A number with a zero in front",
            Rule::Base60 => "A number with colons",
            Rule::NumberOrText => "A number for some programs and a text for others",
            Rule::RoundedNumber => "A number with more digits than some programs can hold",
            Rule::LostColor => "A color that is only a comment",
            Rule::DuplicateKey => "The same key twice in one map",
            Rule::UnknownAlias => "An alias without an anchor",
            Rule::InvisibleCharacter => "A character that nobody sees",
            Rule::Syntax => "This is not valid YAML",
        }
    }

    /// What happens and what helps, in one or two sentences.
    pub fn explanation(self) -> &'static str {
        match self {
            Rule::BooleanWord => {
                "Programs with YAML 1.1, such as Ansible and PyYAML, read these words as true or false. Write a text in \
                 quotes, and a switch as true or false."
            }
            Rule::LostZero => {
                "A version such as 3.10 is a number without quotes, and the number 3.10 is the same as 3.1. Write it in \
                 quotes."
            }
            Rule::LeadingZero => {
                "The zero in front of a number is lost, and some programs read the rest as an octal number. Write it in \
                 quotes if it is a text."
            }
            Rule::Base60 => {
                "Programs with YAML 1.1 read times and ports such as 22:22 as numbers with base 60. Write them in quotes."
            }
            Rule::NumberOrText => {
                "YAML 1.1 and YAML 1.2 have different forms of numbers, such as 1_000 and 1e3. Write a number in a form \
                 that both know, and a text in quotes."
            }
            Rule::RoundedNumber => {
                "JavaScript and some other programs round whole numbers with more than 15 digits. Write it in quotes if \
                 it is an id."
            }
            Rule::LostColor => {
                "A # after a space starts a comment, so the value is empty and the color is lost. Write the color in \
                 quotes."
            }
            Rule::DuplicateKey => {
                "Many programs take the last of the two values without a word, others refuse the file. Remove one of \
                 them."
            }
            Rule::UnknownAlias => {
                "A * at the start of a value points to an anchor (&) further up in the same document. Without the anchor \
                 the file cannot be read."
            }
            Rule::InvisibleCharacter => {
                "Such a character is often copied from a web page or a chat. It makes a text different from what people \
                 see. Delete it."
            }
            Rule::Syntax => "No program can read this file before the mistake is repaired.",
        }
    }

    /// True if programs cannot read the file because of it.
    pub fn is_error(self) -> bool {
        matches!(self, Rule::Syntax | Rule::UnknownAlias)
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

impl FromStr for Rule {
    type Err = Problem;

    fn from_str(text: &str) -> Result<Rule> {
        let names = || Rule::ALL.into_iter().map(Rule::name);
        Rule::ALL.into_iter().find(|rule| rule.name() == text).ok_or_else(|| {
            let known = names().collect::<Vec<_>>().join(", ");
            let message = format!("there is no rule {}, the rules are {known}", excerpt(text));
            let hint = closest(text, names()).map(|name| format!("did you mean {name}"));
            Problem::new("no-such-rule", message, hint.unwrap_or_default())
        })
    }
}

/// One trap.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Finding {
    /// Which trap it is.
    pub rule: Rule,
    /// Where it starts.
    pub place: Place,
    /// The place behind it.
    pub end: Place,
    /// What happens, one sentence.
    pub message: String,
    /// What to do about it, one sentence.
    pub fix: String,
}

/// What [`lint`] says about one file.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Report {
    /// The traps in the order of the file.
    pub findings: Vec<Finding>,
    /// Where a template stops being YAML. Then nothing is checked, because only the result of the template is YAML.
    pub template: Option<Place>,
}

/// Looks for traps in the bytes of a file and leaves out what the rules in `ignored` and the comments in the file allow:
/// `# ymlio: ignore boolean-word` beside the line or above it, or `# ymlio: ignore file boolean-word` for all lines.
///
/// A file that is not valid gives a finding too. Only a wrong name in an exception is an error.
///
/// ```
/// let report = ymlio_core::lint::lint(b"country: no\nversion: 1.10 # ymlio: ignore lost-zero\n", &[])?;
/// let rules: Vec<_> = report.findings.iter().map(|finding| finding.rule.name()).collect();
/// assert_eq!(rules, ["boolean-word"]);
/// # Ok::<(), ymlio_core::Problem>(())
/// ```
pub fn lint(content: &[u8], ignored: &[Rule]) -> Result<Report> {
    let is_ignored = |finding: &Finding| ignored.contains(&finding.rule);
    let text = match decode(content) {
        Ok(text) => text,
        Err(problem) => {
            let mut findings = vec![unreadable(&problem)];
            findings.retain(|finding| !is_ignored(finding));
            return Ok(Report {
                findings,
                template: None,
            });
        }
    };
    let read = |templates| {
        let options = Options {
            templates,
            ..Options::default()
        };
        parse_with(text, options)
    };
    let tree = read(Templates::Never);
    if let Some(problem) = tree.problems().first()
        && has_action(text)
    {
        let template = read(Templates::Always);
        if template.problems().first() != Some(problem) {
            return Ok(Report {
                findings: Vec::new(),
                template: problem.place,
            });
        }
    }
    let exceptions = Exceptions::read(&tree)?;
    let mut findings = check(&tree);
    findings.retain(|finding| !is_ignored(finding) && !exceptions.allows(finding));
    Ok(Report {
        findings,
        template: None,
    })
}

/// True if there is an action of a template. `${{ }}` in the workflows of GitHub is none, it is normal YAML.
fn has_action(text: &str) -> bool {
    ["{{", "{%"].iter().any(|mark| {
        text.match_indices(mark)
            .any(|(at, _)| !text.get(..at).unwrap_or_default().ends_with('$'))
    })
}

fn unreadable(problem: &Problem) -> Finding {
    let start = Place {
        offset: 0,
        line: 1,
        column: 1,
    };
    let place = problem.place.unwrap_or(start);
    Finding {
        rule: Rule::Syntax,
        place,
        end: place,
        message: "The file is not UTF-8 text, so it cannot be read.".into(),
        fix: "Save the file as UTF-8.".into(),
    }
}

/// All traps in a text, in the order of the text and without any exceptions.
///
/// In a template, values with an action in them are left out, and so are keys that are there twice, because they are
/// often the two sides of an if.
pub fn check(tree: &Tree) -> Vec<Finding> {
    let mut linter = Linter {
        tree,
        lines: Lines::new(tree.text()),
        traps: Vec::new(),
        scalars: Vec::new(),
        sure_end: tree.text().len(),
    };
    linter.check_syntax();
    for root in tree.documents().iter().filter_map(|document| document.root) {
        linter.check_document(root);
    }
    linter.check_aliases();
    linter.check_hidden();
    linter.findings()
}

/// A finding whose line is not worked out yet.
struct Trap {
    rule: Rule,
    span: Span,
    message: String,
    fix: String,
}

/// A map or a list around the nodes that are visited.
struct Open<'tree> {
    /// The closest key above it.
    above: Cow<'tree, str>,
    is_map: bool,
    /// The plain key `on` is right here.
    is_workflow: bool,
    /// The last key, as long as its value has not come.
    key: Option<Cow<'tree, str>>,
    /// The type and the text of each key with its place.
    seen: HashMap<(Cow<'static, str>, Cow<'tree, str>), u32>,
}

/// A single value, to find out where a character belongs to.
struct Scalar {
    span: Span,
    is_key: bool,
}

struct Linter<'tree, 'text> {
    tree: &'tree Tree<'text>,
    lines: Lines,
    traps: Vec<Trap>,
    scalars: Vec<Scalar>,
    /// What is read behind this place may be wrong, because of a mistake there.
    sure_end: usize,
}

impl<'tree> Linter<'tree, '_> {
    fn add(&mut self, rule: Rule, span: Span, message: impl Into<String>, fix: impl Into<String>) {
        self.traps.push(Trap {
            rule,
            span,
            message: message.into(),
            fix: fix.into(),
        });
    }

    fn check_syntax(&mut self) {
        let tree = self.tree;
        let mut last_code = "";
        for problem in tree.problems() {
            let at = problem.place.map_or(0, |place| place.offset);
            self.sure_end = self.sure_end.min(line_start(tree.text(), at));
            // the same mistake again is mostly only a consequence of the first one
            if std::mem::replace(&mut last_code, problem.code) == problem.code {
                continue;
            }
            let rest = tree.text().get(at..).unwrap_or_default();
            let character = rest
                .chars()
                .next()
                .filter(|character| !matches!(character, '\n' | '\r'));
            let span = Span::new(at, at + character.map_or(0, char::len_utf8));
            match character {
                Some(character) if problem.code == "control-character" => self.add(
                    Rule::InvisibleCharacter,
                    span,
                    format!(
                        "The control character U+{:04X} is not allowed in YAML, so the file cannot be read.",
                        u32::from(character)
                    ),
                    "Delete it.",
                ),
                _ => {
                    let hint = if problem.hint.is_empty() {
                        "check this line and the one above it"
                    } else {
                        &problem.hint
                    };
                    let message = format!("This is not valid YAML: {}.", problem.message);
                    self.add(Rule::Syntax, span, message, sentence(hint));
                }
            }
        }
    }

    fn check_document(&mut self, root: NodeId) {
        let tree = self.tree;
        let has_jobs = |map| {
            tree.entries(map)
                .any(|(key, _)| tree.node(key).kind == Kind::Scalar && tree.value(key) == "jobs")
        };
        let mut open: Vec<Open<'tree>> = Vec::new();
        for visit in tree.walk(root) {
            let id = match visit {
                Visit::Enter(id) => id,
                Visit::Leave(_) => {
                    open.pop();
                    continue;
                }
            };
            let (above, is_key, is_allowed) = match open.last_mut() {
                None => (Cow::Borrowed(""), false, false),
                Some(list) if !list.is_map => (list.above.clone(), false, false),
                Some(map) => match map.key.take() {
                    Some(key) => (key, false, false),
                    None => {
                        let key = map.key.insert(tree.value(id));
                        (map.above.clone(), true, map.is_workflow && key == "on")
                    }
                },
            };
            let node = tree.node(id);
            let is_sure = node.span.end as usize <= self.sure_end;
            if node.kind == Kind::Scalar && is_sure {
                let start = match node.style {
                    Style::Literal | Style::Folded => node.text_start,
                    _ => node.span.start,
                };
                let span = Span { start, ..node.span };
                self.scalars.push(Scalar { span, is_key });
                if !is_allowed && !node.has_action {
                    self.check_plain(id, &above, is_key);
                }
            }
            if is_key && is_sure && !tree.is_template() {
                self.check_twice(id, open.last_mut());
            }
            if node.is_collection() {
                open.push(Open {
                    above,
                    is_map: node.kind == Kind::Map,
                    is_workflow: id == root && has_jobs(id),
                    key: None,
                    seen: HashMap::new(),
                });
            }
        }
    }

    fn check_plain(&mut self, id: NodeId, above: &str, is_key: bool) {
        let tree = self.tree;
        let node = tree.node(id);
        if node.style == Style::Empty && node.tag.is_none() && !is_key {
            self.check_color(node.span.end as usize);
        } else if node.is_plain() {
            let reading = tree.reading(id);
            if reading.needs_quotes()
                && let Some((rule, message, fix)) = plain::check(&tree.value(id), &reading, above, is_key)
            {
                self.add(rule, node.span, message, fix);
            }
        }
    }

    /// Looks at the comment behind an empty value.
    fn check_color(&mut self, at: usize) {
        let rest = self.tree.text().get(at..).unwrap_or_default();
        let line = rest.split(['\n', '\r']).next().unwrap_or_default();
        let comment = line.trim_start_matches([' ', '\t']);
        let color = comment.trim_end();
        let digits = color.strip_prefix('#').unwrap_or_default();
        let is_color = matches!(digits.len(), 3 | 4 | 6 | 8) && digits.bytes().all(|byte| byte.is_ascii_hexdigit());
        if is_color && comment.len() < line.len() {
            let start = at + line.len() - comment.len();
            self.add(
                Rule::LostColor,
                Span::new(start, start + color.len()),
                format!("The # starts a comment, so this value is empty and {color} is lost."),
                format!("Write \"{color}\" in quotes."),
            );
        }
    }

    fn check_twice(&mut self, key: NodeId, map: Option<&mut Open<'tree>>) {
        let tree = self.tree;
        let Ok(target) = tree.resolve(key) else { return };
        if tree.node(target).kind != Kind::Scalar || tree.is_merge_key(target) {
            return;
        }
        let Some(map) = map else { return };
        let tag = tree.tag(target);
        let text = if tag.ends_with(":null") {
            Cow::Borrowed("")
        } else {
            tree.value(target)
        };
        let span = tree.node(key).span;
        let shown = shorten(&text);
        match map.seen.get(&(tag.clone(), text.clone())) {
            None => {
                map.seen.insert((tag, text), span.start);
            }
            Some(first) => {
                let line = self.lines.line(*first as usize);
                let message = format!(
                    "The key {shown} is already in line {line}, so one of the two values is lost or the file is refused."
                );
                self.add(Rule::DuplicateKey, span, message, "Remove one of them or rename it.");
            }
        }
    }

    fn check_aliases(&mut self) {
        for alias in self.tree.anchors().unknown() {
            let span = self.tree.node(*alias).span;
            if span.end as usize > self.sure_end {
                continue;
            }
            let name = shorten(self.tree.alias(*alias));
            self.add(
                Rule::UnknownAlias,
                span,
                format!("There is no anchor &{name} above *{name} in this document, so the file cannot be read."),
                format!("Put &{name} in front of the value to repeat, or write '*{name}' in quotes if it is a text."),
            );
        }
    }

    /// Sorts the traps and works out their lines in one pass, because a line can be very long.
    fn findings(mut self) -> Vec<Finding> {
        let mut traps = std::mem::take(&mut self.traps);
        traps.sort_by_key(|trap| trap.span.start);
        let text = self.tree.text();
        let mut place = self.lines.place(text, 0);
        traps
            .into_iter()
            .map(|trap| {
                place = self.follow(place, trap.span.start as usize);
                Finding {
                    rule: trap.rule,
                    place,
                    end: self.follow(place, trap.span.end as usize),
                    message: trap.message,
                    fix: trap.fix,
                }
            })
            .collect()
    }

    /// A later place, without going back to the start of the line.
    fn follow(&self, from: Place, at: usize) -> Place {
        let line = self.lines.line(at);
        if line != from.line {
            return self.lines.place(self.tree.text(), at);
        }
        let between = self.tree.text().get(from.offset..at).unwrap_or_default();
        let mark = usize::from(from.offset == 0 && between.starts_with(crate::text::BYTE_ORDER_MARK));
        Place {
            offset: at,
            line,
            column: from.column + between.chars().count() - mark,
        }
    }
}

/// A hint as a sentence.
fn sentence(text: &str) -> String {
    let mut characters = text.chars();
    let first = characters.next().into_iter().flat_map(char::to_uppercase);
    first.chain(characters).chain(['.']).collect()
}

fn shorten(text: &str) -> Cow<'_, str> {
    const LONGEST: usize = 40;
    match text.char_indices().nth(LONGEST) {
        Some((end, _)) => Cow::Owned(format!("{}…", text.get(..end).unwrap_or_default())),
        None => Cow::Borrowed(text),
    }
}
