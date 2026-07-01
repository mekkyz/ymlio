//! Numbers that look random, and everyday YAML files made of them. The same ones in every run, others with `CONFQ_SEED=1`.

#![allow(
    dead_code,
    unreachable_pub,
    clippy::expect_used,
    clippy::indexing_slicing,
    reason = "each test uses only a part of it, and may panic"
)]

/// Where the numbers of all tests start.
pub fn start() -> u64 {
    let seed = std::env::var("CONFQ_SEED").map_or(0, |seed| seed.parse::<u32>().expect("CONFQ_SEED is no number"));
    // only shown if the test fails
    println!("CONFQ_SEED={seed}");
    u64::from(seed) * 1_000_000_007
}

pub struct Numbers(pub u64);

impl Numbers {
    pub fn below(&mut self, limit: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as usize % limit
    }

    pub fn is_one_in(&mut self, count: usize) -> bool {
        self.below(count) == 0
    }

    pub fn pick(&mut self, parts: &[&'static str]) -> &'static str {
        parts[self.below(parts.len())]
    }
}

const KEYS: &[&str] = &[
    "name", "image", "ports", "a b", "\"on\"", "1.10", "x.y", "'it''s'", "ü", "/api",
];

const WORDS: &[&str] = &[
    "web",
    "no",
    "1.10",
    "22:22",
    "007",
    "~",
    "\"two words\"",
    "'it''s'",
    "nginx:1.25",
    "http://x/#y",
    "a #b",
    "-1e3",
    "\"\\u00e4 \\\"q\\\"\"",
    "!Sub x",
    "!!str 1",
    "one\n  two",
    "\"one\n\n  two\"",
    "2001-01-01",
    "日本",
    "{}",
    "[]",
    "[80, '443']",
    "{a: 1, b: [x, {c: ~}]}",
    "[one, # first\n  two,\n]",
    "{\n  a: 1, # first\n\n  # second\n  b: 2\n}",
];

const TEXTS: &[&str] = &[
    "|\n  one\n    two\n\n  # no comment\n",
    "|-\n  one: two\n",
    "|+\n  one\n\n",
    ">\n  one\n  two\n\n  three\n",
    ">- # folded\n  - one\n  two\n",
    "|2\n    one\n  two\n",
];

/// Values for `set`, in the forms that people type.
pub const NEW_VALUES: &[&str] = &[
    "new",
    "no",
    "1.10",
    "",
    "~",
    "a: b",
    "x # y",
    "# x",
    " x ",
    "one\ntwo\n",
    "one\n\n  two",
    "- a\n- b: 1",
    "{a: 1}",
    "[x, 'y']",
    "'q'",
    "\"q\\n\"",
    "k: 1 # one\nl:\n  - 2\n",
    "|\n  t\n",
    "&z 1",
    "*x1",
    "!t x",
    "it's",
    "日本",
    "+ # more",
    "+\n",
    "@x",
    "%x",
    "---",
];

/// Writes YAML as people do, with comments, empty lines, anchors and all styles.
pub struct Maker<'n> {
    pub numbers: &'n mut Numbers,
    /// The name of an anchor, and whether its value is a map.
    anchors: Vec<(String, bool)>,
    anchor_count: usize,
    comment_count: usize,
}

impl Maker<'_> {
    pub fn new(numbers: &mut Numbers) -> Maker<'_> {
        Maker {
            numbers,
            anchors: Vec::new(),
            anchor_count: 0,
            comment_count: 0,
        }
    }

    /// Several documents, any line break, and with or without a line break at the end.
    pub fn file(&mut self) -> String {
        let mut text = self
            .numbers
            .pick(&["", "", "# top\n\n", "---\n", "%YAML 1.2\n---\n", "\u{feff}"])
            .to_string();
        for number in 0..1 + usize::from(self.numbers.is_one_in(4)) {
            if number > 0 {
                text += self.numbers.pick(&["---\n", "...\n---\n", "--- # next\n"]);
            }
            (self.anchors, self.anchor_count) = (Vec::new(), 0);
            text += &self.block(3);
        }
        text += self.numbers.pick(&["", "", "...\n", "# end\n", "\n\n"]);
        if self.numbers.is_one_in(8) {
            text.truncate(text.trim_end().len());
        }
        if self.numbers.is_one_in(6) {
            text = text.replace('\n', "\r\n");
        }
        text
    }

    /// Each comment has its own number, so that none can take the place of another one.
    fn comment(&mut self) -> String {
        self.comment_count += 1;
        format!(
            "# {} {}",
            self.numbers.pick(&["note", "a: b", "'", "- x"]),
            self.comment_count
        )
    }

    fn comment_behind(&mut self) -> String {
        if self.numbers.is_one_in(4) {
            format!(" {}", self.comment())
        } else {
            String::new()
        }
    }

    /// A map or a list, `depth` levels deep at most.
    pub fn block(&mut self, depth: usize) -> String {
        let is_list = self.numbers.is_one_in(3);
        self.entries(depth, is_list)
    }

    fn entries(&mut self, depth: usize, is_list: bool) -> String {
        let mut text = String::new();
        let first = self.numbers.below(KEYS.len());
        for number in 0..1 + self.numbers.below(4) {
            if self.numbers.is_one_in(5) {
                text += "\n";
            }
            if self.numbers.is_one_in(5) {
                text += &format!("{}\n", self.comment());
            }
            let start = if is_list {
                "-".into()
            } else {
                format!("{}:", KEYS[(first + number) % KEYS.len()])
            };
            text += &format!("{start}{}", self.value(depth, is_list));
        }
        let map = self.anchors.iter().find(|(_, is_map)| *is_map);
        if let Some((name, _)) = map.filter(|_| !is_list).cloned()
            && self.numbers.is_one_in(4)
        {
            text += &format!("<<: *{name}\n");
        }
        text
    }

    /// What stands behind a key or a dash, up to the end of its last line.
    fn value(&mut self, depth: usize, is_item: bool) -> String {
        let anchor = if self.numbers.is_one_in(7) {
            self.anchor_count += 1;
            format!("x{}", self.anchor_count)
        } else {
            String::new()
        };
        let mark = if anchor.is_empty() {
            String::new()
        } else {
            format!(" &{anchor}")
        };
        let kind = self.numbers.below(12);
        // an alias inside of its own value is no everyday file, so the anchor is known only afterwards
        let mut is_map = false;
        let text = match kind {
            0..=4 if depth > 0 => {
                let is_list = self.numbers.is_one_in(3);
                let below = self.entries(depth - 1, is_list);
                is_map = !is_list;
                let is_beside = is_item && mark.is_empty() && !below.starts_with(['\n', '#']);
                if is_beside && self.numbers.below(4) > 0 {
                    return format!(" {}", indented(&below, 2).trim_start());
                }
                let width = if is_list && !is_item { [0, 2, 4] } else { [2, 2, 4] }[self.numbers.below(3)];
                format!("{mark}{}\n{}", self.comment_behind(), indented(&below, width))
            }
            5 => format!("{mark} {}", self.numbers.pick(TEXTS)),
            6 if !self.anchors.is_empty() => {
                let number = self.numbers.below(self.anchors.len());
                let comment = self.comment_behind();
                return format!(" *{}{comment}\n", self.anchors[number].0);
            }
            7 => format!("{mark}{}\n", self.comment_behind()),
            _ => format!("{mark} {}{}\n", self.numbers.pick(WORDS), self.comment_behind()),
        };
        if !anchor.is_empty() {
            self.anchors.push((anchor, is_map));
        }
        text
    }
}

fn indented(text: &str, width: usize) -> String {
    let margin = " ".repeat(width);
    let lines = text.split_inclusive('\n');
    lines
        .map(|line| {
            if line == "\n" {
                line.into()
            } else {
                format!("{margin}{line}")
            }
        })
        .collect()
}
