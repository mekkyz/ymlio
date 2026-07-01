//! A small text for each rule of YAML, with events in the notation of the official test suite.
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "a test may panic"
)]

#[path = "../examples/locate/events.rs"]
mod events;

use confq_core::second_opinion::{self, SecondOpinion};
use confq_core::{Options, parse, parse_with};

/// Without the events for the stream and for a single document.
fn events_of(text: &str) -> String {
    for is_strict in [false, true] {
        let options = Options {
            is_strict,
            ..Options::default()
        };
        let tree = parse_with(text, options);
        assert_eq!(tree.problems(), [], "{text:?}");
        assert!(tree.is_covered(), "{text:?}");
    }
    let tree = parse(text);
    let opinion = second_opinion::ask(&tree).unwrap_or_else(|problem| panic!("{text:?}: {problem}"));
    assert!(
        matches!(opinion, SecondOpinion::Agrees | SecondOpinion::NotAsked),
        "{text:?}: {opinion:?}"
    );
    let events = events::events(&tree).replace('\n', " ");
    let events = events.trim_start_matches("+STR ").trim_end_matches(" -STR ");
    let one = events.strip_prefix("+DOC ").filter(|events| !events.starts_with("---"));
    let one = one.and_then(|events| events.strip_suffix(" -DOC"));
    one.filter(|_| tree.documents().len() == 1)
        .unwrap_or(events)
        .to_string()
}

#[test]
fn rules_for_maps_and_lists() {
    for (rule, text, expected) in [
        ("a value can be alone", "a b", "=VAL :a b"),
        (
            "a list may start in the column of its key",
            "a:\n- b\n- c\nd: e",
            "+MAP =VAL :a +SEQ =VAL :b =VAL :c -SEQ =VAL :d =VAL :e -MAP",
        ),
        (
            "a list may start on the line of a dash",
            "- - a\n  - b\n- c",
            "+SEQ +SEQ =VAL :a =VAL :b -SEQ =VAL :c -SEQ",
        ),
        (
            "a map may start on the line of a dash",
            "- a: b\n  c: d",
            "+SEQ +MAP =VAL :a =VAL :b =VAL :c =VAL :d -MAP -SEQ",
        ),
        (
            "values may be missing",
            "a:\nb:\n- \n-",
            "+MAP =VAL :a =VAL : =VAL :b +SEQ =VAL : =VAL : -SEQ -MAP",
        ),
        ("keys may be missing", ": a", "+MAP =VAL : =VAL :a -MAP"),
        (
            "a question mark starts a key",
            "? a\n: b\n? c\n? - d\n: - e",
            "+MAP =VAL :a =VAL :b =VAL :c =VAL : +SEQ =VAL :d -SEQ +SEQ =VAL :e -SEQ -MAP",
        ),
        (
            "a list can be a key",
            "[a, b]: c",
            "+MAP +SEQ [] =VAL :a =VAL :b -SEQ =VAL :c -MAP",
        ),
        (
            "blanks may come before a colon",
            "a  : b\n\"c\"\t: d",
            "+MAP =VAL :a =VAL :b =VAL \"c =VAL :d -MAP",
        ),
        (
            "empty lines and comments change nothing",
            "a:\n\n  # c\n\n  b: c\n# d\n",
            "+MAP =VAL :a +MAP =VAL :b =VAL :c -MAP -MAP",
        ),
        (
            "each level may have its own number of spaces",
            "a:\n   b: c\nd:\n e: f",
            "+MAP =VAL :a +MAP =VAL :b =VAL :c -MAP =VAL :d +MAP =VAL :e =VAL :f -MAP -MAP",
        ),
        (
            "Windows and old Macs end lines in their own way",
            "a: b\r\nc: d\re: f",
            "+MAP =VAL :a =VAL :b =VAL :c =VAL :d =VAL :e =VAL :f -MAP",
        ),
        (
            "tabs are allowed where they are not indentation",
            "a:\tb\t# c\nd\t:\te",
            "+MAP =VAL :a =VAL :b =VAL :d =VAL :e -MAP",
        ),
    ] {
        assert_eq!(events_of(text), expected, "{rule}");
    }
}

#[test]
fn rules_for_brackets() {
    for (rule, text, expected) in [
        (
            "lists and maps can be empty",
            "[[], {}]",
            "+SEQ [] +SEQ [] -SEQ +MAP {} -MAP -SEQ",
        ),
        (
            "a comma may be at the end",
            "[a, {b: c, }, ]",
            "+SEQ [] =VAL :a +MAP {} =VAL :b =VAL :c -MAP -SEQ",
        ),
        (
            "a pair in a list needs no braces",
            "[a: b, c]",
            "+SEQ [] +MAP {} =VAL :a =VAL :b -MAP =VAL :c -SEQ",
        ),
        (
            "a pair in a list may have no key",
            "[: a, ? b : c]",
            "+SEQ [] +MAP {} =VAL : =VAL :a -MAP +MAP {} =VAL :b =VAL :c -MAP -SEQ",
        ),
        (
            "keys in braces may have no value",
            "{a, b: , ? c}",
            "+MAP {} =VAL :a =VAL : =VAL :b =VAL : =VAL :c =VAL : -MAP",
        ),
        (
            "after a quote the value may follow at once",
            "{\"a\":b, 'c':[d]}",
            "+MAP {} =VAL \"a =VAL :b =VAL 'c +SEQ [] =VAL :d -SEQ -MAP",
        ),
        (
            "a colon without a space belongs to the text",
            "[a:b, http://c, d::e]",
            "+SEQ [] =VAL :a:b =VAL :http://c =VAL :d::e -SEQ",
        ),
        (
            "lines may end anywhere",
            "[a,\n b\n , {c:\n d}\n ]",
            "+SEQ [] =VAL :a =VAL :b +MAP {} =VAL :c =VAL :d -MAP -SEQ",
        ),
        (
            "comments may be inside",
            "[ # a\n b, # c\n d]",
            "+SEQ [] =VAL :b =VAL :d -SEQ",
        ),
        (
            "outside of brackets they are text",
            "a[0]: b{c},d",
            "+MAP =VAL :a[0] =VAL :b{c},d -MAP",
        ),
    ] {
        assert_eq!(events_of(text), expected, "{rule}");
    }
}

#[test]
fn rules_for_single_values() {
    for (rule, text, expected) in [
        ("lines of a plain text are joined", "a\n b\n\n c", "=VAL :a b\\nc"),
        ("a # needs a blank before it", "a#b #c", "=VAL :a#b"),
        (
            "a colon needs a blank after it",
            "a: b:c:d",
            "+MAP =VAL :a =VAL :b:c:d -MAP",
        ),
        (
            "marks may be inside a text",
            "a: b - c ? d | e > f & g * h ! i % j @ k",
            "+MAP =VAL :a =VAL :b - c ? d | e > f & g * h ! i % j @ k -MAP",
        ),
        (
            "a dash without a blank starts a text",
            "- -a\n- ---b",
            "+SEQ =VAL :-a =VAL :---b -SEQ",
        ),
        ("two single quotes are one", "'it''s'", "=VAL 'it's"),
        ("a backslash means nothing in single quotes", "'a\\n'", "=VAL 'a\\\\n"),
        (
            "escapes are read in double quotes",
            "\"\\x41\\u0042\\U00000043\\t\\\"\\/\\\\\"",
            "=VAL \"ABC\\t\"/\\\\",
        ),
        ("a backslash at the end joins two lines", "\"a\\\n  b\"", "=VAL \"ab"),
        ("a # in quotes is not a comment", "'a #b'", "=VAL 'a #b"),
        (
            "text below a bar keeps its lines",
            "|\n a\n  b\n\n c\n",
            "=VAL |a\\n b\\n\\nc\\n",
        ),
        (
            "text below a > is joined",
            ">\n a\n b\n\n c\n  d\n e\n",
            "=VAL >a b\\nc\\n d\\ne\\n",
        ),
        ("a minus cuts the last line break off", "|-\n a\n\n", "=VAL |a"),
        ("a plus keeps all line breaks", "|+\n a\n\n", "=VAL |a\\n\\n"),
        (
            "a line break of YAML 1.1 is text in quotes",
            "\"a\n \u{85} b\n\n \u{2028}\"",
            "=VAL \"a \u{85} b\\n\u{2028}",
        ),
        (
            "a line break of YAML 1.1 is text without quotes",
            "a \u{85} b\n\u{2029}",
            "=VAL :a \u{85} b \u{2029}",
        ),
        ("a number gives the indentation", "|1-\n  a", "=VAL | a"),
        ("number and ending may change places", "|-1\n  a", "=VAL | a"),
        (
            "a comment may follow the bar",
            "a: | # b\n c\n",
            "+MAP =VAL :a =VAL |c\\n -MAP",
        ),
        ("a # in the text is not a comment", "|\n # a\n b\n", "=VAL |# a\\nb\\n"),
        (
            "less indentation ends the text",
            "a: |\n  b\n # c\nd: e",
            "+MAP =VAL :a =VAL |b\\n =VAL :d =VAL :e -MAP",
        ),
        (
            "a text can be empty",
            "a: |\nb: >-\n",
            "+MAP =VAL :a =VAL | =VAL :b =VAL > -MAP",
        ),
    ] {
        assert_eq!(events_of(text), expected, "{rule}");
    }
}

#[test]
fn rules_for_names_tags_and_documents() {
    for (rule, text, expected) in [
        (
            "an anchor names a value",
            "a: &b c\nd: *b",
            "+MAP =VAL :a =VAL &b :c =VAL :d =ALI *b -MAP",
        ),
        (
            "an anchor before a key names the key",
            "&a b: c",
            "+MAP =VAL &a :b =VAL :c -MAP",
        ),
        (
            "an anchor on its own line names the map",
            "&a\nb: c",
            "+MAP &a =VAL :b =VAL :c -MAP",
        ),
        (
            "an alias can be a key",
            "&a b: c\n*a : d",
            "+MAP =VAL &a :b =VAL :c =ALI *a =VAL :d -MAP",
        ),
        (
            "tag and anchor may change places",
            "- !!str &a b\n- &c !!int 1",
            "+SEQ =VAL &a <tag:yaml.org,2002:str> :b =VAL &c <tag:yaml.org,2002:int> :1 -SEQ",
        ),
        (
            "tags can be short or long",
            "- !a b\n- !<tag:c> d\n- ! e",
            "+SEQ =VAL <!a> :b =VAL <tag:c> :d =VAL <!> :e -SEQ",
        ),
        (
            "names and tags may come before nothing",
            "a: !!null\nb: &c",
            "+MAP =VAL :a =VAL <tag:yaml.org,2002:null> : =VAL :b =VAL &c : -MAP",
        ),
        (
            "%TAG gives a tag a short form",
            "%TAG !a! tag:b,\n---\n!a!c d",
            "+DOC --- =VAL <tag:b,c> :d -DOC",
        ),
        (
            "a text can have several documents",
            "a\n---\nb\n...\n---\n",
            "+DOC =VAL :a -DOC +DOC --- =VAL :b -DOC ... +DOC --- =VAL : -DOC",
        ),
        (
            "a value may follow the three dashes",
            "--- a\n--- |\n b\n",
            "+DOC --- =VAL :a -DOC +DOC --- =VAL |b\\n -DOC",
        ),
        (
            "three dots end a document",
            "a\n... # b\nc",
            "+DOC =VAL :a -DOC ... +DOC =VAL :c -DOC",
        ),
        ("marks at the start of the text are skipped", "\u{FEFF}a", "=VAL :a"),
        (
            "a later anchor with the same name counts",
            "[&a 1, *a, &a 2, *a]",
            "+SEQ [] =VAL &a :1 =ALI *a =VAL &a :2 =ALI *a -SEQ",
        ),
        (
            "%YAML is allowed for all versions of YAML 1",
            "%YAML 1.1\n---\na",
            "+DOC --- =VAL :a -DOC",
        ),
        (
            "other lines with % are skipped",
            "%FOO bar\n---\na",
            "+DOC --- =VAL :a -DOC",
        ),
    ] {
        assert_eq!(events_of(text), expected, "{rule}");
    }
}

#[test]
fn what_the_rules_forbid() {
    for (text, code, line, column) in [
        ("[a, |\n b]", "block-text-in-brackets", 1, 5),
        ("a\n# b\n%TAG ! b\n---\n", "directive-without-end", 3, 1),
        ("%YAML 1.2\n%YAML 1.2\n---\n", "double-directive", 2, 1),
        ("%TAG ! a\n%TAG ! b\n---\n", "double-directive", 2, 1),
        ("a: 1\n&b\nc: 2", "missing-key", 2, 3),
        ("a: 1\n&b", "missing-key", 2, 3),
        ("a: !<b>c", "missing-space", 1, 8),
        ("&a ? b", "property-before-key", 1, 1),
        ("&a - b", "property-before-list", 1, 1),
        ("a\n... b", "text-after-mark", 2, 5),
        ("!a !b c", "two-tags", 1, 4),
        ("a: 1\n? b\n- c", "unexpected-dash", 3, 1),
        ("[-]", "unexpected-character", 1, 2),
        ("a: *b,c", "wrong-alias", 1, 6),
        ("%YAML\n---\n", "wrong-directive", 1, 1),
        ("%TAG a b\n---\n", "wrong-directive", 1, 1),
        ("%\n---\n", "wrong-directive", 1, 1),
        ("// a\nb: c\n", "foreign-comment", 1, 1),
    ] {
        let tree = parse(text);
        let found = tree.problems().first().unwrap_or_else(|| panic!("{text:?} is read"));
        let place = found.place.unwrap();
        assert_eq!((found.code, place.line, place.column), (code, line, column), "{text:?}");
    }
    let long = format!("{}: 1", "a".repeat(1025));
    for (text, code) in [
        ("!größe a", "letter-in-tag"),
        ("!<größe> a", "letter-in-tag"),
        ("!<a|b> a", "letter-in-tag"),
        (long.as_str(), "long-key"),
    ] {
        assert_eq!(parse(text).valid().unwrap().remarks()[0].code, code);
        let strict = Options {
            is_strict: true,
            ..Options::default()
        };
        assert_eq!(parse_with(text, strict).problems()[0].code, code);
    }
}
