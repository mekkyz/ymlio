//! Patterns of a schema. They are written for JavaScript.

/// `None` inside if the pattern cannot be read here, so nobody knows what fits.
#[derive(Debug)]
pub(super) struct Pattern(Option<Vec<Part>>);

impl Pattern {
    pub(super) fn is_unread(&self) -> bool {
        self.0.is_none()
    }
}

/// `^(?!a)b` has two parts: `^a` must not fit, and `^b` has to.
#[derive(Debug)]
struct Part {
    #[cfg(feature = "patterns")]
    regex: regex_lite::Regex,
    has_to_fit: bool,
}

#[cfg(not(feature = "patterns"))]
impl Pattern {
    pub(super) fn new(_: &str) -> Pattern {
        Pattern(None)
    }

    pub(super) fn fits(&self, _: &str) -> Option<bool> {
        self.0.as_ref().map(|parts| parts.iter().all(|part| part.has_to_fit))
    }
}

#[cfg(feature = "patterns")]
impl Pattern {
    pub(super) fn new(written: &str) -> Pattern {
        let part = |(pattern, has_to_fit): (String, bool)| {
            let regex = regex_lite::Regex::new(&translated(&pattern)).ok()?;
            Some(Part { regex, has_to_fit })
        };
        Pattern(parts(written).into_iter().map(part).collect())
    }

    pub(super) fn fits(&self, text: &str) -> Option<bool> {
        let fits = |part: &Part| part.regex.is_match(text) == part.has_to_fit;
        self.0.as_ref().map(|parts| parts.iter().all(fits))
    }
}

/// Takes the looks ahead at the start apart, because the library has none.
#[cfg(feature = "patterns")]
fn parts(written: &str) -> Vec<(String, bool)> {
    let mut parts = Vec::new();
    let Some(mut rest) = written.strip_prefix('^') else {
        return vec![(written.into(), true)];
    };
    while let Some(group) = rest.strip_prefix("(?!").or(rest.strip_prefix("(?=")) {
        let Some((ahead, behind)) = group_end(group).and_then(|end| group.split_at_checked(end)) else {
            break;
        };
        parts.push((format!("^(?:{ahead})"), rest.starts_with("(?=")));
        rest = behind.get(1..).unwrap_or_default();
    }
    // in ^(?!a)b|c, the first part is not about c
    if !parts.is_empty() && has_other_way(rest) {
        return vec![(written.into(), true)];
    }
    parts.push((format!("^{rest}"), true));
    parts
}

/// The signs outside of brackets and backslashes, each with the number of open groups in front of it.
#[cfg(feature = "patterns")]
fn signs(pattern: &str) -> impl Iterator<Item = (usize, char, i32)> + '_ {
    let (mut is_escaped, mut is_in_class, mut depth) = (false, false, 0);
    pattern.char_indices().filter_map(move |(at, sign)| {
        let before = depth;
        match sign {
            _ if is_escaped => {
                is_escaped = false;
                return None;
            }
            '\\' => is_escaped = true,
            '[' => is_in_class = true,
            ']' => is_in_class = false,
            '(' if !is_in_class => depth += 1,
            ')' if !is_in_class => depth -= 1,
            _ => {}
        }
        (!is_in_class).then_some((at, sign, before))
    })
}

/// Where the `)` of an open group is.
#[cfg(feature = "patterns")]
fn group_end(group: &str) -> Option<usize> {
    let end = signs(group).find(|(_, sign, depth)| *sign == ')' && *depth == 0);
    end.map(|(at, _, _)| at)
}

#[cfg(feature = "patterns")]
fn has_other_way(pattern: &str) -> bool {
    signs(pattern).any(|(_, sign, depth)| sign == '|' && depth == 0)
}

/// Some signs need a backslash here that they do not need in JavaScript, and the other way round.
#[cfg(feature = "patterns")]
fn translated(written: &str) -> String {
    let mut pattern = String::with_capacity(written.len());
    let mut is_in_class = false;
    let mut rest = written.chars();
    while let Some(sign) = rest.next() {
        match sign {
            '\\' => match rest.next() {
                Some('u') if !rest.as_str().starts_with('{') => {
                    let digits: String = rest.by_ref().take(4).collect();
                    pattern.push_str(&format!("\\x{{{digits}}}"));
                }
                // \cA is Ctrl-A
                Some('c') if rest.as_str().starts_with(|letter: char| letter.is_ascii_alphabetic()) => {
                    let code = rest.next().map_or(0, |letter| u32::from(letter) % 32);
                    pattern.push_str(&format!("\\x{{{code:x}}}"));
                }
                Some(escaped) if escaped.is_ascii_punctuation() && !is_special(escaped) => pattern.push(escaped),
                Some(escaped) => pattern.extend(['\\', escaped]),
                None => pattern.push('\\'),
            },
            '[' if !is_in_class => {
                is_in_class = true;
                pattern.push('[');
                if rest.as_str().starts_with('^') {
                    pattern.extend(rest.next());
                }
            }
            '[' | '&' | '~' if is_in_class => pattern.extend(['\\', sign]),
            ']' if is_in_class => {
                is_in_class = false;
                pattern.push(']');
            }
            '{' if !is_in_class && !is_repetition(rest.as_str()) => pattern.push_str("\\{"),
            _ => pattern.push(sign),
        }
    }
    pattern
}

#[cfg(feature = "patterns")]
fn is_special(sign: char) -> bool {
    matches!(
        sign,
        '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$' | '#' | '&' | '-' | '~'
    )
}

/// What stands behind the `{` of `{2}`, `{2,}` and `{2,5}`.
#[cfg(feature = "patterns")]
fn is_repetition(rest: &str) -> bool {
    let is_number = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    let count = rest.split_once('}').map(|(count, _)| count);
    count.is_some_and(|count| {
        let (least, most) = count.split_once(',').unwrap_or((count, ""));
        !least.is_empty() && is_number(least) && is_number(most)
    })
}

#[cfg(all(test, feature = "patterns"))]
mod tests {
    use super::Pattern;

    #[test]
    fn patterns_of_javascript_are_read() {
        for (pattern, fitting, other) in [
            ("^a*$", "aaa", "ab"),
            ("^\\/x\\-\\_\\:$", "/x-_:", "x"),
            ("^[[&&~]+$", "[&~", "a"),
            ("^[^[]$", "a", "["),
            ("^{{ x }}$", "{{ x }}", "x"),
            ("^a{2,3}$", "aaa", "a"),
            ("^\\u0041$", "A", "u0041"),
            ("^[\\w.-]+$", "a.b-c", "a b"),
            ("^\\$\\{", "${x}", "{"),
            ("^\\cJ$", "\n", "J"),
            ("^(?!meta$).*$", "metal", "meta"),
            ("^(?!@@)[@a-z]+$", "@a", "@@a"),
            ("^(?!a|b)(?=.*[)0-9])[^/]+$", "c1", "a1"),
            ("^(?=[A-Z])(\\w|\\))*$", "Ab)", "ab"),
        ] {
            let read = Pattern::new(pattern);
            assert_eq!(
                (read.fits(fitting), read.fits(other)),
                (Some(true), Some(false)),
                "{pattern}"
            );
        }
    }

    #[test]
    fn a_pattern_that_cannot_be_read_says_nothing() {
        for pattern in ["a(?!x)", "^(?!a)b|c", "^(?!a", "(", "\\p{L}", "(a)\\1"] {
            assert_eq!(Pattern::new(pattern).fits("x"), None, "{pattern}");
        }
    }
}
