//! Files that are only a part, such as patches for Kustomize. Nothing is missing in them.

use crate::fence;
use crate::files::read_content;
use crate::input::joined;
use confq_core::schema::Role;
use confq_core::{Address, Tree, parse};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};

const NAMES: [&str; 3] = ["kustomization.yaml", "kustomization.yml", "Kustomization"];

/// What the file of Kustomize in each folder says about other files.
#[derive(Default)]
pub(crate) struct Patches {
    folders: HashMap<PathBuf, HashMap<PathBuf, Role>>,
    /// The same for all folders in a folder together.
    below: HashMap<PathBuf, HashMap<PathBuf, Role>>,
}

impl Patches {
    /// Looks for a file of Kustomize in the folder of this file, in the two folders around it, and in the folders next to it.
    pub(crate) fn role(&mut self, file: &str) -> Role {
        let file = Path::new(file);
        if is_expectation(file) {
            return Role::Patch;
        }
        let folders = file.ancestors().skip(1).take(3);
        let folders: Vec<PathBuf> = folders.map(Path::to_path_buf).collect();
        let roles = folders.into_iter().filter_map(|folder| {
            let roles = self.folders.entry(folder).or_insert_with_key(|folder| roles_in(folder));
            roles.get(&plain(file)).copied()
        });
        let own = roles.max().unwrap_or_default();
        own.max(self.role_of_folder(file).unwrap_or_default())
    }

    /// What a folder next to the one of this file, or the folder around both, says about the whole folder.
    fn role_of_folder(&mut self, file: &Path) -> Option<Role> {
        let folder = file.parent().filter(|folder| has_file_of_kustomize(folder))?;
        let around = folder.parent()?;
        let roles = self.below.entry(around.to_path_buf()).or_insert_with_key(|around| {
            // the folder of a file such as a/b.yml is relative
            let place = if around.as_os_str().is_empty() {
                Path::new(".")
            } else {
                around
            };
            let place = Some(place).filter(|place| fence::is_open(place));
            let entries = place.map(std::fs::read_dir).into_iter().flatten().flatten().flatten();
            let folders = entries.map(|entry| around.join(entry.file_name()));
            let folders = folders.filter(|folder| has_file_of_kustomize(folder));
            let all = folders.chain([around.to_path_buf()]);
            all.flat_map(|folder| roles_in(&folder)).collect()
        });
        roles.get(&plain(folder)).copied()
    }
}

fn has_file_of_kustomize(folder: &Path) -> bool {
    NAMES.iter().any(|name| folder.join(name).is_file())
}

/// The test tools kuttl and Chainsaw compare such files with the cluster, and a file has only the keys that count for the test.
fn is_expectation(file: &Path) -> bool {
    let Some(name) = file.file_stem().and_then(|name| name.to_str()) else {
        return false;
    };
    let mut words = name.split(|sign: char| !sign.is_ascii_alphabetic());
    let is_step = |name: &str| name.trim_start_matches(|sign: char| sign.is_ascii_digit() || sign == '-') == "errors";
    let is_file = |name: &&str| file.with_file_name(name).is_file();
    words.any(|word| word.starts_with("assert"))
        || is_step(name)
        || ["chainsaw-test.yaml", "chainsaw-test.yml"].iter().any(is_file)
}

fn roles_in(folder: &Path) -> HashMap<PathBuf, Role> {
    let read = |name: &&str| {
        let content = read_content(&folder.join(name)).ok()?;
        String::from_utf8(content).ok()
    };
    let Some(text) = NAMES.iter().find_map(read) else {
        return HashMap::new();
    };
    let tree = parse(&text);
    // both add the selector to the resources
    let has_labels = !values(&tree, "commonLabels").is_empty()
        || values(&tree, "labels[*].includeSelectors")
            .iter()
            .any(|word| word == "true");
    let resources = ["resources[*]", "bases[*]"].map(|path| (path, Role::Completed));
    let resources = resources.into_iter().filter(|_| has_labels);
    let patches = ["patches[*].path", "patches[*]", "patchesStrategicMerge[*]"].map(|path| (path, Role::Patch));
    let folder = folder.to_string_lossy();
    let names = resources.chain(patches).flat_map(|(path, role)| {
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
