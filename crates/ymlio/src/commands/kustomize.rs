//! Files that Kustomize completes, such as patches. Nothing is missing in them.

use crate::input::joined;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use ymlio_core::lint::Finding;
use ymlio_core::schema::Rule;
use ymlio_core::{Address, Tree, parse};

const NAMES: [&str; 3] = ["kustomization.yaml", "kustomization.yml", "Kustomization"];

/// The patches of each folder that was looked at.
#[derive(Default)]
pub(crate) struct Patches(HashMap<PathBuf, HashSet<PathBuf>>);

impl Patches {
    /// Leaves out what is only missing because Kustomize adds it.
    pub(crate) fn complete(&mut self, file: &str, findings: &mut Vec<Finding<Rule>>) {
        let is_missing = |finding: &Finding<Rule>| matches!(finding.rule, Rule::MissingKey | Rule::UnknownName);
        if findings.iter().any(is_missing) && self.has(file) {
            findings.retain(|finding| !is_missing(finding));
        }
    }

    /// True if a file of Kustomize in its folder, or in one of the two folders around it, uses this file as a patch or adds a selector
    /// to it.
    fn has(&mut self, file: &str) -> bool {
        let file = Path::new(file);
        let folders = file.ancestors().skip(1).take(3);
        let folders: Vec<PathBuf> = folders.map(Path::to_path_buf).collect();
        folders.into_iter().any(|folder| {
            let patches = self.0.entry(folder).or_insert_with_key(|folder| patches_in(folder));
            patches.contains(&plain(file))
        })
    }
}

fn patches_in(folder: &Path) -> HashSet<PathBuf> {
    let read = |name: &&str| std::fs::read_to_string(folder.join(name)).ok();
    let Some(text) = NAMES.iter().find_map(read) else {
        return HashSet::new();
    };
    let tree = parse(&text);
    let named = ["patches[*].path", "patches[*]", "patchesStrategicMerge[*]"];
    // both add the selector to the resources
    let has_labels = !values(&tree, "commonLabels").is_empty()
        || values(&tree, "labels[*].includeSelectors")
            .iter()
            .any(|word| word == "true");
    let resources = has_labels.then(|| values(&tree, "resources[*]")).into_iter().flatten();
    let names = named.iter().flat_map(|path| values(&tree, path)).chain(resources);
    let folder = folder.to_string_lossy();
    names.map(|name| plain(Path::new(&joined(&folder, &name)))).collect()
}

fn values(tree: &Tree, path: &str) -> Vec<String> {
    let places = path.parse::<Address>().and_then(|address| tree.matches(0, &address));
    let values = places.unwrap_or_default().into_iter().filter_map(|place| place.found);
    values.map(|found| tree.value(found.value).into_owned()).collect()
}

/// Without `.` and `..`, as far as they can be left out.
pub(crate) fn plain(path: &Path) -> PathBuf {
    let mut plain = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if matches!(plain.components().next_back(), Some(Component::Normal(_))) => {
                plain.pop();
            }
            _ => plain.push(part),
        }
    }
    plain
}
