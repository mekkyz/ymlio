//! The YAML at the top of a Markdown file, between two lines of `---`.

use crate::lines::{lines, slice, text_start};

/// What is at the top of a Markdown file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Top {
    /// YAML up to this place, where the line that ends it starts.
    Yaml(usize),
    /// The line that ends it is missing.
    NoEnd,
    /// The first line is not `---`.
    Nothing,
}

/// Finds the YAML at the top. Its end is the next line with only `---` or `...`, as in YAML itself.
pub fn top(text: &str) -> Top {
    let start = text_start(text);
    let mut at = start;
    for line in lines(slice(text, start, text.len())) {
        let word = line.trim_end_matches([' ', '\t', '\r', '\n']);
        if at == start && word != "---" {
            return Top::Nothing;
        }
        if at > start && matches!(word, "---" | "...") {
            return Top::Yaml(at);
        }
        at += line.len();
    }
    if at == start { Top::Nothing } else { Top::NoEnd }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_end_is_the_next_line_with_only_three_dashes_or_dots() {
        let tops = [
            "",
            "a: 1\n",
            "# c\n\n",
            "a: |\n  ---\n  x\n",
            "a: --- x\n--- x\n....\n----\n",
        ];
        let below = [
            "",
            "\n",
            "\n# Title\n",
            "\n---\na: 2\n---\n",
            "\n...\n",
            "\n{% raw %}\n\ta: [\n",
        ];
        for first in ["---", "--- ", "---\t "] {
            for end in ["---", "---  ", "...", "...\t"] {
                for (yaml, rest) in tops.iter().flat_map(|yaml| below.map(|rest| (yaml, rest))) {
                    let (above, page) = (format!("{first}\n{yaml}"), format!("{end}{rest}"));
                    let with_breaks = |text: &str, newline| text.replace('\n', newline);
                    for newline in ["\n", "\r\n", "\r"] {
                        for mark in ["", "\u{FEFF}"] {
                            let above = mark.to_string() + &with_breaks(&above, newline);
                            let whole = above.clone() + &with_breaks(&page, newline);
                            assert_eq!(top(&whole), Top::Yaml(above.len()), "{whole:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_text_without_the_two_lines_has_no_yaml_at_the_top() {
        for text in [
            "",
            "\u{FEFF}",
            "\n---\na: 1\n---\n",
            " ---\n---\n",
            "----\n---\n",
            "--- # c\n---\n",
            "a: 1\n---\n",
        ] {
            assert_eq!(top(text), Top::Nothing, "{text:?}");
        }
        for text in ["---", "---\n", "\u{FEFF}---\r\na: 1\r\n", "---\na: 1\n --- \n--- # c\n"] {
            assert_eq!(top(text), Top::NoEnd, "{text:?}");
        }
    }
}
