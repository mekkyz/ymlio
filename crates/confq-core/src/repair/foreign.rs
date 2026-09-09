//! Recognizes text that was never YAML, such as a log or program code, where a repair makes no sense.

use super::page::{Line, Page, is_quoted, is_word};

/// A text that starts with so many lines of YAML is YAML.
pub(super) const ENOUGH_LINES: usize = 1000;

/// The kind of a text. The first one wins a tie.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sort {
    Code,
    Log,
    Shell,
    Markup,
    Settings,
}

impl Sort {
    const ALL: [Sort; 5] = [Sort::Code, Sort::Log, Sort::Shell, Sort::Markup, Sort::Settings];

    fn words(self) -> &'static str {
        match self {
            Sort::Code => "program code",
            Sort::Log => "a log or the output of a program",
            Sort::Shell => "commands for a shell",
            Sort::Markup => "a web page or XML",
            Sort::Settings => "settings in another format, such as TOML or INI",
        }
    }
}

/// The kind in plain words, `None` if it is probably YAML with a mistake.
pub(super) fn looks_like(page: &Page) -> Option<&'static str> {
    let lines = || {
        let solid = page.solid.iter().filter_map(|number| page.line(*number));
        solid.filter(|line| !line.is_block_text && !line.text.contains("{{") && !line.text.contains("{%"))
    };
    let first = page.lines.iter().find(|line| !line.is_blank())?;
    if let Some(sort) = sure_start(first.content()) {
        return Some(sort.words());
    }
    // a command above a file can be removed, but nobody writes code above YAML
    let first_solid = lines().find(|line| !line.content().starts_with(['/', '*']))?;
    match sort_of(&first_solid) {
        Some(Sort::Code) => return Some(Sort::Code.words()),
        Some(Sort::Log) if first_solid.content().contains(" => ") => return Some(Sort::Log.words()),
        _ => {}
    }
    if first.content().starts_with(['{', '[']) && lines().any(|line| has_foreign_comment(&line)) {
        return Some("JSON with comments, which are written with # in YAML");
    }
    let (mut counts, mut yaml, mut unknown) = ([0_usize; Sort::ALL.len()], 0_usize, 0_usize);
    for line in lines() {
        if let Some(sort) = sort_of(&line) {
            let count = Sort::ALL.iter().position(|one| *one == sort);
            if let Some(count) = count.and_then(|place| counts.get_mut(place)) {
                *count += 1;
            }
            continue;
        }
        match familiarity(&line) {
            Familiarity::Yaml => yaml += 1,
            Familiarity::Unknown => unknown += 1,
            Familiarity::Both => {}
        }
    }
    let foreign: usize = counts.iter().sum();
    let most = counts.iter().max().copied().unwrap_or(0);
    let is_foreign = foreign >= 2 && foreign > yaml && foreign * 4 > unknown;
    let sort = Sort::ALL.into_iter().zip(counts).find(|(_, count)| *count == most);
    if let Some((sort, _)) = sort.filter(|_| is_foreign) {
        return Some(sort.words());
    }
    // lines without any key come from a program or from prose
    (foreign + unknown >= 3 && foreign + unknown > 3 * yaml).then_some(Sort::Log.words())
}

enum Familiarity {
    Yaml,
    /// Valid in YAML and in other formats, such as brackets and quoted lines.
    Both,
    Unknown,
}

fn familiarity(line: &Line) -> Familiarity {
    let content = line.content();
    let has_usual_start = content.starts_with(['"', '\'', '[', '{', '<', '*', '&', '!']);
    if content.ends_with(',') || content.chars().all(|letter| "{}[](),".contains(letter)) {
        Familiarity::Both
    } else if line.is_item() || line.is_like_key() || content.starts_with("---") || content.ends_with(':') {
        Familiarity::Yaml
    } else if has_usual_start || is_word(content) {
        Familiarity::Both
    } else {
        Familiarity::Unknown
    }
}

/// A first line that no YAML file has.
fn sure_start(content: &str) -> Option<Sort> {
    let starts = |words: &[&str]| words.iter().any(|word| content.starts_with(word));
    let lower: String = content.chars().take(20).collect::<String>().to_ascii_lowercase();
    if ["<!doctype", "<html", "<?xml"]
        .iter()
        .any(|word| lower.starts_with(word))
    {
        return Some(Sort::Markup);
    }
    if let Some(program) = content.strip_prefix("#!") {
        let program = program.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
        let names = ["python", "sh", "node", "perl", "ruby", "php"];
        let is_known = names.iter().any(|name| program.contains(name));
        return is_known.then_some(Sort::Code);
    }
    let is_code = starts(&[
        "<?php",
        "#include <",
        "#include \"",
        "package main",
        "using System",
        "import (",
    ]) || starts(&["import ", "package ", "from "])
        && (content.ends_with(';') || content.contains(" import "));
    let is_log = starts(&["Traceback (most recent call last)", "diff --git ", "HTTP/1.", "HTTP/2 "]);
    match (is_code, is_log) {
        (true, _) => Some(Sort::Code),
        (_, true) => Some(Sort::Log),
        _ => None,
    }
}

/// `None` for a usual line of YAML.
fn sort_of(line: &Line) -> Option<Sort> {
    let content = line.content();
    let is_key = line.is_like_key();
    if is_log(content) {
        return Some(Sort::Log);
    }
    if is_markup(content) {
        return Some(Sort::Markup);
    }
    if is_shell(content) && !is_key {
        return Some(Sort::Shell);
    }
    if is_code(content, line) {
        return Some(Sort::Code);
    }
    (!is_key && !line.is_item() && is_setting(content)).then_some(Sort::Settings)
}

fn is_code(content: &str, line: &Line) -> bool {
    const WORDS: &[&str] = &[
        "import",
        "package",
        "using",
        "public",
        "private",
        "protected",
        "static",
        "final",
        "class",
        "interface",
        "def",
        "func",
        "fun",
        "fn",
        "function",
        "const",
        "let",
        "var",
        "val",
        "return",
        "struct",
        "enum",
        "type",
        "new",
        "await",
        "async",
        "export default",
        "override",
        "namespace",
        "extends",
        "throw",
        "raise",
        "print",
    ];
    if line.is_item() {
        return false;
    }
    let value = line.pair().map(|pair| pair.value);
    // `web: {` opens a map in braces, `web: function () {` opens code
    let opens_code = |text: &str| text.ends_with(['{', '(']) && !text.starts_with(['{', '[', '"', '\'']);
    if let Some(value) = value.filter(|_| line.is_like_key()) {
        return opens_code(value) || value.ends_with(");") || value.ends_with("),") && value.contains('(');
    }
    // `final score: 3` is a key with a space in it
    let may_be_key = value.is_some() && !content.ends_with([';', '{', '(', ')', ',']);
    let starts_with_word = !may_be_key
        && WORDS
            .iter()
            .any(|word| content.strip_prefix(word).is_some_and(|rest| rest.starts_with(' ')));
    let has_brackets_after = |word: &str| {
        let rest = content.strip_prefix(word).map(str::trim_start);
        rest.is_some_and(|rest| rest.starts_with('('))
    };
    let is_end = matches!(content, "})" | "});" | ");" | "};" | "})," | "end" | "fi" | "done");
    is_end
        || starts_with_word
        || ["if", "for", "while", "switch", "catch", "elif"]
            .iter()
            .any(|word| has_brackets_after(word))
        || content.len() > 1 && content.ends_with(';')
        || opens_code(content)
        || content.ends_with("):") && content.contains('(')
        || content.starts_with(">>> ")
        || opens_text(content)
        || is_call(content)
        || is_annotation(content)
}

/// A text over several lines, as in Python and JavaScript.
fn opens_text(content: &str) -> bool {
    let marks = ["'''", "\"\"\"", "`"];
    marks.iter().any(|mark| content.ends_with(mark)) && content.contains(['=', '('])
}

/// `run(x)` and `x = web.run(y)`.
fn is_call(content: &str) -> bool {
    let call = content.split_once(" = ").map_or(content, |(_, call)| call);
    let name = call.split('(').next().unwrap_or_default();
    let is_name = name.starts_with(|letter: char| letter.is_ascii_alphabetic() || letter == '$')
        && name
            .chars()
            .all(|letter| letter.is_alphanumeric() || "._$".contains(letter));
    is_name && name.len() < call.len() && content.ends_with(')')
}

/// `@Override` or `@Bean(name = "x")`.
fn is_annotation(content: &str) -> bool {
    let Some(rest) = content.strip_prefix('@') else {
        return false;
    };
    let name = rest.split('(').next().unwrap_or_default();
    let is_name =
        name.starts_with(char::is_alphabetic) && name.chars().all(|letter| letter.is_alphanumeric() || letter == '.');
    is_name && (rest == name || content.ends_with(')'))
}

fn is_log(content: &str) -> bool {
    const LEVELS: &[&str] = &[
        "TRACE", "DEBUG", "INFO", "NOTICE", "WARN", "WARNING", "ERROR", "FATAL", "SEVERE", "CRITICAL",
    ];
    const SHORT_LEVELS: &[&str] = &["dbug: ", "trce: ", "info: ", "warn: ", "fail: ", "crit: "];
    let text = content.trim_start_matches(['[', '(']);
    let level = text
        .split(|letter: char| !letter.is_ascii_alphabetic())
        .next()
        .unwrap_or_default();
    let has_level = LEVELS.contains(&level) && text.len() > level.len() + 1;
    // such as `dbug: Microsoft.AspNetCore.Server[39]`
    let has_source = SHORT_LEVELS.iter().any(|level| content.starts_with(level)) && content.ends_with(']');
    let has_place = content.starts_with("at ") && content.contains('(') && content.ends_with(')')
        || content.starts_with("File \"") && content.contains(", line ");
    let is_cause = ["Caused by: ", "Exception in thread ", "npm ERR!", "fatal: ["]
        .iter()
        .any(|start| content.starts_with(start));
    has_level || content.contains(" => ") || has_source || has_place || is_cause || starts_with_time(text)
}

/// `2026-12-20 05:17`, `2026-12-20T05:17`, `05:17:35` or `Dec 20 05:17:35` with something after it.
fn starts_with_time(text: &str) -> bool {
    let has_form = |text: &str, form: &str| {
        let letters = text.chars().chain(std::iter::repeat('\0'));
        form.chars().zip(letters).all(|(wanted, found)| match wanted {
            '0' => found.is_ascii_digit(),
            'a' => found.is_ascii_alphabetic(),
            ' ' => matches!(found, ' ' | 'T'),
            other => found == other,
        })
    };
    let forms = [
        "0000-00-00 00:00",
        "0000/00/00 00:00",
        "00:00:00",
        "aaa 00 00:00:00",
        "aaa  0 00:00:00",
    ];
    text.len() > 20 && forms.iter().any(|form| has_form(text, form))
}

fn is_markup(content: &str) -> bool {
    let is_name = |text: &str| text.starts_with(|letter: char| letter.is_ascii_alphabetic());
    let Some(rest) = content.strip_prefix('<') else {
        return false;
    };
    let is_tag = is_name(rest) || rest.strip_prefix('/').is_some_and(is_name) || rest.starts_with(['!', '?']);
    // `<your-name>` alone is a placeholder
    let has_more = content.contains("</") || content.contains("/>") || content.contains("=\"") || rest.starts_with('/');
    is_tag && content.ends_with('>') && has_more
}

fn is_shell(content: &str) -> bool {
    const PROGRAMS: &[&str] = &[
        "sudo", "echo", "export", "cd", "docker", "kubectl", "helm", "npm", "pip", "apt-get", "curl", "git", "mkdir",
        "chmod",
    ];
    let starts_with_program = || {
        let word = content.split(' ').next().unwrap_or_default();
        PROGRAMS.contains(&word) && content.len() > word.len()
    };
    let has_prompt = ["]# ", "]$ ", ":~$ ", ":~# "]
        .iter()
        .any(|prompt| content.contains(prompt));
    has_prompt
        || content.starts_with("PS C:")
        || content.starts_with("--")
            && content
                .get(2..)
                .is_some_and(|rest| rest.starts_with(char::is_alphabetic))
        || content.starts_with("$ ")
        || content.starts_with("+ ")
        || content.ends_with(" \\")
        || starts_with_program()
}

/// `name = value` and `[section]`.
fn is_setting(content: &str) -> bool {
    let is_name = |text: &str| !text.is_empty() && (is_word(text) || is_quoted(text));
    let section = content.strip_prefix('[').and_then(|rest| rest.strip_suffix(']'));
    let section = section.map(|rest| rest.trim_matches(['[', ']']));
    let pair = content.split_once('=').map(|(name, _)| name.trim_end());
    section.is_some_and(is_name) || pair.is_some_and(is_name)
}

fn has_foreign_comment(line: &Line) -> bool {
    let content = line.content();
    let is_whole = content.starts_with("//") || content.starts_with("/*");
    is_whole
        || [", //", "{ //", "[ //", "\" //", ", /*"]
            .iter()
            .any(|mark| content.contains(mark))
}

#[cfg(test)]
mod tests {
    use crate::parse;

    #[test]
    fn foreign_texts_are_named_and_get_no_repair() {
        for (text, expected) in [
            (
                "public class A {\n  int x = 1;\n  void f() {\n    g(\"a: b\");\n  }\n}\n",
                "program code",
            ),
            (
                "#!/usr/bin/env python3\nimport yaml\nx = {'a': 1}\nprint(x[\n",
                "program code",
            ),
            (
                "abort: function (text) {\n  always: function () {\n  done: function () {\n",
                "program code",
            ),
            (
                "<!DOCTYPE html>\n<html>\n<p>a: b: c</p>\n</html>\n",
                "a web page or XML",
            ),
            (
                "2026-12-20 05:17:35 INFO start: web: 1\n2026-12-20 05:17:36 ERROR failed: no: 1\n",
                "a log or the output of a program",
            ),
            ("$ docker run web\n$ echo a: b: c\n", "commands for a shell"),
            (
                "[web]\nimage = \"nginx\"\nport = 80\n[db]\nimage = \"x: y: z\"\n",
                "settings in another format, such as TOML or INI",
            ),
            (
                "{\n  // port: the one of the web\n  \"a\": 1\n}\n",
                "JSON with comments, which are written with # in YAML",
            ),
        ] {
            let tree = parse(text);
            assert!(!tree.problems().is_empty(), "{text}");
            assert_eq!(tree.looks_like(), Some(expected), "{text}");
            assert!(tree.repairs().is_empty(), "{text}");
        }
    }

    #[test]
    fn the_start_of_a_large_text_is_enough_for_yaml_only() {
        let log = "2026-12-20 05:17:35 INFO start: web: 1\n";
        let (short, long) = (super::ENOUGH_LINES, 4 * super::ENOUGH_LINES);
        for (start, rest, expected) in [
            ("web: 1\n", log, None),
            (log, "web: 1\n", None),
            (log, log, Some("a log or the output of a program")),
        ] {
            let text = [start.repeat(short), rest.repeat(long)].concat();
            assert_eq!(parse(&text).looks_like(), expected, "{start} {rest}");
        }
        let text = format!("{{\n{}  // why: x\n  \"a\": 1\n}}\n", "  \"a\": 1,\n".repeat(long));
        assert!(parse(&text).looks_like().unwrap().starts_with("JSON with comments"));
    }

    #[test]
    fn yaml_with_a_mistake_is_not_foreign() {
        for text in [
            "web:\n  command: |\n    import x;\n    return 1;\n    if (a) {\n  image: \"nginx\n",
            "$ cat compose.yml\nservices:\n  web:\n    image: nginx\n    ports\n      - 80\n",
            "a: {\n  b: 1\n  c: 2\n}\n",
            "env:\n  - A=1\n  - B=2\n - C=3\n",
            "info:\n  title: x: y\n  version: 1\n",
            "image=nginx\nport: 80\n",
            "final score: 3\nnew players: \"Ann\nteam: red\n",
        ] {
            let tree = parse(text);
            assert!(!tree.problems().is_empty(), "{text}");
            assert_eq!(tree.looks_like(), None, "{text}");
        }
        assert_eq!(parse("<html>\n").looks_like(), None, "a valid text needs no words");
    }
}
