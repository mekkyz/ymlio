//! Files that Kustomize completes, such as patches. Nothing is missing in them.

use crate::input::joined;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use ymlio_core::schema::Role;
use ymlio_core::{Address, Tree, parse};

const NAMES: [&str; 3] = ["kustomization.yaml", "kustomization.yml", "Kustomization"];

/// What the file of Kustomize in each folder says about other files.
#[derive(Default)]
pub(crate) struct Patches(HashMap<PathBuf, HashMap<PathBuf, Role>>);

impl Patches {
    /// Looks for a file of Kustomize in the folder of this file, and in the two folders around it.
    pub(crate) fn role(&mut self, file: &str) -> Role {
        let file = Path::new(file);
        let folders = file.ancestors().skip(1).take(3);
        let folders: Vec<PathBuf> = folders.map(Path::to_path_buf).collect();
        let roles = folders.into_iter().filter_map(|folder| {
            let roles = self.0.entry(folder).or_insert_with_key(|folder| roles_in(folder));
            roles.get(&plain(file)).copied()
        });
        roles.max().unwrap_or_default()
    }
}

fn roles_in(folder: &Path) -> HashMap<PathBuf, Role> {
    let read = |name: &&str| std::fs::read_to_string(folder.join(name)).ok();
    let Some(text) = NAMES.iter().find_map(read) else {
        return HashMap::new();
    };
    let tree = parse(&text);
    // both add the selector to the resources
    let has_labels = !values(&tree, "commonLabels").is_empty()
        || values(&tree, "labels[*].includeSelectors")
            .iter()
            .any(|word| word == "true");
    let resources = has_labels.then_some(("resources[*]", Role::Completed));
    let patches = ["patches[*].path", "patches[*]", "patchesStrategicMerge[*]"].map(|path| (path, Role::Patch));
    let folder = folder.to_string_lossy();
    let names = resources.into_iter().chain(patches).flat_map(|(path, role)| {
        let names = values(&tree, path).into_iter();
        names.map(move |name| (name, role))
    });
    names
        .map(|(name, role)| (plain(Path::new(&joined(&folder, &name))), role))
        .collect()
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
