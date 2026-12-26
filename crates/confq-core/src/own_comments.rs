//! The comments that belong to a value, and what of them a message can show.

use crate::comment_words::{
    Care, Line, care_of, ends_sentence, inner_text, is_name_of_secret, is_word_of_secret, read_line,
};
use crate::find::Found;
use crate::lines::{next_line, skip_blanks, slice};
use crate::path::{Path, Step};
use crate::text::Place;
use crate::tree::{Comment, Kind, NodeId, Style, Syntax, Tree};
use std::borrow::Cow;

/// A comment on the line of a value or directly above it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OwnComment {
    /// Where it starts.
    pub place: Place,
    /// With `...` for what could be a password. `None` if nothing of it can be shown.
    pub text: Option<String>,
    /// True if it asks for care, such as `never less than 3`. A comment at the top is about the whole file.
    pub is_warning: bool,
    /// True if it says not to change this, such as `do not edit`.
    pub is_ban: bool,
}

impl Tree<'_> {
    /// The comments directly above the line of a value and the ones on it, in the order of the text. Lines such as `# ---` are left out.
    pub fn own_comments(&self, document: usize, path: &Path) -> Vec<OwnComment> {
        let comments = self.all_comments();
        if comments.is_empty() {
            return Vec::new();
        }
        let Ok(found) = self.find(document, path) else {
            return Vec::new();
        };
        let numbers = self.numbers_of_own_comments(&found);
        let own = |number: &usize| comments.get(*number);
        let Some((number, first)) = numbers.first().and_then(|first| Some((*first, own(first)?))) else {
            return Vec::new();
        };
        let is_at_top = number == 0 && first.has_own_line && self.line(first.span.start) == 1;
        let is_secret = self.is_place_of_secret(path, found.value);
        let mut code = SwitchedOff::default();
        for above in comments.get(self.start_of_block(number)..number).unwrap_or_default() {
            code.add(self.raw(above.span));
        }
        let mut shown = Vec::new();
        for (number, comment) in numbers.iter().filter_map(|number| Some((*number, own(number)?))) {
            let raw = self.raw(comment.span).trim_end();
            let lines: Vec<Line> = raw.lines().map(|line| read_line(line, comment.has_own_line)).collect();
            let is_code = lines.contains(&Line::Code) || comment.has_own_line && code.goes_on_in(raw);
            code.add(raw);
            if lines.iter().all(|line| *line == Line::Empty) {
                continue;
            }
            let goes_on = comment.has_own_line && self.goes_on(number);
            let care = raw.lines().map(|line| care_of(line, goes_on)).max();
            let is_about_file = is_at_top && comment.has_own_line;
            let care = care.filter(|_| !is_code && !is_about_file).unwrap_or(Care::Nothing);
            let texts = lines.into_iter().zip(raw.lines()).map(|(line, raw)| match line {
                Line::Empty => Some(raw.to_string()),
                Line::Words(text) => Some(text),
                Line::Code | Line::Unsure => None,
            });
            let text: Option<Vec<String>> = texts.collect();
            shown.push(OwnComment {
                place: self.place(comment.span.start),
                text: text.filter(|_| !is_secret && !is_code).map(|lines| lines.join("\n")),
                is_warning: care > Care::Nothing,
                is_ban: care == Care::Ban,
            });
        }
        shown
    }

    /// The first of the comments above this one with nothing but empty lines between them.
    fn start_of_block(&self, number: usize) -> usize {
        const FARTHEST: usize = 200;
        let comments = self.all_comments();
        let is_part = |above: &usize| {
            let pair = comments.get(*above).zip(comments.get(above + 1));
            pair.is_some_and(|(above, below)| {
                let gap = slice(self.text, above.span.end as usize, below.span.start as usize);
                above.has_own_line && below.has_own_line && gap.trim().is_empty()
            })
        };
        let first = number.saturating_sub(FARTHEST);
        (first..number).rev().take_while(is_part).last().unwrap_or(number)
    }

    /// The comments at the maps and lists around a value that say not to change what is in them.
    pub fn bans_around(&self, document: usize, path: &Path) -> Vec<OwnComment> {
        let mut bans = Vec::new();
        let mut here = path.clone();
        while let Some((around, _)) = here.split_last().filter(|_| !self.all_comments().is_empty()) {
            // a comment at the top of the file is no ban, so the document itself has none
            bans.extend(
                self.own_comments(document, &around)
                    .into_iter()
                    .filter(|comment| comment.is_ban),
            );
            here = around;
        }
        bans
    }

    /// True if the value is most likely a password: `dbPassword: x`, `- DB_PASSWORD=x`, `value: x` beside `name: DB_PASSWORD`.
    fn is_place_of_secret(&self, path: &Path, value: NodeId) -> bool {
        let root = self
            .documents()
            .get(self.node(value).document as usize)
            .and_then(|document| document.root);
        let name = self.parent(value).and_then(|map| self.short_text_at(map, "name"));
        path.steps().iter().filter_map(Step::as_key).any(is_name_of_secret)
            || self.short_text(value).is_some_and(|text| is_word_of_secret(&text))
            || name.is_some_and(|name| is_name_of_secret(&name))
            || root
                .and_then(|root| self.short_text_at(root, "kind"))
                .is_some_and(|kind| kind == "Secret")
    }

    /// The text at a key that stands at the top of a map, as `kind` and `name` do. A large map is not searched.
    fn short_text_at(&self, map: NodeId, key: &str) -> Option<Cow<'_, str>> {
        const FARTHEST: usize = 20;
        let mut entries = self.entries(map).take(FARTHEST);
        let (_, value) = entries.find(|(name, _)| self.short_text(*name).is_some_and(|name| name == key))?;
        self.short_text(value)
    }

    fn short_text(&self, value: NodeId) -> Option<Cow<'_, str>> {
        const LONGEST: usize = 1000;
        let node = self.node(value);
        (node.kind == Kind::Scalar && node.span.len() <= LONGEST).then(|| self.value(value))
    }

    fn numbers_of_own_comments(&self, found: &Found) -> Vec<usize> {
        let comments = self.all_comments();
        let start = match found.key {
            Some(key) if !self.has_header(found.value) => self.node(key).outer_start,
            _ => self.start_of(found),
        };
        let line = self.line(start);
        let first = comments.partition_point(|comment| self.line(comment.span.start) < line);
        let on_line = comments.get(first..).unwrap_or_default();
        // a list in brackets can end further down
        let value = self.node(found.value);
        let is_block = value.style == Style::Block;
        let end = if is_block { line } else { self.line(value.span.end) };
        let is_near = |comment: &&Comment| self.line(comment.span.start) <= end;
        let beside = on_line.iter().take_while(is_near).zip(first..);
        let beside = beside.filter(|(comment, _)| self.is_beside(found, start, comment));
        let above = first - self.count_above(first, line)..first;
        above.chain(beside.map(|(_, number)| number)).collect()
    }

    /// How many comments stand directly above this line, without an empty line between them.
    fn count_above(&self, first: usize, mut line: usize) -> usize {
        let above = self.all_comments().get(..first).unwrap_or_default();
        // in YAML, a comment that is deeper belongs to the entry above
        let column = above
            .last()
            .filter(|_| matches!(self.syntax, Syntax::Yaml | Syntax::Template))
            .map(|nearest| {
                let below = next_line(self.text, nearest.span.end as usize);
                skip_blanks(self.text, below) - below + 1
            });
        let is_near = |comment: &&Comment| {
            let is_next = comment.has_own_line && self.line(comment.span.end) + 1 == line;
            line = self.line(comment.span.start);
            is_next && column.is_none_or(|column| self.place(comment.span.start).column <= column)
        };
        above.iter().rev().take_while(is_near).count()
    }

    /// True for a comment on the first line of a value or behind its end, but not for one of an entry in it.
    fn is_beside(&self, found: &Found, start: u32, comment: &Comment) -> bool {
        let value = self.node(found.value);
        let (at, end) = (comment.span.start, value.span.end);
        if at < start {
            return slice(self.text, comment.span.end as usize, start as usize)
                .trim()
                .is_empty();
        }
        let first = self.children(found.value).next();
        let is_before = at < first.map_or(value.outer_start, |first| self.node(first).outer_start);
        match value.style {
            Style::Block => is_before && self.line(at) == self.line(start),
            // the end is in front of the next line already
            Style::Literal | Style::Folded => at < value.text_start,
            _ => is_before || at >= end && self.line(at) == self.line(end) && self.is_behind(end as usize, comment),
        }
    }

    /// True if only commas and brackets stand between a value and the comment, or if the comment ends the line.
    fn is_behind(&self, end: usize, comment: &Comment) -> bool {
        let between = slice(self.text, end, comment.span.start as usize);
        let after = slice(self.text, comment.span.end as usize, self.text.len());
        let is_gap = |sign: char| sign.is_whitespace() || matches!(sign, ',' | ']' | '}' | ')');
        between.chars().all(is_gap) || after.is_empty() || after.starts_with(['\n', '\r'])
    }

    /// True if the comment on the line above ends in the middle of a sentence.
    fn goes_on(&self, number: usize) -> bool {
        let comments = self.all_comments();
        let above = number.checked_sub(1).and_then(|above| comments.get(above));
        above.zip(comments.get(number)).is_some_and(|(above, comment)| {
            let raw = self.raw(above.span);
            let is_near = above.has_own_line && self.line(above.span.end) + 1 == self.line(comment.span.start);
            let has_capital = inner_text(self.raw(comment.span))
                .trim_start()
                .starts_with(char::is_uppercase);
            is_near && raw.contains(char::is_alphanumeric) && !ends_sentence(raw) && !has_capital
        })
    }
}

/// The switched-off lines above a comment. A text such as the one below `# key: |` can go on in it.
#[derive(Default)]
struct SwitchedOff {
    least_depth: Option<usize>,
    /// The text goes on in any depth, as behind `"""`.
    is_open: bool,
}

impl SwitchedOff {
    fn add(&mut self, comment: &str) {
        let comment = comment.trim_end();
        // entries can stand below a heading such as `# database:`
        let is_code = comment.ends_with(':') || comment.lines().any(|line| read_line(line, true) == Line::Code);
        if !is_code {
            return;
        }
        let has_mark = ["\"\"\"", "'''", "<<"].iter().any(|mark| comment.contains(mark));
        self.is_open |= has_mark || comment.ends_with('\\') || comment.matches('"').count() % 2 == 1;
        let depth = depth_of(comment);
        self.least_depth = Some(self.least_depth.map_or(depth, |least| least.min(depth)));
    }

    fn goes_on_in(&self, comment: &str) -> bool {
        self.is_open || self.least_depth.is_some_and(|least| depth_of(comment) > least)
    }
}

/// The blanks behind the mark of a comment.
fn depth_of(comment: &str) -> usize {
    let text = inner_text(comment.lines().next().unwrap_or_default());
    text.len() - text.trim_start().len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Language;

    /// Each comment of a value with its line, `-` for one that is not shown.
    fn found(name: &str, text: &str, path: &str) -> String {
        let tree = Language::of_name(name).parse(text).valid().unwrap();
        let own = tree.own_comments(0, &path.parse().unwrap());
        let one = |comment: &OwnComment| {
            let text = comment.text.as_deref().unwrap_or("-");
            format!("{} {}", comment.place.line, text.replace('\n', "~"))
        };
        own.iter().map(one).collect::<Vec<_>>().join(" | ")
    }

    #[test]
    fn comments_above_and_beside_belong_to_a_value() {
        let yaml = "\
# the first one
a: 1
# the second one

b: # beside the key
  # above the c
  # in two lines
  c: 2 # beside the c
  d: [1, # one of the list
    2] # behind the list
    # deeper than the e
  e: |  # beside the bar
    text # no comment
  # above the item
  - f
";
        let yaml = yaml.replace(
            "  # above the item\n  - f\n",
            "l:\n# above the item\n- f: {g: 1, h: 2} # behind the map\n",
        );
        for (path, expected) in [
            ("a", "1 # the first one | 2 "),
            ("b", "5 # beside the key"),
            ("b.c", "6 # above the c | 7 # in two lines | 8 # beside the c"),
            ("b.d", "10 # behind the list"),
            ("b.d[0]", "9 # one of the list"),
            ("b.d[1]", "10 # behind the list"),
            ("b.e", "12 # beside the bar"),
            ("l", ""),
            ("l[0]", "15 # above the item"),
            ("l[0].f", "15 # above the item | 16 # behind the map"),
            ("l[0].f.g", "15 # above the item | 16 # behind the map"),
            ("x", ""),
        ] {
            let expected = expected.trim_end_matches("| 2 ").trim_end();
            assert_eq!(found("a.yml", &yaml, path), expected, "{path}");
        }
    }

    #[test]
    fn every_format_has_its_own_comments() {
        let json = "{\n  // above the a\n  \"a\": 1, /* beside the a */\n  /* before the b */ \"b\": {\"c\": 2}\n}\n";
        assert_eq!(found("a.jsonc", json, "a"), "2 // above the a | 3 /* beside the a */");
        assert_eq!(found("a.jsonc", json, "b"), "4 /* before the b */");
        let toml =
            "# above the table\n[a]  # beside the table\n# above the b\nb = [\n  1, # one of them\n] # the end of it\n";
        assert_eq!(found("a.toml", toml, "a"), "1 # above the table | 2 # beside the table");
        assert_eq!(found("a.toml", toml, "a.b"), "3 # above the b | 6 # the end of it");
        let hcl = "// above the block\nresource \"a\" \"b\" {\n  # above the c\n  c = 1 # beside the c\n}\n";
        assert_eq!(
            found("a.tf", hcl, "resource.a.b.c"),
            "3 # above the c | 4 # beside the c"
        );
        let ini = "; above the section\n[a]\n# above the b\nb = 1\n";
        assert_eq!(found("a.ini", ini, "a.b"), "3 # above the b");
        assert_eq!(found(".env", "A=1 # beside the a\n", "A"), "1 # beside the a");
    }

    #[test]
    fn the_place_of_a_password_shows_no_comment() {
        for (name, text, path) in [
            ("a.yml", "password: x # not for the public\n", "password"),
            ("a.yml", "db:\n  apiKey: {a: x} # not for the public\n", "db.apiKey.a"),
            (
                "a.yml",
                "env:\n- name: DB_PASSWORD\n  value: x # not for the public\n",
                "env[0].value",
            ),
            ("a.yml", "env:\n- DB_PASSWORD=x # not for the public\n", "env[0]"),
            (
                "a.yml",
                "kind: Secret\nstringData:\n  a: x # not for the public\n",
                "stringData.a",
            ),
            // the lines of a switched-off text
            ("a.yml", "# key: |\n#   not for the public\na: 1\n", "a"),
            ("a.yml", "# key: |\n#   not for\n\n#   not for the public\na: 1\n", "a"),
            ("a.toml", "# key = \"\"\"\n# not for the public\na = 1\n", "a"),
        ] {
            let own = found(name, text, path);
            assert!(own.ends_with(" -") && !own.contains("public"), "{own} in {text}");
        }
        assert_eq!(
            found("a.yml", "# key: 1\n# this is for the public\na: 1\n", "a"),
            "1 - | 2 # this is for the public"
        );
    }

    #[test]
    fn a_ban_counts_for_everything_below() {
        let text =
            "# do not edit this\na: 1\n# made by a script, do not edit\nb:\n  # never less than 3\n  c: {d: 1}\n";
        let tree = crate::parse(text);
        let bans = |path: &str| {
            let bans = tree.bans_around(0, &path.parse().unwrap());
            bans.iter().map(|ban| ban.place.line).collect::<Vec<_>>()
        };
        assert_eq!((bans("a"), bans("b"), bans("b.c.d")), (vec![], vec![], vec![3]));
        let is_warning = |path: &str| tree.own_comments(0, &path.parse().unwrap())[0].is_warning;
        // the first one is about the whole file
        assert_eq!(
            (is_warning("a"), is_warning("b"), is_warning("b.c")),
            (false, true, true)
        );
    }
}
