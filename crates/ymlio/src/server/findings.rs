//! The findings of lint in the form of the Language Server Protocol.

use super::message::{Field, Places};
use ymlio_core::json::string;
use ymlio_core::lint::{Finding, Report, Rule};
use ymlio_core::{Place, Problem};

/// An editor gets all of them again after each change, and 100,000 are 28 MB.
const MOST_FINDINGS: usize = 1000;

/// What the editor said that it can do.
#[derive(Clone, Copy, Default)]
pub(super) struct Abilities {
    /// Applies an edit that is only for one version of a text.
    pub takes_edits: bool,
    /// Opens the page of a rule.
    pub opens_links: bool,
}

impl Abilities {
    /// Reads `initialize`.
    pub(super) fn of(message: Field) -> Abilities {
        let get = |name| message.get(&format!("params.capabilities.{name}"));
        let can = |name| get(name).is_some_and(Field::is_true);
        Abilities {
            takes_edits: can("workspace.workspaceEdit.documentChanges")
                && get("textDocument.codeAction.codeActionLiteralSupport").is_some(),
            opens_links: can("textDocument.publishDiagnostics.codeDescriptionSupport"),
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
    pub places: &'t Places<'t>,
    abilities: Abilities,
}

impl<'t> Shown<'t> {
    pub(super) fn new(uri: &'t str, text: &'t str, places: &'t Places<'t>, abilities: Abilities) -> Shown<'t> {
        Shown {
            uri,
            text,
            places,
            abilities,
        }
    }

    /// If there are too many, the errors come first and a note names the number.
    pub(super) fn all(&self, report: &Report) -> Vec<String> {
        let mut found = Vec::new();
        if let Some(place) = report.template {
            let message =
                "This is a template and not checked, because this line only becomes YAML when the template runs.";
            found.push(self.note(place, Severity::Hint, message));
        }
        let count = report.wrong_comments.len() + report.findings.len() + report.notes.len();
        if count > MOST_FINDINGS {
            let message = format!(
                "There are {count} findings, and only {MOST_FINDINGS} of them are shown here. 'ymlio lint' lists all."
            );
            found.push(self.note(START, Severity::Information, &message));
        }
        let comments = report.wrong_comments.iter().map(|problem| self.wrong_comment(problem));
        let errors = report.findings.iter().filter(|finding| finding.rule.is_error());
        let others = report.findings.iter().filter(|finding| !finding.rule.is_error());
        let findings = errors.chain(others).map(|finding| self.one(finding));
        let notes = report.notes.iter().map(|note| {
            let place = note.place.unwrap_or(START);
            self.note(place, Severity::Information, &note.message)
        });
        found.extend(comments.chain(findings).chain(notes).take(MOST_FINDINGS));
        found
    }

    pub(super) fn one(&self, finding: &Finding) -> String {
        let severity = if finding.rule.is_error() {
            Severity::Error
        } else {
            Severity::Warning
        };
        let message = format!("{} {}", finding.message, finding.fix);
        self.diagnostic((finding.place, finding.end), severity, Some(finding.rule), &message)
    }

    /// A comment names a rule that does not exist.
    fn wrong_comment(&self, problem: &Problem) -> String {
        let message = [problem.message.as_str(), &problem.hint].join(", ");
        let place = problem.place.unwrap_or(START);
        self.note(place, Severity::Error, message.trim_end_matches(", "))
    }

    fn note(&self, place: Place, severity: Severity, message: &str) -> String {
        self.diagnostic((place, place), severity, None, message)
    }

    fn diagnostic(
        &self,
        (start, end): (Place, Place),
        severity: Severity,
        rule: Option<Rule>,
        message: &str,
    ) -> String {
        let range = self.places.range(start.offset..end.offset);
        let code = rule.map(|rule| format!(r#""code":"{rule}","#)).unwrap_or_default();
        let link = rule
            .filter(|_| self.abilities.opens_links)
            .map(|rule| format!(r##""codeDescription":{{"href":"https://ymlio.com/docs/lint/#{rule}"}},"##));
        let link = link.unwrap_or_default();
        let (severity, message) = (severity as i32, string(message));
        format!(r#"{{"range":{range},"severity":{severity},{code}{link}"source":"ymlio","message":{message}}}"#)
    }
}
