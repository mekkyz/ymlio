//! Output formats for findings.

use super::{Finding, Rule};
use crate::gitlab::{self, Violation};
use crate::json;
use crate::problem::{Problem, Result};
use crate::text::{excerpt, on_one_line, visible};
use std::fmt::Write as _;
use std::str::FromStr;

/// The findings of one file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Checked {
    /// The file name, with `/` between folders.
    pub name: String,
    /// What was found in it.
    pub findings: Vec<Finding>,
}

/// An output format.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Format {
    /// One line per finding.
    #[default]
    Text,
    /// A list of objects.
    Json,
    /// Workflow commands that annotate a pull request on GitHub.
    GitHub,
    /// SARIF 2.1.0, for GitHub code scanning and editors.
    Sarif,
    /// The Code Quality report of GitLab.
    GitLab,
}

impl Format {
    /// All formats.
    pub const ALL: [Format; 5] = [
        Format::Text,
        Format::Json,
        Format::GitHub,
        Format::GitLab,
        Format::Sarif,
    ];

    /// The name on the command line.
    pub fn name(self) -> &'static str {
        match self {
            Format::Text => "text",
            Format::Json => "json",
            Format::GitHub => "github",
            Format::GitLab => "gitlab",
            Format::Sarif => "sarif",
        }
    }

    /// Formats the findings of all files.
    pub fn write(self, files: &[Checked]) -> String {
        match self {
            Format::Text => for_each_finding(files, "", text_line),
            Format::GitHub => for_each_finding(files, "", github_line),
            Format::Json if files.iter().all(|file| file.findings.is_empty()) => "[]\n".into(),
            Format::Json => format!("[\n{}\n]\n", for_each_finding(files, ",\n", json_object)),
            Format::GitLab => gitlab::report(&violations(files)),
            Format::Sarif => sarif(files),
        }
    }
}

impl FromStr for Format {
    type Err = Problem;

    fn from_str(text: &str) -> Result<Format> {
        Format::ALL
            .into_iter()
            .find(|format| format.name() == text)
            .ok_or_else(|| {
                let message = format!(
                    "the format is text, json, github, gitlab or sarif, not {}",
                    excerpt(text)
                );
                Problem::new("no-such-format", message, "")
            })
    }
}

fn for_each_finding(files: &[Checked], between: &str, write: fn(&str, &Finding) -> String) -> String {
    let in_file = |file: &Checked| {
        let lines = file.findings.iter().map(|finding| write(&file.name, finding));
        lines.collect::<Vec<_>>()
    };
    files.iter().flat_map(in_file).collect::<Vec<_>>().join(between)
}

fn text_line(name: &str, finding: &Finding) -> String {
    let (line, column) = (finding.place.line, finding.place.column);
    on_one_line(&visible(&format!("{name}:{line}:{column}: {}", sentences(finding)))).into_owned() + "\n"
}

/// What happens, what to do, and the rule.
fn sentences(finding: &Finding) -> String {
    format!("{} {} ({})", finding.message, finding.fix, finding.rule)
}

fn violations(files: &[Checked]) -> Vec<Violation> {
    let in_file = |file: &Checked| {
        let violation = |finding: &Finding| Violation {
            file: file.name.clone(),
            line: finding.place.line,
            line_key: finding.line_key,
            check: finding.rule.to_string(),
            is_error: finding.rule.is_error(),
            message: on_one_line(&visible(&sentences(finding))).into_owned(),
        };
        file.findings.iter().map(violation).collect::<Vec<_>>()
    };
    files.iter().flat_map(in_file).collect()
}

fn github_line(name: &str, finding: &Finding) -> String {
    let in_text = |text: &str| {
        on_one_line(&visible(
            &text.replace('%', "%25").replace('\r', "%0D").replace('\n', "%0A"),
        ))
        .into_owned()
    };
    let in_property = |text: &str| in_text(text).replace(':', "%3A").replace(',', "%2C");
    let level = if finding.rule.is_error() { "error" } else { "warning" };
    format!(
        "::{level} file={},line={},col={},title={}::{}\n",
        in_property(name),
        finding.place.line,
        finding.place.column,
        finding.rule,
        in_text(&format!("{} {}", finding.message, finding.fix))
    )
}

fn json_object(name: &str, finding: &Finding) -> String {
    format!(
        "  {{\n    \"file\": {},\n    \"line\": {},\n    \"column\": {},\n    \"rule\": \"{}\",\n    \"message\": {},\n    \
         \"fix\": {}\n  }}",
        json::string(name),
        finding.place.line,
        finding.place.column,
        finding.rule,
        json::string(&finding.message),
        json::string(&finding.fix)
    )
}

fn sarif(files: &[Checked]) -> String {
    let rules = Rule::ALL.map(sarif_rule).join(",\n");
    let results = for_each_finding(files, ",\n", sarif_result);
    let results = if results.is_empty() {
        "[]".to_string()
    } else {
        format!("[\n{results}\n      ]")
    };
    format!(
        r#"{{
  "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
  "version": "2.1.0",
  "runs": [
    {{
      "tool": {{
        "driver": {{
          "name": "ymlio",
          "semanticVersion": "{}",
          "informationUri": "https://github.com/mekkyz/ymlio",
          "rules": [
{rules}
          ]
        }}
      }},
      "columnKind": "unicodeCodePoints",
      "results": {results}
    }}
  ]
}}
"#,
        env!("CARGO_PKG_VERSION")
    )
}

fn sarif_level(rule: Rule) -> &'static str {
    if rule.is_error() { "error" } else { "warning" }
}

fn sarif_rule(rule: Rule) -> String {
    format!(
        "            {{\"id\": \"{rule}\", \"shortDescription\": {{\"text\": {}}}, \"fullDescription\": {{\"text\": {}}}, \
         \"help\": {{\"text\": {}}}, \"defaultConfiguration\": {{\"level\": \"{}\"}}}}",
        json::string(&format!("{}.", rule.summary())),
        json::string(rule.explanation()),
        json::string(rule.explanation()),
        sarif_level(rule)
    )
}

fn sarif_result(name: &str, finding: &Finding) -> String {
    let rule = finding.rule;
    let index = Rule::ALL.iter().position(|one| *one == rule).unwrap_or_default();
    // brackets followed by parentheses would become a link
    let message = format!("{} {}", finding.message, finding.fix).replace("](", "] (");
    let (start, end) = (finding.place, finding.end);
    let fingerprint = match finding.line_hash.as_str() {
        "" => String::new(),
        hash => format!(
            ", \"partialFingerprints\": {{\"primaryLocationLineHash\": {}}}",
            json::string(hash)
        ),
    };
    format!(
        "        {{\"ruleId\": \"{rule}\", \"ruleIndex\": {index}, \"level\": \"{}\", \"message\": {{\"text\": {}}}, \
         \"locations\": [{{\"physicalLocation\": {{\"artifactLocation\": {{\"uri\": {}}}, \"region\": {{\"startLine\": {}, \
         \"startColumn\": {}, \"endLine\": {}, \"endColumn\": {}}}}}}}]{fingerprint}}}",
        sarif_level(rule),
        json::string(&message),
        json::string(&address(name)),
        start.line,
        start.column,
        end.line,
        end.column
    )
}

/// The file name as a relative or absolute URI.
fn address(name: &str) -> String {
    let mut address = String::new();
    let has_drive = name.get(1..3) == Some(":/") && name.starts_with(|letter: char| letter.is_ascii_alphabetic());
    let first_folder = name.split('/').next().unwrap_or_default();
    if name.starts_with('/') {
        address.push_str("file://");
    } else if has_drive {
        address.push_str("file:///");
    } else if first_folder.contains(':') || first_folder.is_empty() {
        // the text before a colon would be read as a protocol
        address.push_str("./");
    }
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/:@!$&'()*+,;=".contains(&byte) {
            address.push(char::from(byte));
        } else {
            // writing to a String cannot fail
            let _ = write!(address, "%{byte:02X}");
        }
    }
    address
}
