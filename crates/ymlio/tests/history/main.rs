//! The history of values, each case in a small repository that the test makes itself.

#![expect(clippy::unwrap_used, reason = "a test that cannot go on has to stop")]

mod aliases;
mod answers;
mod files;
mod lists;
mod merges;
mod moves;
mod repositories;
mod repository;
mod values;

use repository::{Json, Repository, log_program, read_json};
use std::collections::HashSet;
use ymlio::history::{Change, ChangeKind, Layout, Report, Request, history, to_json, to_text};

fn request(repository: &Repository, file: &str, path: &str) -> Request {
    request_for(repository, file, Some(path))
}

fn request_for(repository: &Repository, file: &str, path: Option<&str>) -> Request {
    Request {
        file: repository.path(file),
        path: path.map(str::to_string),
        ..Request::default()
    }
}

fn ask(repository: &Repository, file: &str, path: &str) -> Report {
    history(&request(repository, file, path)).unwrap()
}

/// `AUTHOR KIND PATH OLD -> NEW`, with the place before for a guess.
fn line(change: &Change) -> String {
    let author = change.commit.as_ref().map(|commit| commit.author.as_deref());
    let author = author.map_or("nobody", |author| author.unwrap_or("unknown"));
    let mut line = format!("{author} {} {}", change.kind.word(), change.place.path);
    if let Some(from) = &change.from {
        let place = format!("{} {}", from.place.file, from.place.path);
        return format!(
            "{line} from {} ({} of {})",
            place.trim(),
            from.matching.same,
            from.matching.of
        );
    }
    let raw = |piece: &Option<ymlio::history::Piece>| {
        let piece = piece.as_ref()?;
        Some(if piece.value.is_some() || piece.type_name == "alias" {
            piece.raw.clone()
        } else {
            format!("{} values", piece.values)
        })
    };
    match (raw(&change.old), raw(&change.new)) {
        (Some(old), Some(new)) => line.push_str(&format!(": {old} -> {new}")),
        (old, new) => line.push_str(&format!(": {}", old.or(new).unwrap_or_default())),
    }
    if let Some(to) = &change.to {
        line.push_str(&format!(" to {} {}", to.place.file, to.place.path));
    }
    line
}

fn lines(report: &Report) -> Vec<String> {
    report.changes.iter().map(line).collect()
}

#[track_caller]
fn expect(repository: &Repository, file: &str, path: &str, expected: &[&str]) {
    assert_eq!(lines(&ask(repository, file, path)), expected, "{file} {path}");
}

#[track_caller]
fn list(repository: &Repository, file: &str) -> Report {
    history(&request_for(repository, file, None)).unwrap()
}

/// Each value of today with its last change.
#[track_caller]
fn overview(repository: &Repository, file: &str) -> Vec<String> {
    lines(&list(repository, file))
}

/// Each value of a file exactly once, whatever its history is.
#[track_caller]
fn expect_each_value_once(repository: &Repository, file: &str, expected: &[&str]) {
    let report = list(repository, file);
    let mut paths: Vec<_> = report.changes.iter().map(|change| change.place.path.as_str()).collect();
    let mut expected = expected.to_vec();
    paths.sort_unstable();
    expected.sort_unstable();
    assert_eq!(paths, expected);
}

/// Without a width as in a pipe.
fn layout(width: Option<usize>, has_lines: bool) -> Layout {
    Layout {
        width,
        has_colour: false,
        has_lines,
    }
}

fn table(report: &Report) -> String {
    to_text(report, &layout(Some(80), false))
}

const COMPOSE: &str = "\
services:
  web:
    image: nginx:1.27
    restart: always
    ports:
      - 80:80
  db:
    image: postgres:16
    user: shop
    command: postgres -c shared_buffers=1GB
";

/// The list and the question for one value name the same commit, and each value is there once.
#[track_caller]
fn expect_list_like_paths(repository: &Repository, file: &str) {
    let listed = list(repository, file).changes;
    let mut paths = HashSet::new();
    for change in &listed {
        let path = &change.place.path;
        assert!(paths.insert(path), "{path} is there twice");
        let asked = ask(repository, file, path).changes;
        let newest = asked.iter().find(|change| change.from.is_none()).unwrap();
        let [listed, asked] = [change, newest].map(|change| (change.commit.clone(), change.kind));
        assert_eq!(listed, asked, "{path}");
    }
}

/// The service `web` of `COMPOSE` as a file of its own, after the update.
const WEB: &str = "image: nginx:1.28\nrestart: always\nports:\n  - 80:80\n";

fn split_repository(name: &str) -> Repository {
    let repository = Repository::new(name);
    repository.commit("Alice", "first", &[("compose.yml", COMPOSE)]);
    repository.commit("Bob", "update", &[("compose.yml", &COMPOSE.replace("1.27", "1.28"))]);
    repository
}
