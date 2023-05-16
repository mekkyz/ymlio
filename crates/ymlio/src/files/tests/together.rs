//! Several runs at the same time.

use super::refusal::tests::SYSTEM;
use super::refusal::{Patience, Step};
use super::*;
use std::time::Instant;

#[test]
fn one_run_waits_for_the_other() {
    let folder = TestFolder::new();
    let session = Session::open(&folder, &FORCE).unwrap();
    assert!(
        unfinished(&folder)
            .unwrap()
            .message
            .contains("another run of ymlio is writing")
    );
    let short = Options {
        wait: Duration::from_millis(50),
        ..FORCE
    };
    expect(
        write(&folder, vec![file("a.yml", "a")], &short),
        &["another run of ymlio works in the folder", "50ms"],
    );
    assert_eq!(folder.names(), [CONTROL_FILE]);
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| {
            let start = Instant::now();
            write(&folder, vec![file("a.yml", "a")], &FORCE).unwrap();
            start.elapsed()
        });
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(folder.names(), [CONTROL_FILE]);
        drop(session);
        assert!(waiting.join().unwrap() >= Duration::from_millis(50));
    });
    assert_eq!(folder.names(), ["a.yml"]);
}

#[test]
fn the_lock_belongs_to_one_run_only() {
    let folder = TestFolder::new();
    let is_taken = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..300 {
                    let session = Session::open(&folder, &FORCE).unwrap();
                    assert!(!is_taken.swap(true, Ordering::SeqCst), "two runs have the lock");
                    std::thread::yield_now();
                    is_taken.store(false, Ordering::SeqCst);
                    drop(session);
                }
            });
        }
    });
    assert!(folder.names().is_empty());
}

#[test]
fn a_run_that_fails_never_takes_the_folder_away_from_another() {
    let parent = TestFolder::new();
    for round in 0..100 {
        let target = parent.join(format!("new-{round}/deep"));
        std::thread::scope(|scope| {
            for number in 0..4 {
                let target = &target;
                scope.spawn(move || {
                    if number % 2 == 0 {
                        write(target, vec![file(&format!("{number}.yml"), "x")], &FORCE).unwrap();
                    } else {
                        let planned = vec![file("a.yml", "x"), file("b.yml", "x").made_from("old")];
                        expect(write(target, planned, &FORCE), &["b.yml was removed in the meantime"]);
                    }
                });
            }
        });
        assert_eq!(fs::read_dir(&target).unwrap().count(), 2, "round {round}");
    }
}

#[test]
fn no_change_of_the_same_file_is_lost() {
    let folder = TestFolder::new();
    let path = folder.add("a.yml", "");
    let add = |line: String| {
        loop {
            let old = read_file(&path).unwrap();
            let new = [&old, line.as_bytes()].concat();
            match write_file(&path, new, Some(old), &CAREFUL) {
                Ok(_) => return,
                problems => expect(problems, &["a.yml was changed in the meantime"]),
            }
        }
    };
    std::thread::scope(|scope| {
        for thread in 0..4 {
            scope.spawn(move || (0..25).for_each(|number| add(format!("{thread}-{number}\n"))));
        }
    });
    let text = folder.text("a.yml");
    assert_eq!(text.lines().collect::<std::collections::BTreeSet<_>>().len(), 100);
    assert_eq!((text.lines().count(), folder.names().len()), (100, 1));
}

/// Windows says "access denied" for a folder that it removes.
#[test]
fn a_folder_that_disappears_is_told_from_one_that_is_refused() {
    let folder = TestFolder::new();
    folder.add("there/a.yml", "a");
    SYSTEM.set(Some("windows"));
    let denied = Error::from_raw_os_error(5);
    let is_vanishing = |name: &str, step, error: &Error| {
        run::is_vanishing(&folder.join(name), step, error, &mut Patience::new(Duration::ZERO))
    };
    assert!(is_vanishing("new/deep", Step::Create, &denied));
    assert!(is_vanishing("new", Step::Open, &denied));
    assert!(!is_vanishing("there", Step::Open, &denied));
    assert!(is_vanishing("new", Step::Open, &ErrorKind::NotFound.into()));
    assert!(!is_vanishing("new", Step::Create, &ErrorKind::StorageFull.into()));
    assert_eq!(folder.names(), ["there", "there/a.yml"]);
    // the first refusal is never believed
    let mut patience = Patience::new(FORCE.wait);
    assert!(run::is_vanishing(
        &folder.join("there"),
        Step::Open,
        &denied,
        &mut patience
    ));
}
