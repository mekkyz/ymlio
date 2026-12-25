//! Names that a file uses and does not have, if no other file can have them.

use super::built_in::BuiltIn;
use crate::fence;
use confq_core::lint::Finding;
use confq_core::schema::{Program, Rule, unknown_names};
use confq_core::{Tree, is_yaml_name};
use std::path::{Path, PathBuf};

/// Objects of Kubernetes are compared by their kinds.
pub(super) fn program_of(schema: BuiltIn) -> Option<Program> {
    match schema {
        BuiltIn::Workflow => Some(Program::Workflow),
        BuiltIn::Compose => Some(Program::Compose),
        BuiltIn::GitLab => Some(Program::GitLab),
        BuiltIn::Kubernetes | BuiltIn::Kustomize | BuiltIn::Action | BuiltIn::Chart | BuiltIn::Dependabot => None,
    }
}

pub(super) fn add_unknown_names(schema: BuiltIn, file: &str, tree: &Tree, findings: &mut Vec<Finding<Rule>>) {
    let Some(program) = program_of(schema) else { return };
    // GitLab looks for this name by itself, and other files are parts
    if program == Program::GitLab && Path::new(file).file_name().is_none_or(|name| name != ".gitlab-ci.yml") {
        return;
    }
    let mut found = unknown_names(tree, program, true);
    if program == Program::Compose && !found.is_empty() {
        found = match others_around(file) {
            Others::None => found,
            Others::Beside => unknown_names(tree, program, false),
            Others::Close => return,
        };
    }
    findings.extend(found);
    findings.sort_by_key(|finding| finding.place.offset);
}

/// Other Compose files that can belong to the same project, because `docker compose -f` puts files together.
enum Others {
    None,
    /// In a folder next to the one of the file. Often they are other projects.
    Beside,
    /// Such as `compose.prod.yml` in the same folder, or any one in the folder above.
    Close,
}

fn others_around(file: &str) -> Others {
    let Ok(file) = std::path::absolute(file) else {
        return Others::Close;
    };
    let (Some(folder), Some(name)) = (file.parent(), file.file_name().and_then(|name| name.to_str())) else {
        return Others::Close;
    };
    let above = folder.parent().map(names_in).unwrap_or_default();
    // it can say which files belong together
    let is_named = || std::fs::read_to_string(folder.join(".env")).is_ok_and(|text| text.contains("COMPOSE_FILE"));
    if !is_whole(name) || names_in(folder).iter().any(|other| is_part(other)) || is_named() {
        return Others::Close;
    }
    if above.iter().any(|other| is_whole(other) || is_part(other)) {
        return Others::Close;
    }
    let beside = above.iter().filter_map(|name| Some(folder.parent()?.join(name)));
    let mut beside = beside.filter(|other| other != folder && other.is_dir());
    let has_one = |other: PathBuf| names_in(&other).iter().any(|name| is_whole(name) || is_part(name));
    if beside.any(has_one) {
        Others::Beside
    } else {
        Others::None
    }
}

fn names_in(folder: &Path) -> Vec<String> {
    let folder = Some(folder).filter(|folder| fence::is_open(folder));
    let entries = folder
        .map(std::fs::read_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(Result::ok);
    entries
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

/// True for a name that Compose looks for by itself.
fn is_whole(name: &str) -> bool {
    matches!(
        name,
        "compose.yml" | "compose.yaml" | "docker-compose.yml" | "docker-compose.yaml"
    )
}

/// True for a name such as `compose.prod.yml`.
fn is_part(name: &str) -> bool {
    let rest = name.strip_prefix("docker-").unwrap_or(name).strip_prefix("compose");
    is_yaml_name(name) && !is_whole(name) && rest.is_some_and(|rest| rest.starts_with(['.', '-', '_']))
}
