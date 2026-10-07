//! Finds values that programs read differently than people, and other traps.

mod exceptions;
mod format;
mod hidden;
mod layout;
mod likely;
mod line_hash;
mod names;
mod notes;
mod plain;
mod values;

pub use format::{Checked, Format, github_notices, likely_text, notes_about, value_text};
pub(crate) use plain::{check as trap_in_word, show_float};

use crate::anchors::MergeKey;
use crate::double_keys::DoubleKey;
use crate::language::Language;
use crate::lines::{lines, slice};
use crate::parser::template::has_marks;
use crate::parser::{Json, Options, Templates, has_action, is_space, parse_as, parse_json, parse_with};
use crate::path::Path;
use crate::problem::{Note, Problem, Result};
use crate::reader::{Meaning, read};
use crate::second_opinion;
use crate::settings::{Settings, parse_settings};
use crate::suggest::closest;
use crate::template::{first_ruby_action, is_go_action, shown_action};
use crate::text::{Lines, Place, Span, decode, excerpt, is_like_key, line_start};
use crate::tree::{Kind, NodeId, Style, Syntax, Tree, Visit};
use exceptions::Exceptions;
pub use exceptions::behind_mark;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::str::FromStr;

/// What the output [`Format`]s need to know about a rule.
pub trait AnyRule: Copy + PartialEq + fmt::Display + 'static {
    /// All rules of this kind.
    const RULES: &'static [Self];

    /// Keeps the findings on GitHub apart from the ones with other rules.
    const CATEGORY: Option<&'static str> = None;

    /// The stable name.
    fn name(self) -> &'static str;

    /// What the rule finds, in a few words.
    fn summary(self) -> &'static str;

    /// What happens and what helps.
    fn explanation(self) -> &'static str;

    /// True if programs cannot read the file because of it.
    fn is_error(self) -> bool;

    /// True for a finding in the text of an item, where no comment can be.
    fn is_in_a_text(self) -> bool {
        false
    }
}

impl AnyRule for Rule {
    const RULES: &'static [Rule] = &Rule::ALL;

    fn name(self) -> &'static str {
        self.name()
    }

    fn summary(self) -> &'static str {
        self.summary()
    }

    fn explanation(self) -> &'static str {
        self.explanation()
    }

    fn is_error(self) -> bool {
        self.is_error()
    }

    fn is_in_a_text(self) -> bool {
        self == Rule::ListInText
    }
}

/// A lint rule.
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
    /// `12345678901234567890` is too large for some programs.
    RoundedNumber,
    /// `color: #fff` has no value.
    LostColor,
    /// A map has the same key twice.
    DuplicateKey,
    /// `*name` without `&name` before it.
    UnknownAlias,
    /// An unquoted `{{ name }}` is a map in a map.
    TemplateBraces,
    /// A deeper `- b` below `- a` is a part of the text.
    ListInText,
    /// An invisible character.
    InvisibleCharacter,
    /// JSON has a comma behind the last entry.
    ExtraComma,
    /// A comment in a file such as `package.json`.
    CommentInJson,
    /// This is not valid YAML, JSON or TOML.
    Syntax,
}

impl Rule {
    /// All rules.
    pub const ALL: [Rule; 15] = [
        Rule::BooleanWord,
        Rule::LostZero,
        Rule::LeadingZero,
        Rule::Base60,
        Rule::NumberOrText,
        Rule::RoundedNumber,
        Rule::LostColor,
        Rule::DuplicateKey,
        Rule::UnknownAlias,
        Rule::TemplateBraces,
        Rule::ListInText,
        Rule::InvisibleCharacter,
        Rule::ExtraComma,
        Rule::CommentInJson,
        Rule::Syntax,
    ];

    /// The stable name used in exceptions.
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
            Rule::TemplateBraces => "template-braces",
            Rule::ListInText => "list-in-text",
            Rule::InvisibleCharacter => "invisible-character",
            Rule::ExtraComma => "extra-comma",
            Rule::CommentInJson => "comment-in-json",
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
            Rule::TemplateBraces => "{{ }} without quotes",
            Rule::ListInText => "A list item that is read as a part of the text above it",
            Rule::InvisibleCharacter => "An invisible character",
            Rule::ExtraComma => "A comma behind the last entry in JSON",
            Rule::CommentInJson => "A comment in a file such as package.json",
            Rule::Syntax => "This is not valid YAML, JSON or TOML",
        }
    }

    /// What happens and what helps.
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
                 them, or write two << as one with a list, such as <<: [*a, *b]."
            }
            Rule::UnknownAlias => {
                "A * at the start of a value points to an anchor (&) further up in the same document. Without the anchor \
                 the file cannot be read."
            }
            Rule::TemplateBraces => {
                "YAML reads {{ name }} without quotes as a map whose key is a map. Ansible and other programs with PyYAML \
                 cannot read the file then. Write it in quotes."
            }
            Rule::ListInText => {
                "A line that is deeper than the dash of an item goes on with the text of this item, also if it starts \
                 with a dash. So several items become one text. Give all dashes of a list the same column."
            }
            Rule::InvisibleCharacter => {
                "Such a character is often copied from a web page or a chat. It makes a text different from what people \
                 see. Delete it."
            }
            Rule::ExtraComma => {
                "JSON has no comma behind the last entry of a map or a list. Only programs that also allow comments in \
                 JSON read the file then. Remove the comma."
            }
            Rule::CommentInJson => {
                "npm and Composer refuse to read package.json, package-lock.json and composer.json if there is a comment \
                 in them. Remove it."
            }
            Rule::Syntax => "No program can read this file before the mistake is repaired.",
        }
    }

    /// True if programs cannot read the file because of it.
    pub fn is_error(self) -> bool {
        matches!(self, Rule::Syntax | Rule::UnknownAlias)
    }
}

/// Without the findings that a comment such as `# confq: ignore boolean-word` allows. Also returns a problem for each comment with
/// a wrong rule name.
pub fn without_exceptions<Rule: AnyRule>(
    tree: &Tree,
    mut findings: Vec<Finding<Rule>>,
) -> (Vec<Finding<Rule>>, Vec<Problem>) {
    let exceptions = Exceptions::read(tree);
    findings.retain(|finding| !exceptions.allows(tree, finding));
    (findings, exceptions.wrong_names)
}

/// The rule with this name, otherwise an error with all names.
pub(crate) fn rule_named<Rule: AnyRule>(text: &str) -> Result<Rule> {
    let mut rules = Rule::RULES.iter().copied();
    rules.find(|rule| rule.to_string() == text).ok_or_else(|| {
        let names: Vec<String> = Rule::RULES.iter().map(ToString::to_string).collect();
        let message = format!("there is no rule {}, the rules are {}", excerpt(text), names.join(", "));
        let hint = closest(text, names.iter().map(String::as_str)).map(|name| format!("did you mean {name}"));
        Problem::new("no-such-rule", message, hint.unwrap_or_default())
    })
}

impl fmt::Display for Rule {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

impl FromStr for Rule {
    type Err = Problem;

    fn from_str(text: &str) -> Result<Rule> {
        rule_named(text)
    }
}

/// What was meant by a key or a value with a typing mistake.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Meant {
    /// The right name.
    pub name: String,
    /// The whole key or value with it, such as `data:/var/lib` for the volume `data`.
    pub text: String,
}

/// A key that a map has to have.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct MissingKey {
    /// Its name.
    pub name: String,
    /// The only value that the schema allows, or its default.
    pub value: Option<String>,
    /// True if this value is a text, and not a number or a switch.
    pub is_text: bool,
    /// True if the value is only the default, and others are allowed too.
    pub is_default: bool,
}

/// What repairs a finding.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Cure {
    /// Another name, because this one is probably a typing mistake.
    Name(Meant),
    /// Quotes around the value.
    Quotes,
    /// These keys are missing in the map.
    Keys(Vec<MissingKey>),
    /// The key belongs to a map around this one, where it has this path.
    Around(Path),
    /// The entries below an empty value belong into it.
    Inside,
}

/// One finding.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Finding<AnyRule = Rule> {
    /// The rule.
    pub rule: AnyRule,
    /// The start.
    pub place: Place,
    /// The end.
    pub end: Place,
    /// One sentence on what happens.
    pub message: String,
    /// One sentence on what to do.
    pub fix: String,
    /// What repairs it, if only one thing does.
    pub cure: Option<Cure>,
    /// The line hash of GitHub code scanning, set by [`Format::mark_lines`].
    pub line_hash: String,
    /// The [`line_key`](crate::gitlab::line_key) of the line, set by [`Format::mark_lines`].
    pub line_key: u64,
}

impl<AnyRule> Finding<AnyRule> {
    /// The right name for a typing mistake.
    pub fn meant(&self) -> Option<&Meant> {
        match &self.cure {
            Some(Cure::Name(meant)) => Some(meant),
            _ => None,
        }
    }
}

/// The result for one file.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Report {
    /// In source order.
    pub findings: Vec<Finding>,
    /// Set if the file is a template that only becomes YAML when it runs. Then there are no findings.
    pub template: Option<Place>,
    /// The first line of a template that is probably a mistake. Only the running template can tell.
    pub likely: Option<Finding>,
    /// Where a template cannot be read any more, so its values are not checked. Not set beside `likely`.
    pub unread: Option<Place>,
    /// Values in a template that programs read differently. The texts are the ones of the rule and show no value.
    pub values: Vec<Finding>,
    /// What is allowed, but probably a mistake or a problem for other programs. No rule belongs to it.
    pub notes: Vec<Note>,
    /// Comments such as `# confq: ignore nonsense`, only set by [`lint_all`]. In a template, they are notes.
    pub wrong_comments: Vec<Problem>,
}

/// Checks a YAML file, without `ignored` rules and those disabled by comments. Only a wrong rule name is an error.
pub fn lint(content: &[u8], ignored: &[Rule]) -> Result<Report> {
    lint_as(content, Json::Never, ignored)
}

/// Like [`lint`], for a file that can be JSON.
pub fn lint_as(content: &[u8], json: Json, ignored: &[Rule]) -> Result<Report> {
    without_wrong_comments(lint_all(content, json, ignored))
}

fn without_wrong_comments(mut report: Report) -> Result<Report> {
    if report.wrong_comments.is_empty() {
        return Ok(report);
    }
    Err(report.wrong_comments.swap_remove(0))
}

/// The same with the findings of a file in which a comment has a wrong rule name.
pub fn lint_all(content: &[u8], json: Json, ignored: &[Rule]) -> Report {
    let is_ignored = |finding: &Finding| ignored.contains(&finding.rule);
    let text = match decode(content) {
        Ok(text) => text,
        Err(problem) => {
            let mut findings = vec![unreadable(&problem)];
            findings.retain(|finding| !is_ignored(finding));
            return Report {
                findings,
                ..Report::default()
            };
        }
    };
    // a template of JSON is a template and no broken JSON
    let is_template = json != Json::Never && has_marks(text) && {
        let tree = parse_as(text, json);
        tree.is_template() || !tree.is_json_lines() && !tree.problems().is_empty() && has_action(text)
    };
    let json = if is_template { Json::Never } else { json };
    let read = |templates| {
        let options = Options {
            templates,
            json,
            ..Options::default()
        };
        parse_with(text, options)
    };
    let mut tree = read(Templates::Never);
    let wanted = match json {
        Json::Expected | Json::Plain | Json::WithComments => Some(Syntax::Json),
        Json::Lines => Some(Syntax::JsonLines),
        Json::Json5 => Some(Syntax::Json5),
        Json::Never | Json::IfClear => None,
    };
    if let Some(wanted) = wanted
        && tree.syntax != wanted
        && tree.problems().is_empty()
        && only_for_a_template(&tree).is_none()
        && !tree
            .roots()
            .flat_map(|root| tree.below(root))
            .any(|id| tree.bare_action(id).is_some())
    {
        let options = Options {
            json,
            ..Options::default()
        };
        // it can be read as YAML, but not by a program that wants JSON
        tree = parse_json(text, wanted, options);
        if wanted == Syntax::JsonLines {
            // the lines of a single value are all wrong for the same reason
            tree.problems.truncate(1);
        }
    }
    if let Some(problem) = tree.problems().first()
        && has_marks(text)
        && !tree.is_json()
    {
        let template = read(Templates::Always);
        let other = template.problems().first();
        if !other.is_some_and(|other| is_wrong_in_any_case(text, problem, other)) {
            // git leaves this mark, and no template needs it
            let mark = template
                .problems()
                .iter()
                .find(|problem| problem.code == "merge-conflict");
            let place = mark.and_then(|mark| mark.place);
            let mut findings = if place.is_some() { check(&template) } else { Vec::new() };
            findings.retain(|finding| Some(finding.place) == place && !is_ignored(finding));
            if findings.is_empty() {
                return only_notes(&template, problem.place, ignored);
            }
            return Report {
                findings,
                ..Report::default()
            };
        }
    }
    if let Some(place) = only_for_a_template(&tree) {
        return only_notes(&read(Templates::Always), Some(place), ignored);
    }
    let exceptions = Exceptions::read(&tree);
    let (mut findings, notes) = match tree.looks_like() {
        Some(words) => (vec![foreign(words)], Vec::new()),
        None => (check(&tree), notes::notes(&tree)),
    };
    findings.retain(|finding| !is_ignored(finding) && !exceptions.allows(&tree, finding));
    Report {
        findings,
        notes,
        // the mistake comes first
        wrong_comments: exceptions
            .wrong_names
            .into_iter()
            .filter(|_| tree.problems().is_empty())
            .collect(),
        ..Report::default()
    }
}

/// The language in a message.
fn language(tree: &Tree) -> &'static str {
    if let Some(dialect) = tree.dialect() {
        dialect.name()
    } else if tree.is_json() {
        "JSON"
    } else {
        "YAML"
    }
}

/// Like [`lint`] for a file of this language. Only a few traps of YAML are left in TOML and HCL, and none in `.env` and INI.
pub fn lint_in(content: &[u8], language: Language, ignored: &[Rule]) -> Result<Report> {
    without_wrong_comments(lint_all_in(content, language, ignored))
}

/// Like [`lint_all`] for a file of this language.
pub fn lint_all_in(content: &[u8], language: Language, ignored: &[Rule]) -> Report {
    let text = decode(content);
    if let Language::Settings(settings) = language
        && text.as_ref().map_or(true, |text| settings.can_read(text))
    {
        return lint_settings(content, settings, ignored);
    }
    let is_other = matches!(language, Language::Toml | Language::Hcl(_));
    let tree = is_other.then(|| language.parse(text.as_deref().unwrap_or_default()));
    let Some(tree) = tree.filter(|tree| tree.dialect().is_some()) else {
        return lint_all(content, language.json(), ignored);
    };
    let mut report = Report::default();
    match &text {
        Ok(_) => {
            let exceptions = Exceptions::read(&tree);
            report.findings = check(&tree);
            report.findings.retain(|finding| !exceptions.allows(&tree, finding));
            if tree.problems().is_empty() {
                report.wrong_comments = exceptions.wrong_names;
            }
        }
        Err(problem) => report.findings.push(unreadable(problem)),
    }
    report.findings.retain(|finding| !ignored.contains(&finding.rule));
    report
}

/// The text of a file for [`Format::mark_lines`]. In `.env` and INI, it has only the names, because a password could be guessed
/// from the hash of its line.
pub fn text_to_mark<'text>(text: &'text str, language: Language) -> Cow<'text, str> {
    let tree = matches!(language, Language::Settings(_)).then(|| language.parse(text));
    tree.filter(Tree::is_settings)
        .map_or(Cow::Borrowed(text), |tree| Cow::Owned(names::only_names(&tree)))
}

/// Only lines that no program can use and names that are there twice are findings.
fn lint_settings(content: &[u8], settings: Settings, ignored: &[Rule]) -> Report {
    let mut report = Report::default();
    match decode(content) {
        Ok(text) => {
            let tree = parse_settings(text, settings);
            let exceptions = Exceptions::read(&tree);
            report.findings = names::check(&tree);
            report.findings.retain(|finding| !exceptions.allows(&tree, finding));
            report.findings.retain(|finding| !ignored.contains(&finding.rule));
            if tree.problems().is_empty() {
                report.wrong_comments = exceptions.wrong_names;
            }
        }
        Err(problem) if !ignored.contains(&Rule::Syntax) => report.findings.push(unreadable(&problem)),
        Err(_) => {}
    }
    report
}

/// For a template. A wrong rule name in a comment only gets a note, because in version 1.0 nobody read it.
fn only_notes(template: &Tree, place: Option<Place>, ignored: &[Rule]) -> Report {
    let exceptions = Exceptions::read(template);
    let is_wanted = |finding: &Finding| !ignored.contains(&finding.rule) && !exceptions.allows(template, finding);
    let mut values = values::values(template);
    values.retain(is_wanted);
    let likely = likely::mistake(template).filter(is_wanted);
    let problem = template.problems().first().filter(|_| likely.is_none());
    Report {
        template: place,
        likely,
        unread: problem.and_then(|problem| problem.place),
        values,
        notes: exceptions.wrong_names.into_iter().map(note_about_rule).collect(),
        ..Report::default()
    }
}

fn note_about_rule(problem: Problem) -> Note {
    let hint = if problem.hint.is_empty() {
        String::new()
    } else {
        format!(", {}", problem.hint)
    };
    let note = Note::new(format!("{}{hint}", problem.message));
    problem.place.map_or(note.clone(), |place| note.at(place))
}

/// True if the line is wrong in both readings, no action is in it, and none above joins it to its line with `-}}`.
fn is_wrong_in_any_case(text: &str, problem: &Problem, in_template: &Problem) -> bool {
    let (Some(place), Some(other)) = (problem.place, in_template.place) else {
        return problem == in_template;
    };
    let start = line_start(text, place.offset);
    let (before, rest) = text.split_at_checked(start).unwrap_or_default();
    let has_action = rest.lines().next().is_some_and(has_marks);
    let is_joined = ["-}}", "-%}"].iter().any(|end| before.trim_end().ends_with(end));
    (problem == in_template || place.line == other.line && !has_action) && !is_joined
}

/// The first Helm action in place of a value, or the first mistake in a file with `<% %>`.
fn only_for_a_template(tree: &Tree) -> Option<Place> {
    if let Some(problem) = tree.problems().first() {
        return problem.place.filter(|_| first_ruby_action(tree.text()).is_some());
    }
    if !has_marks(tree.text()) {
        return None;
    }
    let roots = tree.roots();
    let mut actions = roots.flat_map(|root| tree.below(root));
    let action = actions.find(|id| tree.bare_action(*id).is_some_and(is_go_action))?;
    Some(tree.place_of(action))
}

const START: Place = Place {
    offset: 0,
    line: 1,
    column: 1,
};

fn unreadable(problem: &Problem) -> Finding {
    let message = "The file is not UTF-8 text, so it cannot be read.";
    about_the_file(problem.place.unwrap_or(START), message, "Save the file as UTF-8.")
}

/// For text that was never YAML, where any other advice would be wrong.
fn foreign(words: &str) -> Finding {
    let message = format!("This is not YAML, it looks like {words}.");
    about_the_file(START, message, "Check the name of the file, or leave it out.")
}

fn about_the_file(place: Place, message: impl Into<String>, fix: &str) -> Finding {
    Finding {
        rule: Rule::Syntax,
        place,
        end: place,
        message: message.into(),
        fix: fix.into(),
        cure: None,
        line_hash: String::new(),
        line_key: 0,
    }
}

/// Finds all traps and ignores exceptions. Values with template actions are skipped.
pub fn check(tree: &Tree) -> Vec<Finding> {
    let mut linter = Linter {
        tree,
        lines: Lines::new(tree.text()),
        traps: Vec::new(),
        scalars: Vec::new(),
        amounts: HashMap::new(),
        sure_end: tree.text().len(),
    };
    linter.check_syntax();
    for root in tree.roots() {
        linter.check_document(root);
    }
    // the parts of a table can be anywhere
    linter.scalars.sort_by_key(|scalar| scalar.span.start);
    linter.check_double_keys();
    linter.check_with_second_parser();
    linter.check_merge_keys();
    linter.check_aliases();
    linter.check_hidden();
    linter.check_last_commas();
    linter.check_comments_in_json();
    linter.findings()
}

struct Trap {
    rule: Rule,
    span: Span,
    message: String,
    fix: String,
    needs_quotes: bool,
}

struct Open<'tree> {
    id: NodeId,
    /// The closest key above.
    above: Cow<'tree, str>,
    is_map: bool,
    /// The unquoted key `on` is correct here.
    is_workflow: bool,
    /// The last key while it waits for its value.
    key: Option<Cow<'tree, str>>,
}

struct Scalar {
    span: Span,
    is_key: bool,
}

struct Linter<'tree, 'text> {
    tree: &'tree Tree<'text>,
    lines: Lines,
    traps: Vec<Trap>,
    scalars: Vec<Scalar>,
    /// For each list the keys of its items with a number that cannot be a version. The empty key is the item itself.
    amounts: HashMap<NodeId, HashSet<Cow<'tree, str>>>,
    /// Findings after this place could be caused by a mistake there.
    sure_end: usize,
}

impl<'tree> Linter<'tree, '_> {
    fn add(&mut self, rule: Rule, span: Span, message: impl Into<String>, fix: impl Into<String>) {
        self.traps.push(Trap {
            rule,
            span,
            message: message.into(),
            fix: fix.into(),
            needs_quotes: false,
        });
    }

    /// For the last finding.
    fn mark_quotes(&mut self, needs_quotes: bool) {
        if let Some(trap) = self.traps.last_mut() {
            trap.needs_quotes = needs_quotes;
        }
    }

    fn check_syntax(&mut self) {
        let tree = self.tree;
        let mut last_code = "";
        // the check for hidden characters has a better message
        let is_hidden = |problem: &&Problem| problem.code == "byte-order-mark";
        for problem in tree.problems().iter().filter(|problem| !is_hidden(problem)) {
            let at = problem.place.map_or(0, |place| place.offset);
            self.sure_end = self.sure_end.min(line_start(tree.text(), at));
            // a repeated mistake is mostly a consequence of the first one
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
                        "The control character U+{:04X} is not allowed in {}, so the file cannot be read.",
                        u32::from(character),
                        language(tree)
                    ),
                    "Delete it.",
                ),
                _ => {
                    let hint = if problem.hint.is_empty() {
                        "check this line and the one above it"
                    } else {
                        &problem.hint
                    };
                    let is_double = tree.dialect().is_some() && problem.code == "double-key";
                    let rule = if is_double { Rule::DuplicateKey } else { Rule::Syntax };
                    let what = match tree.json() {
                        Json::Json5 if tree.is_json() => "This JSON5 cannot be read".to_string(),
                        _ => format!("This is not valid {}", language(tree)),
                    };
                    let message = format!("{what}: {}.", problem.message);
                    self.add(rule, span, message, sentence(hint));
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
        let mut walk = tree.walk(root);
        while let Some(visit) = walk.next() {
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
            if let Some(action) = tree.bare_action(id).filter(|_| is_sure) {
                let shown = shown_action(action);
                let shown = shorten(&shown);
                let quote = if shown.contains('"') { '\'' } else { '"' };
                let message = format!("{shown} without quotes is a map in a map, and many programs refuse the file.");
                self.add(
                    Rule::TemplateBraces,
                    node.span,
                    message,
                    format!("Write {quote}{shown}{quote} in quotes."),
                );
                self.mark_quotes(!is_key);
                walk.leave_out(id);
                continue;
            }
            if node.kind == Kind::Scalar && is_sure {
                let start = match node.style {
                    Style::Literal | Style::Folded => node.text_start,
                    _ => node.span.start,
                };
                let span = Span { start, ..node.span };
                self.scalars.push(Scalar { span, is_key });
                let list = match open.as_slice() {
                    [.., list] if !list.is_map => Some((list.id, "")),
                    [.., list, _] if !list.is_map && !is_key => Some((list.id, &*above)),
                    _ => None,
                };
                if !is_allowed {
                    self.check_plain(id, &above, is_key, list);
                }
                if open.last().is_some_and(|list| !list.is_map) {
                    self.check_dashes(id);
                }
            }
            if node.is_collection() {
                open.push(Open {
                    id,
                    above,
                    is_map: node.kind == Kind::Map,
                    is_workflow: id == root && has_jobs(id),
                    key: None,
                });
            }
        }
    }

    fn check_plain(&mut self, id: NodeId, above: &str, is_key: bool, list: Option<(NodeId, &str)>) {
        let tree = self.tree;
        let node = tree.node(id);
        if node.style == Style::Empty && node.tag.is_none() && !is_key {
            self.check_color(node.span.end as usize);
        } else if node.is_plain() {
            let is_other = tree.dialect().is_some();
            let reading = if is_other {
                read(&tree.value(id))
            } else {
                tree.reading(id)
            };
            // only programs with YAML read these words in two ways
            let is_infinite = matches!(reading.yaml12, Meaning::Float(number) if number.is_infinite());
            let is_only_for_yaml = |rule: Rule| match rule {
                Rule::LostZero | Rule::RoundedNumber => false,
                Rule::BooleanWord | Rule::Base60 => tree.is_json() || is_other,
                Rule::NumberOrText => tree.is_json() && !is_infinite || is_other,
                _ => is_other,
            };
            if reading.needs_quotes()
                && (!is_key || !is_other)
                && let Some((rule, message, fix)) = plain::check(&tree.value(id), &reading, above, is_key)
                && !is_only_for_yaml(rule)
                && !(rule == Rule::LostZero && list.is_some_and(|(list, key)| self.has_amounts(list, key)))
            {
                self.add(rule, node.span, message, fix);
                self.mark_quotes(!is_key && plain::has_only_quotes(rule, &reading));
            }
        }
    }

    /// True if the list has a number such as 150.50 that cannot be a version, or 857.22 at the same key.
    fn has_amounts(&mut self, list: NodeId, key: &str) -> bool {
        let tree = self.tree;
        let is_amount = |id: NodeId| plain::is_amount(&tree.value(id));
        let found = self.amounts.entry(list).or_insert_with(|| {
            let mut found = HashSet::new();
            for item in tree.children(list) {
                if is_amount(item) {
                    found.insert(Cow::Borrowed(""));
                }
                let entries = tree.entries(item);
                let amounts = entries.filter(|(_, value)| is_amount(*value) && !tree.value(*value).ends_with('0'));
                found.extend(amounts.map(|(key, _)| tree.value(key)));
            }
            found
        });
        found.contains(key) && !plain::is_about_versions(key)
    }

    /// An item of a list goes on with a line such as `- b`. Behind a key, it can be a formula.
    fn check_dashes(&mut self, id: NodeId) {
        let text = self.tree.text();
        let node = self.tree.node(id);
        let is_in_brackets = |list| self.tree.node(list).style == Style::Flow;
        if node.style != Style::Plain || self.tree.parent(id).is_some_and(is_in_brackets) {
            return;
        }
        let first = node.span.start as usize;
        let mut at = first;
        for line in lines(slice(text, first, node.span.end as usize)) {
            let content = line.trim_start_matches([' ', '\t']);
            let start = at + line.len() - content.len();
            let is_dash = content.starts_with('-') && is_space(text.as_bytes().get(start + 1).copied());
            if at > first && is_dash {
                let above = self.lines.line(first);
                self.add(
                    Rule::ListInText,
                    Span::new(start, start + 1),
                    format!(
                        "This is no new item, it is a part of the text on line {above}, because its dash is deeper than \
                         the one above."
                    ),
                    "Put the dash in the column of the one above, or write the text in quotes.",
                );
                return;
            }
            at += line.len();
        }
    }

    /// A comment such as `#fff` after an empty value.
    fn check_color(&mut self, at: usize) {
        let rest = self.tree.text().get(at..).unwrap_or_default();
        let line = rest.split(['\n', '\r']).next().unwrap_or_default();
        let comment = line.trim_start_matches([' ', '\t']);
        let color = comment.trim_end();
        let digits = color.strip_prefix('#').unwrap_or_default();
        let is_color = matches!(digits.len(), 3 | 4 | 6 | 8) && digits.bytes().all(|byte| byte.is_ascii_hexdigit());
        if is_color {
            let start = at + line.len() - comment.len();
            self.add(
                Rule::LostColor,
                Span::new(start, start + color.len()),
                "The # starts a comment, so this value is empty and the color is lost.",
                "Write the color in quotes, together with its #.",
            );
        }
    }

    fn check_double_keys(&mut self) {
        let tree = self.tree;
        if tree.is_template() {
            return;
        }
        for DoubleKey { first, second } in tree.double_keys() {
            let span = tree.node(second).span;
            if span.end as usize > self.sure_end {
                continue;
            }
            let key = tree.resolve(second).map(|key| tree.value(key)).unwrap_or_default();
            let line = self.lines.line(tree.node(first).span.start as usize);
            let message = format!(
                "The key {} is already on line {line}, so one of the two values is lost or the file is refused.",
                shorten(&key)
            );
            self.add(Rule::DuplicateKey, span, message, "Remove one of them or rename it.");
        }
    }

    fn check_with_second_parser(&mut self) {
        // it also refuses a key that is there twice, which has a better message
        if self.traps.iter().any(|trap| trap.rule == Rule::DuplicateKey) {
            return;
        }
        let Some(problem) = second_opinion::mistake(self.tree) else {
            return;
        };
        let at = problem.place.map_or(0, |place| place.offset);
        let (rule, message) = match problem.code {
            "double-key" => (Rule::DuplicateKey, sentence(&problem.message)),
            _ => (Rule::Syntax, format!("This is not valid HCL: {}.", problem.message)),
        };
        self.add(rule, Span::new(at, at), message, sentence(&problem.hint));
    }

    fn check_merge_keys(&mut self) {
        let (tree, sure_end) = (self.tree, self.sure_end);
        if tree.is_template() {
            return;
        }
        let mut merge_keys = tree.merge_keys();
        merge_keys.retain(|one| one.has_map);
        for of_one_map in merge_keys.chunk_by(|one, next| tree.parent(one.key) == tree.parent(next.key)) {
            let [first, others @ ..] = of_one_map else { continue };
            if others.is_empty() {
                continue;
            }
            let line = self.lines.line(tree.node(first.key).span.start as usize);
            let (harm, fix) = one_merge_key(tree, of_one_map);
            let message = format!("The merge key << is already on line {line}, so {harm}.");
            let spans = others.iter().map(|other| tree.node(other.key).span);
            for span in spans.filter(|span| span.end as usize <= sure_end) {
                self.add(Rule::DuplicateKey, span, message.clone(), fix.clone());
            }
        }
    }

    /// A file with comments is for a program that allows the comma too.
    fn check_last_commas(&mut self) {
        let tree = self.tree;
        let is_plain = match tree.json() {
            Json::Plain => true,
            _ if tree.is_json_lines() => true,
            Json::Expected => tree.comments().next().is_none(),
            _ => false,
        };
        if !is_plain || !tree.is_json() {
            return;
        }
        let end = self.sure_end;
        let commas = tree.last_commas().into_iter();
        for span in commas.filter(|span| span.end as usize <= end) {
            let message = "Plain JSON has no comma behind the last entry, so many programs refuse the file.";
            self.add(Rule::ExtraComma, span, message, "Remove it.");
        }
    }

    fn check_comments_in_json(&mut self) {
        let tree = self.tree;
        if tree.json() != Json::Plain || !tree.is_json() {
            return;
        }
        let end = self.sure_end;
        for comment in tree.comments().filter(|comment| comment.span.end as usize <= end) {
            let message = "npm and Composer refuse this file, because there is a comment in it.";
            self.add(Rule::CommentInJson, comment.span, message, "Remove the comment.");
        }
    }

    fn check_aliases(&mut self) {
        for alias in self.tree.anchors().unknown() {
            let span = self.tree.node(*alias).span;
            if span.end as usize > self.sure_end {
                continue;
            }
            let name = self.tree.alias(*alias);
            let [anchor, star, before, quoted] = if is_like_key(name) {
                let name = shorten(name);
                [
                    format!("&{name}"),
                    format!("*{name}"),
                    format!("&{name}"),
                    format!("'*{name}'"),
                ]
            } else {
                ["with this name", "this alias with a star", "the anchor", "it"].map(String::from)
            };
            self.add(
                Rule::UnknownAlias,
                span,
                format!("There is no anchor {anchor} above {star} in this document, so the file cannot be read."),
                format!("Put {before} in front of the value to repeat, or write {quoted} in quotes if it is a text."),
            );
        }
    }

    /// Looks up all places in one pass, because a line can be very long.
    fn findings(mut self) -> Vec<Finding> {
        let mut traps = std::mem::take(&mut self.traps);
        traps.sort_by_key(|trap| trap.span.start);
        let text = self.tree.text();
        let mut place = self.lines.place(text, 0);
        traps
            .into_iter()
            .map(|trap| {
                place = self.lines.place_behind(text, place, trap.span.start as usize);
                Finding {
                    rule: trap.rule,
                    place,
                    end: self.lines.place_behind(text, place, trap.span.end as usize),
                    message: trap.message,
                    fix: trap.fix,
                    cure: trap.needs_quotes.then_some(Cure::Quotes),
                    line_hash: String::new(),
                    line_key: 0,
                }
            })
            .collect()
    }
}

/// What several `<<` do, and how one with a list says the same.
fn one_merge_key(tree: &Tree, merge_keys: &[MergeKey]) -> (&'static str, String) {
    const LONGEST: usize = 60;
    const REFUSED: &str = "some programs refuse the file";
    const LOST: &str = "some programs refuse the file, and others lose keys";
    let alias = |id: NodeId| {
        let map = tree.resolve(id).ok().filter(|map| *map != id)?;
        // an alias to a list cannot stand in a list of maps
        (tree.node(map).kind == Kind::Map).then(|| (tree.alias(id), map))
    };
    let aliases = |one: &MergeKey| match tree.node(one.value).kind {
        Kind::List => tree.children(one.value).map(alias).collect::<Option<Vec<_>>>(),
        _ => Some(vec![alias(one.value)?]),
    };
    let all: Option<Vec<_>> = merge_keys.iter().map(aliases).collect();
    let mut all = all.unwrap_or_default();
    if !all.is_empty() && all.iter().all(|aliases| Some(aliases) == all.first()) {
        return (REFUSED, "Remove one of them.".into());
    }
    let mut maps = HashMap::new();
    let is_clear = all
        .iter()
        .flatten()
        .all(|(name, map)| *maps.entry(*name).or_insert(*map) == *map);
    let list = |all: &[Vec<(&str, NodeId)>]| {
        let mut seen = HashSet::new();
        let names = all.iter().flatten().filter(|(name, _)| seen.insert(*name));
        names.map(|(name, _)| format!("*{name}")).collect::<Vec<_>>().join(", ")
    };
    let first_counts = list(&all);
    all.reverse();
    let last_counts = list(&all);
    let fix = if !is_clear || first_counts.is_empty() || first_counts.len() > LONGEST {
        "Write one with a list of these maps. If two have the same key, most programs take the first one.".into()
    } else if first_counts == last_counts {
        format!("Write one with a list: <<: [{first_counts}].")
    } else {
        format!(
            "Write one with a list: <<: [{last_counts}] keeps the values of PyYAML, Ruby and Helm, \
             <<: [{first_counts}] those of js-yaml 4."
        )
    };
    (LOST, fix)
}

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
