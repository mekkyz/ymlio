//! The Code Quality report of GitLab, for every command that finds something in a file.

use crate::json;
use std::collections::HashMap;

/// Something wrong in a line of a file.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Violation {
    /// The path from the top of the repository, with `/` between folders.
    pub file: String,
    /// The line, counted from 1.
    pub line: usize,
    /// The [`line_key`] of the text in this line.
    pub line_key: u64,
    /// The name of the rule.
    pub check: String,
    /// False for a warning.
    pub is_error: bool,
    /// What a person reads. GitLab does not show the name of the rule, so it belongs in here too.
    pub message: String,
}

/// The JSON for `artifacts:reports:codequality`.
///
/// GitLab compares two branches only by the fingerprints. So they do not contain the number of the line, and equal ones are
/// counted, because GitLab shows only one finding for each fingerprint.
pub fn report(violations: &[Violation]) -> String {
    if violations.is_empty() {
        return "[]\n".into();
    }
    let mut seen: HashMap<u64, usize> = HashMap::new();
    let entry = |violation: &Violation| {
        let file = violation.file.trim_start_matches("./");
        let same = hash(&[
            file.as_bytes(),
            violation.check.as_bytes(),
            &violation.line_key.to_be_bytes(),
        ]);
        let count = seen.entry(same).or_default();
        *count += 1;
        let fingerprint = hash(&[&same.to_be_bytes(), &count.to_string().into_bytes()]);
        format!(
            "  {{\n    \"description\": {},\n    \"check_name\": {},\n    \"fingerprint\": \"{fingerprint:016x}\",\n    \
             \"severity\": \"{}\",\n    \"location\": {{\"path\": {}, \"lines\": {{\"begin\": {}}}}}\n  }}",
            json::string(&violation.message),
            json::string(&violation.check),
            if violation.is_error { "major" } else { "minor" },
            json::string(file),
            violation.line
        )
    };
    let entries: Vec<String> = violations.iter().map(entry).collect();
    format!("[\n{}\n]\n", entries.join(",\n"))
}

/// Stays the same if the line moves or gets another indentation.
pub fn line_key(line: &str) -> u64 {
    hash(&[line.trim().as_bytes()])
}

/// FNV-1a. A new version of ymlio must give the same result, or all old findings are new ones for GitLab.
fn hash(parts: &[&[u8]]) -> u64 {
    let start = 0xcbf2_9ce4_8422_2325_u64;
    // no text has the byte FF, so two parts cannot look like one
    let bytes = parts.iter().flat_map(|part| part.iter().chain(&[0xFF]));
    bytes.fold(start, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn violation(file: &str, line: usize, text: &str, check: &str) -> Violation {
        Violation {
            file: file.into(),
            line,
            line_key: line_key(text),
            check: check.into(),
            is_error: false,
            message: "a \"b\"".into(),
        }
    }

    fn fingerprints(violations: &[Violation]) -> Vec<String> {
        let report = report(violations);
        let found = report.split("\"fingerprint\": \"").skip(1);
        found
            .map(|rest| rest.split('"').next().unwrap_or_default().to_string())
            .collect()
    }

    #[test]
    fn each_finding_has_all_fields_and_the_same_fingerprint_in_every_version() {
        assert_eq!(
            report(&[violation("./k8s/a.yml", 4, "  a: no", "boolean-word")]),
            "[\n  {\n    \"description\": \"a \\\"b\\\"\",\n    \"check_name\": \"boolean-word\",\n    \"fingerprint\": \
             \"8bb3324b61598992\",\n    \"severity\": \"minor\",\n    \"location\": {\"path\": \"k8s/a.yml\", \"lines\": \
             {\"begin\": 4}}\n  }\n]\n"
        );
        assert_eq!(report(&[]), "[]\n");
    }

    #[test]
    fn a_fingerprint_stays_if_the_line_moves_and_is_never_there_twice() {
        let old = fingerprints(&[violation("a.yml", 1, "a: no", "x"), violation("a.yml", 2, "b: no", "x")]);
        let moved = [
            violation("a.yml", 3, "new: no", "x"),
            violation("a.yml", 7, "  a: no", "x"),
            violation("a.yml", 9, "b: no\r", "x"),
        ];
        assert_eq!(fingerprints(&moved)[1..], old);
        let all = [
            violation("a.yml", 1, "- no", "x"),
            violation("a.yml", 2, "- no", "x"),
            violation("a.yml", 2, "- no", "y"),
            violation("b.yml", 1, "- no", "x"),
        ];
        let mut found = fingerprints(&all);
        // the second of two equal lines is the new one, wherever it stands
        assert_eq!(found[..1], fingerprints(&all[1..2]));
        found.sort();
        found.dedup();
        assert_eq!(found.len(), 4);
    }
}
