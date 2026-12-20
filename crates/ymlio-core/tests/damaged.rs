//! Damaged and odd texts: nothing may panic, and what is refused changes nothing.

use ymlio_core::{
    Editor, File, Path, PutBackOptions, SetOptions, SplitBy, SplitOptions, combine, combine_documents, extend, parse,
};

const SEEDS: &[&str] = &[
    "# top\na: &x 1 # one\nb:\n  - *x\n  - {c: [1, 'two'], <<: {d: e}}\nt: |+\n  text\n\nf.txt:\n  __RAW: |\n    raw\n",
    "a: 1\n---\n%TAG !e! tag:e,1:\n---\nb: !e!t {c: \"x\\n\"}\n...\n# c\n--- >-\n  folded\n  text\n",
    "{{- if .x }}\na: {{ .y }}\nb:\n  - c: 1\n{{- end }}\nd: |\n  x\n{{ z }}\n",
    "? a\n: - - 1\n  - ? b\n? c\n\u{FEFF}d: 'it''s\n  long'\r\ne:\r\n  f: \"\\u00e4\"\r\n",
    "conf/:\n  a.yml: 1\n  b/: {}\n/x: 2\n./y: ~\n",
];

const PIECES: &[&str] = &[
    "\n", " ", "\t", "\r", "#", ":", "-", "- ", "? ", "|", ">-", "|2", "[", "]", "{", "}", ",", "&x ", "*x", "*y", "'",
    "\"", "\\", "!t ", "%", "---\n", "...\n", "<<: ", "{{ x }}", "{%", "\u{FEFF}", "ä", "\u{2028}", "  ", "~",
    "__RAW: x",
];

/// Numbers that are the same in every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % limit.max(1) as u64).unwrap_or(0)
    }
}

/// A text with some pieces taken out, put in or doubled.
fn damaged(dice: &mut Dice) -> String {
    let mut text: Vec<char> = SEEDS
        .get(dice.below(SEEDS.len()))
        .copied()
        .unwrap_or_default()
        .chars()
        .collect();
    for _ in 0..=dice.below(4) {
        let start = dice.below(text.len() + 1);
        let end = (start + dice.below(6)).min(text.len());
        let piece: Vec<char> = PIECES
            .get(dice.below(PIECES.len()))
            .copied()
            .unwrap_or_default()
            .chars()
            .collect();
        match dice.below(3) {
            0 => drop(text.splice(start..end, [])),
            1 => drop(text.splice(start..start, piece)),
            _ => drop(text.splice(start..end, piece)),
        }
    }
    text.into_iter().collect()
}

/// Calls everything that takes a text. The answers do not matter, only that there is one.
fn use_everything(text: &str, other: &str) {
    let file = File::yaml("a.yml", text);
    let _ = combine(&[file.clone(), File::text("b.txt", other)]);
    let _ = combine_documents(&[file.clone(), File::yaml("c.yml", other)]);
    let _ = extend(other, std::slice::from_ref(&file));
    let tree = parse(text);
    let paths = [
        "",
        "a",
        "b",
        "b[0]",
        "b[1].c[1]",
        "b[+]",
        "new",
        "/a",
        "/b/0",
        "/b/-",
        "t",
        "d",
        "[0]",
        "x.y.z",
        "\"f.txt\".__RAW",
    ];
    for path in paths.iter().filter_map(|path| path.parse::<Path>().ok()) {
        for number in 0..=tree.documents().len() {
            let _ = tree.get(number, &path);
            let _ = tree.edit_text(number, &path);
            let Ok(mut editor) = Editor::new(&tree) else { continue };
            let before = editor.text().to_string();
            for value in ["1", other, "|\n  x"] {
                let options = SetOptions {
                    creates_path: true,
                    ..SetOptions::default()
                };
                let _ = editor.clone().set(number, &path, value, options).is_ok();
                let _ = editor.clone().replace(number, &path, value).is_ok();
            }
            if editor.delete(number, &path).is_err() {
                assert_eq!(editor.text(), before, "a refused step has to change nothing");
            }
        }
        let _ = tree.choose_document(&path, None);
    }
    for by in [SplitBy::Auto, SplitBy::Key, SplitBy::Document] {
        let split = SplitOptions {
            by,
            ..SplitOptions::default()
        };
        let Ok(plan) = tree.plan_split(&split) else { continue };
        let mut files: Vec<File> = plan
            .files()
            .iter()
            .map(|file| File {
                is_text: file.mark.is_some(),
                ..File::yaml(&file.name, &file.part.text)
            })
            .collect();
        let folders = plan.folders().to_vec();
        let options = PutBackOptions {
            split,
            folders: &folders,
            deletes_missing: true,
        };
        if let Ok(back) = tree.put_back(&files, &options) {
            assert_eq!(back.changed.text, text, "the same parts have to give the same text");
        }
        if let Some(first) = files.first_mut() {
            first.text = other.into();
        }
        files.push(File::yaml("new.yml", other));
        let _ = tree.put_back(&files, &options);
        files.pop();
        files.pop();
        let _ = tree.put_back(&files, &options);
    }
}

#[test]
fn no_text_can_stop_the_library() {
    let count = std::env::var("YMLIO_DAMAGED")
        .ok()
        .and_then(|count| count.parse().ok())
        .unwrap_or(400);
    let seed = std::env::var("YMLIO_SEED")
        .ok()
        .and_then(|seed| seed.parse().ok())
        .unwrap_or(1);
    let mut dice = Dice(0x9E37_79B9_7F4A_7C15 ^ seed);
    for number in 0..count {
        let (text, other) = (damaged(&mut dice), damaged(&mut dice));
        let result = std::panic::catch_unwind(|| use_everything(&text, &other));
        assert!(result.is_ok(), "text {number} stops it:\n{text:?}\nwith\n{other:?}");
    }
}
