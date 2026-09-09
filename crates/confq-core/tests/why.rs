//! Explanations of values, tested through the public interface.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a test may panic")]

use confq_core::lint::Rule;
use confq_core::why::{Way, Why, why};
use confq_core::{Tree, parse};

fn ask(text: &str, path: &str) -> Why {
    why(&parse(text).valid().unwrap(), 0, &path.parse().unwrap()).unwrap()
}

fn lines(text: &str, path: &str) -> Vec<String> {
    ask(text, path)
        .to_string()
        .lines()
        .map(|line| line.trim().to_string())
        .collect()
}

fn readers(text: &str, path: &str) -> Vec<String> {
    let readers = ask(text, path).readers;
    let shown = readers
        .iter()
        .map(|reader| format!("{}: {}", reader.programs, reader.reads));
    shown.collect()
}

#[test]
fn each_group_of_programs_says_what_it_reads() {
    for (value, expected) in [
        (
            "no",
            vec![
                "YAML 1.1 (PyYAML, Ansible, Ruby): false",
                "YAML 1.2 (npm yaml): the text \"no\"",
            ],
        ),
        (
            "010",
            vec![
                "YAML 1.1 (PyYAML, Ansible, Ruby): the number 8",
                "YAML 1.2 (npm yaml): the number 10",
            ],
        ),
        (
            "1e3",
            vec![
                "YAML 1.1 (PyYAML, Ansible, Ruby): the text \"1e3\"",
                "YAML 1.2 (npm yaml): the number 1000",
            ],
        ),
        (
            "2001-12-14",
            vec![
                "YAML 1.1 (PyYAML, Ansible, Ruby): a date",
                "YAML 1.2 (npm yaml): the text \"2001-12-14\"",
            ],
        ),
        (
            "y",
            vec!["some programs with YAML 1.1: true", "all others: the text \"y\""],
        ),
        (
            "22:22",
            vec![
                "YAML 1.1 (PyYAML, Ansible): the number 1342",
                "Ruby: the number 80520",
                "YAML 1.2 (npm yaml): the text \"22:22\"",
            ],
        ),
        (
            "12:30:00",
            vec![
                "YAML 1.1 (PyYAML, Ansible, Ruby): the number 45000",
                "YAML 1.2 (npm yaml): the text \"12:30:00\"",
            ],
        ),
        (
            "01:30",
            vec![
                "some programs with YAML 1.1: the number 90",
                "Ruby: the number 5400",
                "all others: the text \"01:30\"",
            ],
        ),
        ("\"no\"", vec!["every program: the text \"no\""]),
        ("3.10", vec!["every program: the number 3.1"]),
        ("1.5e+300", vec!["every program: the number 1.5e300"]),
        ("~", vec!["every program: nothing (null)"]),
        ("", vec!["every program: nothing (null)"]),
        ("True", vec!["every program: true"]),
        ("{a: 1}", vec!["every program: a map with 1 key"]),
        ("[1, 2]", vec!["every program: a list with 2 items"]),
        ("!!str no", vec!["every program: the text \"no\""]),
        ("!!int '7'", vec!["every program: \"7\" as int, because of its tag"]),
        ("!Ref web", vec!["only programs that know its tag: \"web\""]),
        ("\"a\\tb\"", vec!["every program: the text \"a\\tb\""]),
    ] {
        assert_eq!(readers(&format!("k: {value}\n"), "k"), expected, "{value}");
    }
}

const SHARED: &str = "\
x-base: &base
  debug: no
  level: 1
more: &more {level: 2, color: red}
web:
  <<: [*base, *more]
  level: 3
db:
  <<: *base
copy: *more
";

#[test]
fn maps_say_how_many_keys_programs_find() {
    let text = "base: &base\n  restart: x\n  environment: {A: 1}\nmore: &more {<<: *base, port: 1}\nweb:\n  <<: [*more, *base]\n  \
                image: x\n  environment: {B: 1}\nplay: {{ image }}\n";
    for (path, expected) in [
        ("base", vec!["every program: a map with 2 keys"]),
        (
            "web",
            vec![
                "most programs: a map with 4 keys, 2 of them through << on line 6",
                "js-yaml 5 and npm yaml without an option: a map with 3 keys, because << is a normal key there",
            ],
        ),
        (
            "play",
            vec![
                "YAML 1.1 (PyYAML, Ansible, Ruby): an error, because the key of this map is a map",
                "YAML 1.2 (npm yaml): a map in a map",
                "Write \"{{ image }}\" in quotes.",
            ],
        ),
    ] {
        let said = lines(text, path);
        for line in &expected {
            assert!(said.iter().any(|said| said.trim() == *line), "{path}: {said:?}");
        }
    }
}

#[test]
fn a_merge_key_is_a_normal_key_for_some_programs() {
    let text = "base: &base {port: 80, debug: no, last: y, env: {A: 1}}\nweb: &web\n  <<: *base\n  image: x\n\
                list:\n  <<: [*base]\ncopy: *web\n";
    let no_key = "js-yaml 5 and npm yaml without an option: no such key, because << is a normal key there";
    for (path, expected) in [
        ("web.port", vec!["most programs: the number 80", no_key]),
        ("web.env.A", vec!["most programs: the number 1", no_key]),
        ("list.port", vec!["most programs: the number 80", no_key]),
        ("copy.port", vec!["most programs: the number 80", no_key]),
        (
            "web.debug",
            vec![
                "YAML 1.1 (PyYAML, Ansible, Ruby): false",
                "YAML 1.2 (npm yaml with merge: true): the text \"no\"",
                no_key,
            ],
        ),
        (
            "web.last",
            vec![
                "some programs with YAML 1.1: true",
                "most others: the text \"y\"",
                no_key,
            ],
        ),
        (
            "copy",
            vec![
                "most programs: a map with 5 keys, 4 of them through << on line 3",
                "js-yaml 5 and npm yaml without an option: a map with 2 keys, because << is a normal key there",
            ],
        ),
        ("web.image", vec!["every program: the text \"x\""]),
        ("copy.image", vec!["every program: the text \"x\""]),
        ("base.port", vec!["every program: the number 80"]),
        ("web.<<.port", vec!["every program: the number 80"]),
    ] {
        assert_eq!(readers(text, path), expected, "{path}");
    }
}

#[test]
fn a_merge_key_with_a_tag_is_no_normal_key() {
    let text = "base: &base {port: 80, debug: no}\nweb:\n  !!merge <<: *base\n  image: x\n";
    let error = "js-yaml 5: an error, because it does not know the tag !!merge";
    for (path, expected) in [
        ("web.port", vec!["most programs: the number 80", error]),
        (
            "web.debug",
            vec![
                "YAML 1.1 (PyYAML, Ansible, Ruby): false",
                "YAML 1.2 (npm yaml): the text \"no\"",
                error,
            ],
        ),
        (
            "web",
            vec![
                "most programs: a map with 3 keys, 2 of them through << on line 3",
                error,
            ],
        ),
    ] {
        assert_eq!(readers(text, path), expected, "{path}");
    }
}

#[test]
fn programs_disagree_about_several_merge_keys_in_one_map() {
    let text = "a: &a {tag: \"1\"}\nb: &b {tag: \"2\"}\nweb:\n  <<: *a\n  <<: *b\n  own: x\nlast: {<<: {<<: *a, <<: *b, <<: *a, c: 3}}\n";
    let others =
        |lines: &str| format!("all others: another value or an error, because << is there more than once, on {lines}");
    for (path, expected) in [
        (
            "web.tag",
            ["some programs: the text \"1\"".into(), others("lines 4 and 5")],
        ),
        (
            "web",
            [
                "some programs: a map with 2 keys, 1 of them through << on line 4".into(),
                others("lines 4 and 5"),
            ],
        ),
        ("last.tag", ["some programs: the text \"1\"".into(), others("line 7")]),
    ] {
        assert_eq!(readers(text, path), expected, "{path}");
    }
    assert_eq!(readers(text, "web.own"), ["every program: the text \"x\""]);
    assert_eq!(readers(text, "last.c")[0], "most programs: the number 3");
    // no name, because PyYAML and Ruby take the value of the second one
    let text =
        "a: &a {x: no, y: 010, z: 22:22}\nb: &b {x: yes, y: 5, z: 1}\nc: &c\n  <<: *a\n  <<: *b\nweb: {<<: *c}\n";
    for (path, expected) in [
        ("c.x", "the text \"no\" or false"),
        ("c.y", "the number 10 or the number 8"),
        ("web.z", "the text \"22:22\" or the number 80520 or the number 1342"),
        ("web", "a map with 3 keys, 3 of them through << on line 6"),
    ] {
        let expected = [format!("some programs: {expected}"), others("lines 4 and 5")];
        assert_eq!(readers(text, path), expected, "{path}");
    }
}

#[test]
fn a_template_can_have_a_merge_key_for_each_case() {
    let text = "a: &a {x: 1}\nb: &b {x: {{ .Values.x }}}\nweb:\n  {{- if .Values.b }}\n  <<: *a\n  {{- else }}\n  <<: *b\n  {{- end }}\n";
    let no_key = "js-yaml 5 and npm yaml without an option: no such key, because << is a normal key there";
    assert_eq!(readers(text, "web.x"), ["most programs: the number 1", no_key]);
}

#[test]
fn the_way_of_a_value_has_lines() {
    assert_eq!(
        lines(SHARED, "web.debug"),
        [
            "web.debug: no",
            "line 2, column 10",
            "YAML 1.1 (PyYAML, Ansible, Ruby): false",
            "YAML 1.2 (npm yaml with merge: true): the text \"no\"",
            "js-yaml 5 and npm yaml without an option: no such key, because << is a normal key there",
            "comes from &base on line 1, through << on line 6",
            "&base is used on line 9 too, so a change here changes it there",
            "Write \"no\" in quotes if it is a text, or false if it is a switch.",
        ]
    );
    let own = ask(SHARED, "web.level");
    assert!(own.way.is_empty());
    assert_eq!(own.hidden.iter().map(|place| place.line).collect::<Vec<_>>(), [3, 4]);
    let level = ask(SHARED, "x-base.level");
    assert_eq!(
        level.shared[0]
            .places
            .iter()
            .map(|place| place.line)
            .collect::<Vec<_>>(),
        [9],
        "web has its own level"
    );
    assert!(
        ask(SHARED, "more.level").shared[0]
            .places
            .iter()
            .all(|place| place.line == 10)
    );
    let in_key = ask("base: &base {a: 1}\nl: [<<]\n*base : 1\n", "base.a");
    assert_eq!(
        in_key.shared[0]
            .places
            .iter()
            .map(|place| place.line)
            .collect::<Vec<_>>(),
        [3]
    );
    let copied = ask(SHARED, "copy.color");
    assert_eq!(
        (copied.way[0].way, copied.way[0].place.line, copied.way[0].target.line),
        (Way::Alias, 10, 4)
    );
    assert_eq!(
        copied.shared[0]
            .places
            .iter()
            .map(|place| place.line)
            .collect::<Vec<_>>(),
        [6]
    );
    let whole = ask(SHARED, "copy");
    assert_eq!((whole.way.len(), whole.place.line), (1, 4));
    let root = lines(SHARED, "");
    assert_eq!(
        root[..3],
        [
            "the whole document",
            "line 1, column 1",
            "every program: a map with 5 keys"
        ]
    );
}

#[test]
fn many_places_are_found_in_one_walk() {
    let start = std::time::Instant::now();
    let keys: String = (0..60_000).map(|number| format!("k{number}: *base\n")).collect();
    let why = ask(
        &format!(
            "base: &base {{a: 1}}\n{keys}merged:\n  <<: [{}]\n",
            "*base, ".repeat(60_000)
        ),
        "base.a",
    );
    assert_eq!(why.shared[0].places.len(), 120_000);
    assert!(start.elapsed().as_secs() < 20);
}

#[test]
fn merge_keys_in_merge_keys_are_followed() {
    let text = "a: &a {one: 1}\nb: &b\n  <<: *a\n  two: 2\nc:\n  <<: *b\nd: {<<: {<<: *a, two: 3}}\n";
    let hops = |path: &str| {
        let way = ask(text, path).way;
        way.iter()
            .map(|hop| (hop.place.line, hop.target.line, hop.anchor.clone()))
            .collect::<Vec<_>>()
    };
    let name = |name: &str| Some(name.to_string());
    assert_eq!(hops("c.one"), [(6, 2, name("b")), (3, 1, name("a"))]);
    assert_eq!(hops("d.one"), [(7, 7, None), (7, 1, name("a"))]);
    assert_eq!(hops("b.two"), []);
    let shown = lines(text, "d.two").join("\n");
    assert!(
        shown.contains("comes from the map on line 7, through << on line 7"),
        "{shown}"
    );
}

#[test]
fn the_advice_knows_the_key() {
    let advice = |text: &str, path: &str| ask(text, path).advice.map(|(rule, _)| rule);
    assert_eq!(advice("version: 1.0\n", "version"), Some(Rule::LostZero));
    assert_eq!(advice("tags: [1.0]\n", "tags[0]"), Some(Rule::LostZero));
    assert_eq!(advice("price: 1.0\n", "price"), None);
    assert_eq!(advice("mode: 0644\n", "/mode"), None);
    assert_eq!(advice("a: 'no'\n", "a"), None);
}

#[test]
fn wrong_paths_and_endless_anchors_are_no_trap() {
    let tree: Tree = parse("a: &a {<<: *a, b: &b [*b]}\n").valid().unwrap();
    let problem = why(&tree, 0, &"a.c".parse().unwrap()).unwrap_err();
    assert_eq!(problem.code, "no-such-key");
    assert_eq!(why(&tree, 0, &"a.b[0][0][0]".parse().unwrap()).unwrap().way.len(), 3);
    assert_eq!(
        why(&tree, 1, &"a".parse().unwrap()).unwrap_err().code,
        "no-such-document"
    );
    let shown = ask("\"\\e[31m\": \"\\e[31m\\n\"\n", "\"\x1b[31m\"").to_string();
    assert!(!shown.contains('\x1b'), "{shown}");
}
