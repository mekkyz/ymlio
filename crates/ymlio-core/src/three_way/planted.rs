//! Plants a mistake in the results of merges and looks if the proof finds it. The variable MERGES names a folder with more
//! merges, each in a folder of its own with the files base.yml, ours.yml and theirs.yml.

use super::side::{Meanings, Source};
use super::weave::Weaver;
use super::writer::Writer;
use super::{Merge, Side, Three, Way, merge, prepare, prove};
use crate::lines::lines;
use crate::parser::parse;
use crate::sequence::tests::Numbers;

/// The result with one mistake in it, and what it is.
fn damage(text: &str, base: &str, numbers: &mut Numbers) -> Option<(String, &'static str)> {
    let mut all: Vec<&str> = lines(text).collect();
    let is_word = |line: &&str| !line.trim().is_empty();
    let old: Vec<&str> = lines(base).collect();
    let is_new = |line: &&str| is_word(line) && !old.contains(line);
    let new: Vec<usize> = (0..all.len()).filter(|place| is_new(&all[*place])).collect();
    let at = numbers.below(all.len().max(1));
    let name = match numbers.below(6) {
        0 if !new.is_empty() => {
            all.remove(new[numbers.below(new.len())]);
            "a change is lost"
        }
        1 if is_word(&all[at]) => {
            all.remove(at);
            "a line is lost"
        }
        2 if is_word(&all[at]) => {
            all.insert(at, all[at]);
            "a line is doubled"
        }
        3 if at + 1 < all.len()
            && is_word(&all[at])
            && is_word(&all[at + 1])
            && all[at].trim() != all[at + 1].trim() =>
        {
            all.swap(at, at + 1);
            "two lines are swapped"
        }
        4 if !new.is_empty() => {
            let line = new[numbers.below(new.len())];
            let key = all[line].split(':').next()?;
            let before = old
                .iter()
                .find(|old| old.contains(':') && old.split(':').next() == Some(key))?;
            all[line] = before;
            "a change is taken back"
        }
        5 => {
            let line = new.first().copied()?;
            let moved = all.remove(line);
            let target = numbers.below(all.len() + 1);
            if target == line {
                return None;
            }
            all.insert(target, moved);
            "a new line stands somewhere else"
        }
        _ => return None,
    };
    let damaged = all.concat();
    let words = |text: &str| lines(text).filter(is_word).map(str::to_string).collect::<Vec<_>>();
    (words(&damaged) != words(text)).then_some((damaged, name))
}

/// Returns how many mistakes were planted, and those that were not found.
fn plant(base: &str, ours: &str, theirs: &str, numbers: &mut Numbers, rounds: usize) -> (usize, Vec<String>) {
    let merged = merge(base, ours, theirs);
    if merged.way != Way::Entries || merged.has_conflicts() {
        return (0, Vec::new());
    }
    let (texts, _) = prepare(Three::new(base, ours, theirs));
    let trees = texts.as_ref().map(|text| parse(text));
    let mut meanings = Meanings::default();
    let sources = trees.as_ref().map(|tree| Source::new(tree, &mut meanings));
    let mut writer = Writer::new("\n");
    let weaver = Weaver {
        sources: sources.as_ref(),
    };
    assert!(weaver.whole(&mut writer).is_ok());
    let (text, claims) = writer.decided(Side::Ours);
    let (mut planted, mut missed) = (0, Vec::new());
    for _ in 0..rounds {
        let Some((damaged, name)) = damage(&text, &texts.base, numbers) else {
            continue;
        };
        let tree = parse(&damaged);
        let after = Source::new(&tree, &mut meanings);
        planted += 1;
        if prove(&Merge::new(sources.as_ref(), &after, &claims)).is_ok() {
            missed.push(format!(
                "{name}:\n{}",
                crate::preview::Preview::new(&text, &damaged, 2).unified("a", "b")
            ));
        }
    }
    (planted, missed)
}

#[test]
fn planted_mistakes_are_found() {
    let base =
        "# top\na: 1 # one\nb:\n  - x\n  - y\n  - z\n# about c\nc:\n  d: 1\n  e: 'no'\nrun: |\n  one\n  two\n  three\n";
    let ours = base
        .replace("a: 1", "a: 2")
        .replace("  - y\n", "")
        .replace("one\n  two", "ONE\n  two");
    let theirs = base
        .replace("  e: 'no'\n", "  e: 'yes'\n  # new\n  f: 1\n")
        .replace("  three\n", "  three\n  four\n");
    let mut numbers = Numbers(11);
    let (planted, missed) = plant(base, &ours, &theirs, &mut numbers, 2000);
    assert!(planted > 1000);
    assert!(missed.is_empty(), "{} of {planted}: {}", missed.len(), missed[0]);
}

#[test]
fn planted_mistakes_in_more_merges_are_found() {
    let Ok(folder) = std::env::var("MERGES") else { return };
    let (mut planted, mut merges, mut missed) = (0, 0, Vec::new());
    let mut numbers = Numbers(12);
    let mut places: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    places.sort();
    for place in places {
        let read = |name: &str| std::fs::read_to_string(place.join(name)).ok();
        let texts = Three::new("base.yml", "ours.yml", "theirs.yml").map(read).all();
        let Some(texts) = texts.filter(|texts| texts.base.len() < 60_000 && !texts.base.contains('\r')) else {
            continue;
        };
        let (number, found) = plant(&texts.base, &texts.ours, &texts.theirs, &mut numbers, 6);
        planted += number;
        merges += usize::from(number > 0);
        missed.extend(found.into_iter().map(|text| format!("{}: {text}", place.display())));
    }
    println!(
        "{planted} mistakes planted in {merges} merges, {} not found",
        missed.len()
    );
    missed.iter().take(40).for_each(|text| println!("{text}"));
    assert!(planted > 0);
}
