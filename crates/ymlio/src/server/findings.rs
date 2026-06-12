//! The findings of lint and validate in the form of the Language Server Protocol.

use super::hover::Form;
use super::message::{Field, Places};
use super::schemas::Fit;
use super::{Language, TOML};
use std::collections::{HashMap, HashSet};
use ymlio_core::json::string;
use ymlio_core::lint::{AnyRule, Finding, Report, Rule, likely_text};
use ymlio_core::{DoubleKey, Place, Problem, Span, Tree, lint, parse_as, parse_named};

/// An editor gets all of them again after each change, and 100,000 are 28 MB.
const MOST_FINDINGS: usize = 1000;

/// What the editor said that it can do.
#[derive(Clone, Copy, Default)]
pub(super) struct Abilities {
    /// Applies an edit that is only for one version of a text.
    pub takes_edits: bool,
    /// Shows such edits as offers.
    pub takes_offers: bool,
    /// Lets a person fill in the empty places of an edit.
    pub fills_in: bool,
    /// Asks if there is a key before it asks for the new name.
    pub asks_first: bool,
    /// Opens the page of a rule.
    pub opens_links: bool,
    /// Jumps to a second place of a finding.
    pub jumps: bool,
    /// Can have several folders open, and says so if one is added.
    pub has_folders: bool,
    pub hover: Form,
}

impl Abilities {
    /// Reads `initialize`.
    pub(super) fn of(message: Field) -> Abilities {
        let get = |name| message.get(&format!("params.capabilities.{name}"));
        let forms = get("textDocument.hover.contentFormat")
            .map(Field::items)
            .unwrap_or_default();
        let is_plain = |form: &Field| form.text().is_some_and(|form| form == "plaintext");
        let can = |name| get(name).is_some_and(Field::is_true);
        let takes_edits = can("workspace.workspaceEdit.documentChanges");
        Abilities {
            takes_edits,
            takes_offers: takes_edits && get("textDocument.codeAction.codeActionLiteralSupport").is_some(),
            fills_in: can("workspace.workspaceEdit.snippetEditSupport"),
            asks_first: can("textDocument.rename.prepareSupport"),
            opens_links: can("textDocument.publishDiagnostics.codeDescriptionSupport"),
            jumps: can("textDocument.publishDiagnostics.relatedInformation"),
            has_folders: can("workspace.workspaceFolders"),
            hover: if forms.is_empty() || forms.iter().any(is_plain) {
                Form::Plain
            } else {
                Form::Markdown
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Severity {
    Error = 1,
    Warning = 2,
    Information = 3,
    Hint = 4,
}

const START: Place = Place {
    offset: 0,
    line: 1,
    column: 1,
};

/// Writes the findings of one text.
pub(super) struct Shown<'t> {
    pub uri: &'t str,
    pub text: &'t str,
    pub language: Language,
    pub places: &'t Places<'t>,
    pub abilities: Abilities,
    /// For each key that is there again, the range of the first one.
    first_keys: HashMap<usize, String>,
}

impl<'t> Shown<'t> {
    pub(super) fn new(
        uri: &'t str,
        (text, language): (&'t str, Language),
        places: &'t Places<'t>,
        abilities: Abilities,
    ) -> Shown<'t> {
        Shown {
            uri,
            text,
            language,
            places,
            abilities,
            first_keys: HashMap::new(),
        }
    }

    pub(super) fn tree(&self) -> Tree<'t> {
        if self.language.is_toml {
            parse_named(TOML, self.text)
        } else {
            parse_as(self.text, self.language.json)
        }
    }

    pub(super) fn with_first_keys(mut self, findings: &[&Finding]) -> Shown<'t> {
        let twice = findings.iter().filter(|finding| finding.rule == Rule::DuplicateKey);
        let twice: HashSet<usize> = twice.map(|finding| finding.place.offset).collect();
        if !self.abilities.jumps || twice.is_empty() {
            return self;
        }
        let tree = self.tree();
        let keys = tree.double_keys().into_iter();
        let spans =
            keys.map(|DoubleKey { first, second }| (tree.node(first).span, tree.node(second).span.start as usize));
        let mut spans: Vec<_> = spans.filter(|(_, second)| twice.contains(second)).collect();
        // places are found faster in their order
        spans.sort_unstable();
        let range = |(first, second): (Span, usize)| (second, self.places.range(first.range()));
        self.first_keys = spans.into_iter().map(range).collect();
        self
    }

    /// If there are too many, the errors come first and a note names the number.
    pub(super) fn all(self, report: &Report, fit: &Fit) -> Vec<String> {
        let errors = report.findings.iter().filter(|finding| finding.rule.is_error());
        let others = report.findings.iter().filter(|finding| !finding.rule.is_error());
        let findings: Vec<_> = errors.chain(others).take(MOST_FINDINGS).collect();
        let shown = self.with_first_keys(&findings);
        shown.these(report, &findings, fit)
    }

    fn these(&self, report: &Report, findings: &[&Finding], fit: &Fit) -> Vec<String> {
        let mut found = Vec::new();
        if let Some(place) = report.template {
            let message =
                "This is a template, so not everything is checked. This line only becomes YAML when the template runs.";
            found.push(self.note(place, Severity::Hint, message));
        }
        if let Some(place) = report.unread {
            let message = "ymlio cannot read this template from this line on, so its values are not checked.";
            found.push(self.note(place, Severity::Hint, message));
        }
        let notes_about_templates = report.likely.iter().count() + report.values.len();
        let about_schemas = fit.findings.len() + fit.notes.len();
        let count = report.wrong_comments.len()
            + report.findings.len()
            + notes_about_templates
            + report.notes.len()
            + about_schemas;
        if count > MOST_FINDINGS {
            let commands = match about_schemas {
                0 => "'ymlio lint' lists all",
                _ => "'ymlio lint' and 'ymlio validate' list all",
            };
            let message =
                format!("There are {count} findings, and only {MOST_FINDINGS} of them are shown here. {commands}.");
            found.push(self.note(START, Severity::Information, &message));
        }
        let comments = report.wrong_comments.iter().map(|problem| self.wrong_comment(problem));
        let findings = findings.iter().map(|finding| self.one(finding));
        let about_template = |finding: &Finding, message: &str| {
            let place = (finding.place, finding.end);
            self.diagnostic(place, Severity::Information, Some(finding.rule), message)
        };
        let likely = report
            .likely
            .iter()
            .map(|likely| about_template(likely, &likely_text(likely)));
        let values = report
            .values
            .iter()
            .map(|value| about_template(value, &format!("{}. {}", value.message, value.fix)));
        let of_schemas = fit.findings.iter().map(|finding| self.one(finding));
        let notes = report.notes.iter().chain(&fit.notes).map(|note| {
            let place = note.place.unwrap_or(START);
            self.note(place, Severity::Information, &note.message)
        });
        found.extend(
            comments
                .chain(findings)
                .chain(of_schemas)
                .chain(likely)
                .chain(values)
                .chain(notes)
                .take(MOST_FINDINGS),
        );
        found
    }

    pub(super) fn one<Rule: AnyRule>(&self, finding: &Finding<Rule>) -> String {
        let severity = if finding.rule.is_error() {
            Severity::Error
        } else {
            Severity::Warning
        };
        let message = format!("{} {}", finding.message, finding.fix);
        self.diagnostic((finding.place, finding.end), severity, Some(finding.rule), &message)
    }

    /// The first place of a key that is there twice.
    fn other_place(&self, start: Place, rule: &str) -> Option<String> {
        let is_double = rule == Rule::DuplicateKey.name();
        let range = self.first_keys.get(&start.offset).filter(|_| is_double)?;
        let location = format!(r#"{{"uri":{},"range":{range}}}"#, string(self.uri));
        let message = r#""The first one is here.""#;
        Some(format!(
            r#""relatedInformation":[{{"location":{location},"message":{message}}}],"#
        ))
    }

    /// A comment names a rule that does not exist.
    fn wrong_comment(&self, problem: &Problem) -> String {
        let message = [problem.message.as_str(), &problem.hint].join(", ");
        let place = problem.place.unwrap_or(START);
        self.note(place, Severity::Error, message.trim_end_matches(", "))
    }

    fn note(&self, place: Place, severity: Severity, message: &str) -> String {
        self.diagnostic::<Rule>((place, place), severity, None, message)
    }

    fn diagnostic<Rule: AnyRule>(
        &self,
        (start, end): (Place, Place),
        severity: Severity,
        rule: Option<Rule>,
        message: &str,
    ) -> String {
        let range = self.places.range(start.offset..end.offset);
        let code = rule.map(|rule| format!(r#""code":"{rule}","#)).unwrap_or_default();
        let link = rule.filter(|_| self.abilities.opens_links).map(|rule| {
            let page = match rule.to_string().parse::<lint::Rule>() {
                Ok(rule) => format!("lint/#{rule}"),
                Err(_) => "commands/ymlio-validate".to_string(),
            };
            format!(r#""codeDescription":{{"href":"https://ymlio.com/docs/{page}"}},"#)
        });
        let link = link.unwrap_or_default();
        let other = rule.and_then(|rule| self.other_place(start, &rule.to_string()));
        let other = other.unwrap_or_default();
        let (severity, message) = (severity as i32, string(message));
        format!(r#"{{"range":{range},"severity":{severity},{code}{link}{other}"source":"ymlio","message":{message}}}"#)
    }
}
