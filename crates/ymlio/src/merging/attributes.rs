//! The lines of a file with attributes of git. They are bytes, because names of files are bytes.

use std::collections::HashMap;

pub(super) const FIRST: &str = "# ymlio merge --install";
pub(super) const LAST: &str = "# end of ymlio merge --install";

/// A rule of somebody that says how git merges some files.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Rule {
    /// The line as it stands in a file that counts for the whole repository.
    pub(super) line: Vec<u8>,
}

/// The lines of ymlio in a file with attributes, and the file without them. Other lines stay byte for byte.
pub(super) fn divide(text: &[u8]) -> (Vec<Vec<u8>>, Vec<u8>) {
    let (mut own, mut others) = (Vec::new(), Vec::new());
    let mut is_own = false;
    for line in text.split_inclusive(|byte| *byte == b'\n') {
        let word = without_break(line);
        is_own |= word == FIRST.as_bytes();
        if is_own {
            own.push(word.to_vec());
        } else {
            others.extend_from_slice(line);
        }
        is_own &= word != LAST.as_bytes();
    }
    (own, others)
}

fn without_break(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// The lines for YAML files, and the rules of others that have to win against them.
pub(super) fn block(rules: &[Rule]) -> Vec<Vec<u8>> {
    let lines = [FIRST, "*.yml merge=ymlio", "*.yaml merge=ymlio"].map(|line| line.as_bytes().to_vec());
    let rules = rules.iter().map(|rule| rule.line.clone());
    lines
        .into_iter()
        .chain(rules)
        .chain([LAST.as_bytes().to_vec()])
        .collect()
}

fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

/// Takes the pattern from the start of a line. It can stand in quotes as a text of C.
fn read_pattern(line: &[u8]) -> Option<(Vec<u8>, &[u8])> {
    let Some(quoted) = line.strip_prefix(b"\"") else {
        let end = line.iter().position(|byte| is_blank(*byte)).unwrap_or(line.len());
        return line
            .split_at_checked(end)
            .map(|(pattern, rest)| (pattern.to_vec(), rest));
    };
    let mut pattern = Vec::new();
    let mut bytes = quoted.iter().copied().enumerate();
    while let Some((place, byte)) = bytes.next() {
        match byte {
            b'"' => return Some((pattern, quoted.get(place + 1..)?)),
            b'\\' => {
                let (_, escape) = bytes.next()?;
                let digits = quoted.get(place + 1..place + 4);
                let number = digits.and_then(|digits| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 8).ok());
                pattern.push(match (escape, number) {
                    (b'0'..=b'3', Some(number)) => {
                        bytes.nth(1)?;
                        number
                    }
                    (b'a', _) => 7,
                    (b'b', _) => 8,
                    (b'f', _) => 12,
                    (b'n', _) => b'\n',
                    (b'r', _) => b'\r',
                    (b't', _) => b'\t',
                    (b'v', _) => 11,
                    (other, _) => other,
                });
            }
            byte => pattern.push(byte),
        }
    }
    None
}

/// The pattern as git reads it at the start of a line.
fn write_pattern(pattern: &[u8]) -> Vec<u8> {
    let is_simple = |byte: &u8| !(is_blank(*byte) || byte.is_ascii_control() || *byte == b'"');
    if pattern.iter().all(is_simple) && !pattern.starts_with(b"#") && !pattern.starts_with(b"[attr]") {
        return pattern.to_vec();
    }
    let mut text = vec![b'"'];
    for byte in pattern {
        match byte {
            b'"' | b'\\' => text.extend([b'\\', *byte]),
            byte if byte.is_ascii_control() => text.extend(format!("\\{byte:03o}").bytes()),
            byte => text.push(*byte),
        }
    }
    text.push(b'"');
    text
}

/// A name without special meaning in a pattern.
fn literal(name: &[u8]) -> Vec<u8> {
    let escaped = name.iter().flat_map(|byte| match byte {
        b'*' | b'?' | b'[' | b'\\' => vec![b'\\', *byte],
        byte => vec![*byte],
    });
    escaped.collect()
}

/// The line that gives one file a value, from the top of the repository.
pub(super) fn line_for_file(file: &[u8], value: &[u8]) -> Vec<u8> {
    let pattern = [b"/".to_vec(), literal(file)].concat();
    [write_pattern(&pattern), b" ".to_vec(), value.to_vec()].concat()
}

/// False if no file with this pattern can be a YAML file.
fn can_be_yaml(pattern: &[u8]) -> bool {
    let last = pattern.rsplit(|byte| *byte == b'/').next().unwrap_or_default();
    let special = last.iter().rposition(|byte| matches!(byte, b'*' | b'?' | b']' | b'\\'));
    let end = special.map_or(last, |special| last.get(special + 1..).unwrap_or_default());
    let is_end_of = |ending: &[u8]| end.ends_with(ending) || special.is_some() && ending.ends_with(end);
    !last.is_empty() && (is_end_of(b".yml") || is_end_of(b".yaml"))
}

/// What other attributes stand for.
pub(super) type Macros = HashMap<Vec<u8>, Vec<Vec<u8>>>;

/// The macros that git knows by itself.
pub(super) fn known_macros() -> Macros {
    let binary = ["-diff", "-merge", "-text"].map(|word| word.as_bytes().to_vec());
    HashMap::from([(b"binary".to_vec(), binary.to_vec())])
}

/// What these attributes say about merging.
fn merge_value(words: &[Vec<u8>], macros: &Macros, depth: usize) -> Option<Vec<u8>> {
    let value = |word: &Vec<u8>| {
        let name = word
            .strip_prefix(b"-")
            .or_else(|| word.strip_prefix(b"!"))
            .unwrap_or(word);
        if name == b"merge" || word.starts_with(b"merge=") {
            return Some(word.clone());
        }
        // a macro of macros of macros is no work of a person
        let inner = macros.get(word).filter(|_| depth < 5)?;
        merge_value(inner, macros, depth + 1)
    };
    words.iter().rev().find_map(value)
}

/// The rules of a file with attributes that say how YAML files are merged. The folder of the file is empty at the top of
/// the repository.
pub(super) fn rules(text: &[u8], folder: &[u8], macros: &mut Macros) -> Vec<Rule> {
    let text = text.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(text);
    let mut rules = Vec::new();
    for line in text.split(|byte| *byte == b'\n') {
        let start = line.iter().position(|byte| !is_blank(*byte)).unwrap_or(line.len());
        let line = line.get(start..).unwrap_or_default();
        if line.is_empty() || line.starts_with(b"#") {
            continue;
        }
        let Some((pattern, rest)) = read_pattern(line) else {
            continue;
        };
        let words = rest.split(|byte| is_blank(*byte)).filter(|word| !word.is_empty());
        let words: Vec<Vec<u8>> = words.map(<[u8]>::to_vec).collect();
        if let Some(name) = pattern.strip_prefix(b"[attr]") {
            macros.insert(name.to_vec(), words);
            continue;
        }
        let Some(value) = merge_value(&words, macros, 0).filter(|_| can_be_yaml(&pattern)) else {
            continue;
        };
        let is_for_yaml = pattern.ends_with(b".yml") || pattern.ends_with(b".yaml");
        let value = match value.as_slice() {
            b"!merge" if is_for_yaml => b"merge=ymlio".to_vec(),
            _ => value,
        };
        let pattern = if folder.is_empty() {
            pattern
        } else {
            let has_place = pattern.contains(&b'/');
            let inner = pattern.strip_prefix(b"/").unwrap_or(&pattern);
            let between: &[u8] = if has_place { b"/" } else { b"/**/" };
            [b"/", literal(folder).as_slice(), between, inner].concat()
        };
        rules.push(Rule {
            line: [write_pattern(&pattern), b" ".to_vec(), value].concat(),
        });
    }
    rules
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(rules: Vec<Rule>) -> Vec<String> {
        let lines = rules.into_iter().map(|rule| String::from_utf8(rule.line).unwrap());
        lines.collect()
    }

    #[test]
    fn own_lines_are_found_and_the_others_stay() {
        let text = format!("*.png binary\r\n{FIRST}\n*.yml merge=ymlio\n{LAST}\n*.txt text");
        let (own, others) = divide(text.as_bytes());
        assert_eq!(
            own,
            [FIRST, "*.yml merge=ymlio", LAST].map(|line| line.as_bytes().to_vec())
        );
        assert_eq!(others, b"*.png binary\r\n*.txt text");
        assert_eq!(divide(b"a\n\xFFb"), (vec![], b"a\n\xFFb".to_vec()));
    }

    #[test]
    fn unusual_names_are_written_as_git_reads_them() {
        for (file, expected) in [
            ("a/b.yml", "/a/b.yml x"),
            ("my file.yml", "\"/my file.yml\" x"),
            ("[x]*.yml", "/\\[x]\\*.yml x"),
            ("a \"b\".yml", "\"/a \\\"b\\\".yml\" x"),
            ("a\nb.yml", "\"/a\\012b.yml\" x"),
        ] {
            assert_eq!(line_for_file(file.as_bytes(), b"x"), expected.as_bytes());
        }
        assert_eq!(line_for_file(b"\xFC.yml", b"x"), b"/\xFC.yml x");
        for pattern in ["a b", "a\"b", "#a", "a\tb\\n", "a\\ b"] {
            let written = write_pattern(pattern.as_bytes());
            assert_eq!(read_pattern(&written).unwrap().0, pattern.as_bytes());
        }
    }

    #[test]
    fn the_rules_about_merging_yaml_are_found() {
        let text = "# a comment\n*.lock.yml -merge\n*.txt merge=union\nsecret*.yaml binary eol=lf\n[attr]mine text merge=x\n\
                    docs/* mine\n\"my file.yml\" merge=union\nfolder/ -merge\n*.md -merge\na.yml !merge\n*.yml text\n* merge\n";
        let mut macros = known_macros();
        assert_eq!(
            shown(rules(text.as_bytes(), b"", &mut macros)),
            [
                "*.lock.yml -merge",
                "secret*.yaml -merge",
                "docs/* merge=x",
                "\"my file.yml\" merge=union",
                "a.yml merge=ymlio",
                "* merge"
            ]
        );
        assert_eq!(
            shown(rules(
                b"*.yml -merge\n/b.yml merge=union\nc/d.yml mine\n",
                b"a[1]",
                &mut macros
            )),
            [
                "/a\\[1]/**/*.yml -merge",
                "/a\\[1]/b.yml merge=union",
                "/a\\[1]/c/d.yml merge=x"
            ]
        );
    }
}
