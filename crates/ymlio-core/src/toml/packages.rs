//! What Cargo and the tools of Python mean by the entries for other packages.

use crate::path::{Path, Step};

/// Such as `dev-dependencies`.
fn is_for_dependencies(key: &str) -> bool {
    key.ends_with("dependencies")
}

/// True for the list of requirements in a `pyproject.toml`, such as `project.dependencies` or `dependency-groups.dev`.
pub(crate) fn has_requirements(path: &Path) -> bool {
    let keys: Vec<&str> = path.steps().iter().filter_map(Step::as_key).collect();
    match keys.as_slice() {
        ["build-system", "requires"] | ["dependency-groups" | "project" | "tool", .., _] => keys
            .iter()
            .any(|key| is_for_dependencies(key) || matches!(*key, "dependency-groups" | "requires")),
        _ => false,
    }
}

/// The name in a requirement of Python, such as `click` in `click[all]>=8.1 ; python_version > "3.9"`.
pub(crate) fn name_in(requirement: &str) -> Option<&str> {
    let text = requirement.trim();
    let is_part = |sign: char| sign.is_ascii_alphanumeric() || matches!(sign, '-' | '_' | '.');
    let (name, rest) = text.split_at(text.find(|sign| !is_part(sign)).unwrap_or(text.len()));
    let rest = rest.trim_start();
    let is_requirement = rest.is_empty() || rest.starts_with(['[', '(', '<', '>', '=', '!', '~', ';', '@']);
    (is_requirement && !name.is_empty()).then_some(name)
}

/// True if a requirement is about this package. `Ruamel_YAML` and `ruamel.yaml` are the same one.
pub(crate) fn is_about(requirement: &str, package: &str) -> bool {
    let letters = |name: &str| -> Vec<String> {
        let parts = name.split(['-', '_', '.']).filter(|part| !part.is_empty());
        parts.map(str::to_ascii_lowercase).collect()
    };
    name_in(requirement).is_some_and(|name| letters(name) == letters(package))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_requirement_has_the_name_of_its_package() {
        for (requirement, expected) in [
            ("click", Some("click")),
            ("click>=8.1.3", Some("click")),
            (" boto3 >=1.28.57, <2", Some("boto3")),
            ("logfire[fastapi,sqlalchemy]>=3.14.0", Some("logfire")),
            ("gha-update ; python_full_version >= '3.12'", Some("gha-update")),
            ("pip @ https://github.com/pypa/pip/archive/1.3.1.zip", Some("pip")),
            ("requests (>=2.0)", Some("requests")),
            ("Framework :: Flask", None),
            ("a web page", None),
            ("https://example.org", None),
            ("", None),
        ] {
            assert_eq!(name_in(requirement), expected, "{requirement}");
        }
        assert!(is_about("Ruamel_YAML>1", "ruamel.yaml") && is_about("a--b", "A.b"));
        assert!(!is_about("click-plugins", "click") && !is_about("click", "clic"));
    }
}
