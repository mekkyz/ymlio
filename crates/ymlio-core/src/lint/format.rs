//! Findings as text for people and for other programs.

use super::{Finding, Rule};
use crate::json;
use crate::problem::{Problem, Result};
use crate::text::{excerpt, on_one_line, visible};
use std::fmt::Write as _;
use std::str::FromStr;

/// The findings of one file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Checked {
    /// The name of the file, with `/` between folders.
    pub name: String,
    /// What was found in it.
    pub findings: Vec<Finding>,
}

/// How findings are written.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Format {
    /// One line for each finding.
    #[default]
    Text,
    /// A list of objects.
    Json,
    /// Commands that show the findings at the lines of a pull request on GitHub.
    GitHub,
    /// SARIF 2.1.0, for the code scanning of GitHub, for editors and other programs.
    Sarif,
}

impl Format {
    /// All formats.
    pub const ALL: [Format; 4] = [Format::Text, Format::Json, Format::GitHub, Format::Sarif];

    /// The name on the command line.
    pub fn name(self) -> &'static str {
        match self {
            Format::Text => "text",
            Format::Json => "json",
            Format::GitHub => "github",
            Format::Sarif => "sarif",
        }
    }

    /// Writes the findings of all files.
    ///
    /// ```
    /// use ymlio_core::lint::{Checked, Format, lint};
    ///
    /// let findings = lint(b"a: 007\n", &[])?.findings;
    /// let text = Format::Text.write(&[Checked { name: "agent.yml".into(), findings }]);
    /// assert!(text.starts_with("agent.yml:1:4: This is read as a number, so 007 becomes 7."));
    /// # Ok::<(), ymlio_core::Problem>(())
    /// ```
    pub fn write(self, files: &[Checked]) -> String {
        match self {
            Format::Text => for_each_finding(files, "", text_line),
            Format::GitHub => for_each_finding(files, "", github_line),
            Format::Json if files.iter().all(|file| file.findings.is_empty()) => "[]\n".into(),
            Format::Json => format!("[\n{}\n]\n", for_each_finding(files, ",\n", json_object)),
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
                let message = format!("the format is text, json, github or sarif, not {}", excerpt(text));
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
    let text = format!(
        "{name}:{line}:{column}: {} {} ({})",
        finding.message, finding.fix, finding.rule
    );
    on_one_line(&visible(&text)).into_owned() + "\n"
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
    // brackets with a link behind them would become a link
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

/// The name of a file as a URI, which is relative for a relative name.
fn address(name: &str) -> String {
    let mut address = String::new();
    let has_drive = name.get(1..3) == Some(":/") && name.starts_with(|letter: char| letter.is_ascii_alphabetic());
    let first_folder = name.split('/').next().unwrap_or_default();
    if name.starts_with('/') {
        address.push_str("file://");
    } else if has_drive {
        address.push_str("file:///");
    } else if first_folder.contains(':') || first_folder.is_empty() {
        // a colon there would end the name of a protocol
        address.push_str("./");
    }
    for byte in name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/:@!$&'()*+,;=".contains(&byte) {
            address.push(char::from(byte));
        } else {
            // writing into a String cannot fail
            let _ = write!(address, "%{byte:02X}");
        }
    }
    address
}
