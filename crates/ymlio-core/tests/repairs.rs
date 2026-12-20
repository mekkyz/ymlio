//! Broken texts with the repairs that people get to see. After a wanted change of the words,
//! `WRITE_REPAIRS=yes cargo test --test repairs` writes the new ones into `repairs.txt`, to be read again.
#![allow(clippy::unwrap_used, clippy::string_slice, reason = "a test may panic")]

use std::fmt::Write;
use ymlio_core::parse;

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/repairs.txt");

/// Characters that nobody can see are written as `<TAB>` and `<U+00A0>` in the file.
fn text_of(written: &str) -> String {
    let mut text = written.replace("<TAB>", "\t");
    while let Some(start) = text.find("<U+") {
        let end = start + text[start..].find('>').unwrap();
        let character = u32::from_str_radix(&text[start + 3..end], 16).unwrap();
        text.replace_range(start..=end, &char::from_u32(character).unwrap().to_string());
    }
    text
}

fn cases(file: &str) -> impl Iterator<Item = &str> {
    file.trim_start_matches("=== ").split("\n=== ")
}

/// The causes of all repairs, and the whole text after the first one.
fn said(yaml: &str) -> String {
    let repairs = parse(yaml).repairs();
    let mut said = String::new();
    for (number, repair) in repairs.iter().enumerate() {
        for cause in &repair.causes {
            let place = cause.place.unwrap();
            writeln!(
                said,
                "-> {}) {}:{} {}: {}",
                number + 1,
                place.line,
                place.column,
                cause.code,
                cause.message
            )
            .unwrap();
            writeln!(said, "   {}", cause.hint).unwrap();
        }
    }
    match repairs.first() {
        Some(repair) => said + "-> text\n" + &repair.text,
        None => "-> nothing\n".into(),
    }
}

#[test]
fn broken_texts_get_the_repair_that_was_meant() {
    let file = std::fs::read_to_string(FILE).unwrap();
    let mut written = String::new();
    let mut count = 0;
    for case in cases(&file) {
        let (title, rest) = case.split_once('\n').unwrap();
        let text = rest.split("\n-> ").next().unwrap().trim_end_matches('\n').to_string() + "\n";
        write!(written, "=== {title}\n{text}{}", said(&text_of(&text))).unwrap();
        count += 1;
    }
    assert!(count >= 50);
    if std::env::var_os("WRITE_REPAIRS").is_some() {
        std::fs::write(FILE, &written).unwrap();
    }
    for (found, expected) in cases(&written).zip(cases(&file)) {
        assert_eq!(found.trim_end(), expected.trim_end());
    }
}

#[test]
fn every_sentence_is_one_for_people() {
    let file = std::fs::read_to_string(FILE).unwrap();
    for case in cases(&file) {
        let yaml = text_of(case.split("\n-> ").next().unwrap().split_once('\n').unwrap().1);
        for cause in parse(&yaml).repairs().iter().flat_map(|repair| &repair.causes) {
            assert!(!cause.hint.is_empty(), "no hint: {cause}");
            assert!(!cause.message.ends_with('.') && !cause.hint.ends_with('.'), "{cause}");
            let all = format!("{} {}", cause.message, cause.hint);
            assert!(!all.contains("1 spaces") && !all.contains("1 more lines"), "{all}");
        }
    }
}

#[test]
fn a_valid_text_gets_no_repair() {
    for text in ["", "a: 1\n", "a: *b\n", "{{ x }}: 1\nb: {{ y }}\n", "- 80\n  - 443\n"] {
        assert!(parse(text).repairs().is_empty(), "{text}");
    }
}

#[test]
fn windows_line_breaks_and_a_byte_order_mark_stay() {
    let repairs = parse("\u{FEFF}ports\r\n  web: 80\r\n").repairs();
    assert_eq!(repairs[0].text, "\u{FEFF}ports:\r\n  web: 80\r\n");
    assert_eq!(
        repairs[0].causes[0].to_string(),
        "line 1, column 6: a colon is missing after \"ports\""
    );
    let repairs = parse("web:\r\n  ports: - 80\r\n").repairs();
    assert_eq!(repairs[0].text, "web:\r\n  ports:\r\n    - 80\r\n");
}

/// The places of later mistakes are the ones in the text that the person has, not in a half repaired one.
#[test]
fn places_do_not_move_with_the_repairs_before_them() {
    let text = "web:\n  ports: - 80\n  image: nginx\ndb:\n  image: \"mysql\n  port: 3306\n";
    let repairs = parse(text).repairs();
    let lines: Vec<usize> = repairs[0]
        .causes
        .iter()
        .map(|cause| cause.place.unwrap().line)
        .collect();
    assert_eq!(lines, [2, 5]);
    assert_eq!(
        repairs[0].text,
        "web:\n  ports:\n    - 80\n  image: nginx\ndb:\n  image: \"mysql\"\n  port: 3306\n"
    );
}

/// The chart of Harbor is right, and with such a repair a label was lost.
#[test]
fn a_template_gets_no_repair() {
    for text in [
        "spec:\n  name: {{ .Values.name }}\n  {{- if .Values.port }}\n  port {{ .Values.port }}\n  {{- end }}\n  type: \"web\n",
        "c:\n{{- range .Values.x }}\n      - a: 1\n{{ toYaml . | indent 8 }}\n          b: 1\n{{- end }}\n",
        "a: 1\n<% if ENV['X'] %>\n  b: 2\n<% end %>\n",
    ] {
        let tree = parse(text);
        assert!(tree.needs_to_run() && tree.repairs().is_empty(), "{text}");
    }
    // quoted braces are normal in Ansible
    let playbook = parse("name: \"{{ user }}\"\nimage: \"nginx\nport: 80\n");
    assert!(!playbook.needs_to_run() && !playbook.repairs().is_empty());
}
