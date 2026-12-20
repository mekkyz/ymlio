//! Finding entries by the words in their names, their values and their comments.

use super::outline::{EntryId, Outline};
use std::collections::BTreeSet;
use std::ops::Range;

/// Where the words of a search stand in a text. Upper and lower case only count if a word has an upper one.
pub(super) fn hits(text: &str, words: &[String]) -> Vec<Range<usize>> {
    let mut found: Vec<_> = words.iter().flat_map(|word| places_of(text, word)).collect();
    found.sort_by_key(|place| place.start);
    found
}

fn places_of<'text>(text: &'text str, word: &'text str) -> impl Iterator<Item = Range<usize>> + 'text {
    let is_exact = word.chars().any(char::is_uppercase);
    let mut at = 0;
    std::iter::from_fn(move || {
        while !word.is_empty() {
            let rest = text.get(at..).filter(|rest| !rest.is_empty())?;
            let length = if is_exact {
                rest.starts_with(word).then_some(word.len())
            } else {
                length_of_start(rest, word)
            };
            let start = at;
            if let Some(length) = length {
                at += length;
                return Some(start..at);
            }
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
        None
    })
}

/// How long the word is at the start of a text. Some letters need more bytes in upper case.
fn length_of_start(text: &str, word: &str) -> Option<usize> {
    let mut letters = text.char_indices();
    for wanted in word.chars() {
        let (_, letter) = letters.next()?;
        let is_same = letter == wanted || letter.to_lowercase().eq(wanted.to_lowercase());
        if !is_same {
            return None;
        }
    }
    Some(letters.next().map_or(text.len(), |(at, _)| at))
}

/// True if a word is somewhere in a text. Faster than looking for all places, because most texts do not have it.
pub(super) fn has(text: &str, word: &str) -> bool {
    if word.chars().any(char::is_uppercase) {
        return text.contains(word);
    }
    if !word.is_ascii() {
        return places_of(text, word).next().is_some();
    }
    let (text, word) = (text.as_bytes(), word.as_bytes());
    let Some(first) = word.first() else { return true };
    let is_here = |piece: &[u8]| {
        piece.first().is_some_and(|letter| letter.eq_ignore_ascii_case(first)) && piece.eq_ignore_ascii_case(word)
    };
    text.windows(word.len()).any(is_here)
}

pub(super) fn words_of(typed: &str) -> Vec<String> {
    typed.split_whitespace().map(String::from).collect()
}

/// What a search has found, in the order of the file.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct Found {
    pub(super) entries: Vec<EntryId>,
    /// The one to show first: a name or a value counts more than a comment.
    pub(super) first: Option<EntryId>,
}

/// All entries that have the words on their path or in their value, at least one of them at the entry itself. A comment
/// with all words leads to the entry that it belongs to.
pub(super) fn find(outline: &Outline, words: &[String]) -> Found {
    const MOST_WORDS: usize = 32;
    let words = words.get(..MOST_WORDS).unwrap_or(words);
    if words.is_empty() {
        return Found::default();
    }
    let all = u32::MAX >> (MOST_WORDS - words.len());
    let mut on_the_way: Vec<u32> = Vec::with_capacity(outline.entries.len());
    let mut found = BTreeSet::new();
    for (id, entry) in outline.entries.iter().enumerate() {
        let above = entry
            .parent
            .and_then(|parent| on_the_way.get(parent))
            .copied()
            .unwrap_or(0);
        let (mut in_name, mut in_value) = (0, 0);
        for (number, word) in words.iter().enumerate() {
            in_name |= u32::from(has(&entry.name, word)) << number;
            in_value |= u32::from(has(&entry.text, word)) << number;
        }
        on_the_way.push(above | in_name);
        let is_found = in_name | in_value != 0 && above | in_name | in_value == all;
        if is_found && !outline.is_hidden(id) {
            found.insert(id);
        }
    }
    let first = found.first().copied();
    for comment in outline.comments() {
        let text = outline.text.get(comment.clone()).unwrap_or_default();
        if words.iter().all(|word| has(text, word)) {
            found.extend(entry_of_comment(outline, comment.start));
        }
    }
    Found {
        first: first.or(found.first().copied()),
        entries: found.into_iter().collect(),
    }
}

/// The comment with the words of a search, if they are only there and not in the name or the value of the entry.
pub(super) fn comment_of(outline: &Outline, id: EntryId, words: &[String]) -> Option<String> {
    let entry = outline.entry(id);
    if words.is_empty()
        || words
            .iter()
            .any(|word| has(&entry.name, word) || has(&entry.text, word))
    {
        return None;
    }
    let mut comments = outline
        .comments()
        .filter_map(|comment| Some((comment.start, outline.text.get(comment)?)));
    let is_it = |(start, text): &(usize, &str)| {
        words.iter().all(|word| has(text, word)) && entry_of_comment(outline, *start) == Some(id)
    };
    comments.find(is_it).map(|(_, text)| text.trim_end().to_string())
}

/// A comment belongs to the entry beside it, or to the next one below it.
fn entry_of_comment(outline: &Outline, at: usize) -> Option<EntryId> {
    let line = outline.line_of(at);
    let before = outline.text.get(outline.line_start(line)..at).unwrap_or_default();
    if !before.trim().is_empty() {
        return outline.at_line(line);
    }
    let next = outline.entries.partition_point(|entry| entry.start() < at);
    let next = (next..outline.entries.len()).find(|id| !outline.is_hidden(*id));
    next.or_else(|| outline.at_line(line))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ymlio_core::parse;

    fn found(text: &str, typed: &str) -> Vec<String> {
        let outline = Outline::new(&parse(text));
        find(&outline, &words_of(typed))
            .entries
            .into_iter()
            .map(|id| outline.path_for_people(id))
            .collect()
    }

    #[test]
    fn words_are_marked_where_they_stand() {
        let marks = |text: &str, typed: &str| {
            hits(text, &words_of(typed))
                .into_iter()
                .map(|place| text.get(place).unwrap().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(marks("Web web WEB", "web"), ["Web", "web", "WEB"]);
        assert_eq!(marks("Web web WEB", "Web"), ["Web"]);
        assert_eq!(marks("nginx:1.27", "27 ng"), ["ng", "27"]);
        assert_eq!(marks("GRÖSSE größe", "grö"), ["GRÖ", "grö"]);
        assert!(marks("abc", "x").is_empty());
        assert!(hits("abc", &[String::new()]).is_empty());
    }

    #[test]
    fn a_word_is_in_a_text() {
        for (text, word, expected) in [
            ("Nginx", "ngin", true),
            ("nginx", "Ngin", false),
            ("", "a", false),
            ("a", "", true),
            ("x Ä", "ä", true),
            ("ab", "abc", false),
        ] {
            assert_eq!(has(text, word), expected, "{text} {word}");
        }
    }

    #[test]
    fn names_values_and_comments_are_found() {
        let text = "# the shop\nname: demo\nservices:\n  web: # public\n    image: nginx\n    # keep in step\n    port: 80\n  db:\n    image: postgres\n";
        for (typed, expected) in [
            ("image", vec!["services.web.image", "services.db.image"]),
            ("web image", vec!["services.web.image"]),
            ("postgres", vec!["services.db.image"]),
            ("db postgres", vec!["services.db.image"]),
            ("80", vec!["services.web.port"]),
            ("keep step", vec!["services.web.port"]),
            ("public", vec!["services.web"]),
            ("shop", vec!["name"]),
            ("nothing", vec![]),
            ("", vec![]),
        ] {
            assert_eq!(found(text, typed), expected, "{typed}");
        }
        let outline = Outline::new(&parse("a: 1 # the web\nweb: 2\n"));
        let found = find(&outline, &words_of("web"));
        assert_eq!((found.entries, found.first), (vec![1, 2], Some(2)));
    }
}
