//! What a schema wants at a place, for an editor.
#![allow(clippy::unwrap_used, reason = "a text of a test that cannot be read has to stop it")]

use ymlio_core::schema::{Draft, Kinds, Schema, Wanted, WantedKey, can_have_more};
use ymlio_core::{NodeId, Tree, parse};

const SHOP: &str = r#"{
  "type": "object",
  "required": ["name"],
  "properties": {
    "open": {"type": "boolean"},
    "name": {"type": "string"},
    "size": {"enum": ["small", "large"]},
    "pay": {"anyOf": [{"$ref": "/definitions/card"}, {"$ref": "/definitions/cash"}, {"type": "string"}]},
    "items": {"type": "array", "items": {"properties": {"price": {"type": ["number", "null"]}}}}
  },
  "patternProperties": {"^x-": {"properties": {"note": {}}}},
  "definitions": {
    "card": {"type": "object", "required": ["number"], "properties": {"number": {}, "bank": {}}, "additionalProperties": false},
    "cash": {"type": "object", "required": ["coins"], "properties": {"coins": {}, "bank": {}}, "additionalProperties": false}
  }
}"#;

/// The value with this text, or the map or list that starts there.
fn find(tree: &Tree, wanted: &str) -> NodeId {
    let at = tree.text().find(wanted).unwrap();
    let root = tree.documents().first().unwrap().root.unwrap();
    let mut nodes = tree.below(root).filter(|id| tree.node(*id).span.start as usize == at);
    let is_key = |id: &NodeId| {
        tree.parent(*id)
            .is_some_and(|map| tree.entries(map).any(|(key, _)| key == *id))
    };
    nodes.find(|id| !is_key(id)).unwrap()
}

fn wanted(text: &str, place: &str) -> Option<Wanted> {
    let schema = SHOP.replace("\"/definitions", "\"#/definitions");
    let schema = parse(&schema);
    let schema = Schema::new(&[("", &schema)], Draft::Seven).unwrap();
    let tree = parse(text);
    schema.wanted(&tree, find(&tree, place))
}

fn names(keys: &[WantedKey]) -> Vec<&str> {
    keys.iter().map(|key| key.name.as_str()).collect()
}

#[test]
fn a_map_wants_its_required_keys_first() {
    let all = wanted("open: true\n", "open").unwrap();
    assert_eq!(names(&all.keys), ["name", "items", "open", "pay", "size"]);
    let [name, items, open, ..] = all.keys.as_slice() else {
        panic!()
    };
    assert_eq!((name.is_required, &*name.kinds), (true, &["a text"][..]));
    assert_eq!((items.is_required, &*items.kinds), (false, &["a list"][..]));
    assert_eq!(
        (&*open.kinds, &*open.owners),
        (&["true or false"][..], &[String::new()][..])
    );
    assert_eq!((all.words, all.key), (Vec::new(), None));
}

#[test]
fn a_value_has_its_words_and_its_key() {
    let size = wanted("size: x\n", "x").unwrap();
    assert_eq!(size.words, ["small", "large"]);
    assert_eq!(size.key.unwrap().name, "size");
    assert_eq!(wanted("open: x\n", "x").unwrap().words, ["true", "false"]);
    let price = wanted("items: [{price: 1}]\n", "1").unwrap();
    assert_eq!((price.key.unwrap().kinds, price.words), (vec!["a number"], Vec::new()));
    assert_eq!(wanted("other:\n  b: 1\n", "b"), None);
}

#[test]
#[cfg(feature = "patterns")]
fn a_pattern_can_know_a_key() {
    assert_eq!(names(&wanted("x-a:\n  b: 1\n", "b").unwrap().keys), ["note"]);
}

#[test]
fn only_the_forms_that_a_value_can_still_have_count() {
    let pay = |text: &str| wanted(&format!("pay:\n  {text}: 1\n"), text).unwrap().keys;
    // both forms are possible, so none of their keys is surely required
    let both = pay("bank");
    assert_eq!(names(&both), ["coins", "number", "bank"]);
    assert!(both.iter().all(|key| !key.is_required));
    assert_eq!(both.last().unwrap().owners, ["/definitions/card", "/definitions/cash"]);
    let card = pay("number");
    assert_eq!(names(&card), ["number", "bank"]);
    assert!(card.first().unwrap().is_required);
}

#[test]
fn an_object_is_known_by_its_kind() {
    let kinds = r##"{"kinds": {"v1 Pod": "pod", "v1 PodList": "pod", "apps/v1 Job": "pod"}, "definitions": {
        "pod": {"properties": {"kind": {}, "spec": {"$ref": "#/definitions/spec"}}},
        "spec": {"properties": {"image": {}, "ref": {}}}}}"##;
    let kinds = parse(kinds);
    let kinds = Kinds::new(&[&kinds]).unwrap();
    let keys = |text: &str, place: &str| {
        let tree = parse(text);
        let wanted = kinds.wanted(&tree, find(&tree, place));
        wanted.map(|wanted| (names(&wanted.keys).join(" "), wanted.words.join(" ")))
    };
    let of = |keys: &str, words: &str| Some((keys.to_string(), words.to_string()));
    let pod = "apiVersion: v1\nkind: Pod\nspec:\n  image: x\n";
    assert_eq!(keys(pod, "image"), of("image ref", ""));
    let list = "apiVersion: v1\nkind: List\nitems:\n  - spec:\n      image: x\n    kind: Pod\n    apiVersion: v1\n";
    assert_eq!(keys(list, "image"), of("image ref", ""));
    // an object in another one is only a reference
    let other = "apiVersion: v2\nkind: Pod\nref:\n  kind: Pod\n  apiVersion: v1\n";
    assert_eq!(keys(other, "kind: Pod\n  api"), None);
    assert_eq!(keys("apiVersion: v1\nkind: x\n", "x"), of("", "Pod"));
    assert_eq!(keys("apiVersion: x\nkind: Job\n", "x"), of("", "apps/v1"));
    assert_eq!(keys("kind: x\n", "x"), None);
}

#[test]
fn an_action_of_a_template_can_write_more_keys() {
    let can = |text: &str, place: &str| {
        let tree = parse(text);
        assert!(tree.is_template(), "{text}");
        can_have_more(&tree, find(&tree, place))
    };
    let labels = "a:\n  b: 1\n  labels:\n    x: y\n    {{- include \"z\" . | nindent 4 }}\nc: 2\n";
    assert_eq!(
        (can(labels, "b: 1"), can(labels, "x: y"), can(labels, "a:")),
        (false, true, false)
    );
    let whole = "a:\n{{ include \"z\" . | indent 2 }}\n  b: 1\nc:\n  d: 1\n  {{- if .x }}\n  e: 1\n  {{- end }}\n";
    assert_eq!(
        (can(whole, "b: 1"), can(whole, "d: 1"), can(whole, "a:")),
        (true, false, false)
    );
}
