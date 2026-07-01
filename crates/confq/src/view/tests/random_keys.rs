//! Keys that nobody planned.

use super::*;

/// The same random numbers in every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        // the steps of xorshift
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % sides as u64).unwrap()
    }
}

fn play_wildly(text: &str, seed: u64, count: usize) {
    let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let keys: Vec<u8> = (0..count).map(|_| dice.roll(256) as u8).collect();
    play_in_a_folder(text, &keys);
}

fn play_in_a_folder(text: &str, keys: &[u8]) {
    let folder = new_folder();
    let options = Options {
        history: Some(stand_in),
        ..Options::default()
    };
    play(text, keys, &folder.join("shop.yml"), options);
    std::fs::remove_dir_all(folder).unwrap();
}

/// Every input with which a random text or a random key broke a promise.
#[test]
fn what_broke_the_view_once_is_solved() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/found/view");
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|file| file.unwrap().path())
        .collect();
    files.sort();
    for file in files {
        println!("{}", file.display());
        let input = std::fs::read(file).unwrap();
        play_input(&input, play_in_a_folder);
    }
}

/// With aliases, documents, code of a template, mistakes and line breaks of Windows.
const TEXTS: [&str; 6] = [
    SHOP,
    "",
    "a: &x {b: 1, b: 2}\nc: *x\n---\n- |\n  text\n-\n- {{ x }}\n",
    "{{- if .x }}\na: 1\n{{- else }}\na: {{ .b }}\n{{- end }}\nlist:\n  - 1\n",
    "a: \"x\nb: [1\nc:\td\n",
    "a: 1\r\nb:\r\n  - x: 日本\r\n    y: no\r\n",
];

#[test]
fn parts_and_values_go_there_and_back() {
    for text in TEXTS {
        let mut player = Player::new(text);
        let session = &mut player.view.session;
        for id in 0..session.outline.entries.len() {
            session.here = Some(id);
            if let Ok(area) = session.start_area()
                && area.target.is_some()
            {
                session.finish_area(&area).unwrap();
            }
        }
        assert_eq!(session.outline.text, text, "a part came back in another form");
        for value in ["no", "3.10", "a: b # c"] {
            for id in 0..session.outline.entries.len() {
                let entry = session.outline.entry(id);
                if entry.key.is_some() && !entry.is_collection() {
                    // what only the template knows cannot be changed
                    let _ = session.set(id, value, ReadAs::LikeBefore);
                }
            }
            if let Some(commands) = session.commands() {
                assert_eq!(run_commands(text, &commands).unwrap(), session.outline.text);
            }
        }
        while session.has_steps() {
            session.undo().unwrap();
        }
        assert_eq!(session.outline.text, text, "the old text does not come back");
    }
}

#[test]
fn random_keys_break_nothing() {
    for (number, text) in TEXTS.iter().enumerate() {
        for seed in 0..4 {
            play_wildly(text, number as u64 * 100 + seed + 1, 300);
        }
    }
}
