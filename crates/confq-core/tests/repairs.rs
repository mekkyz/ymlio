//! Checks every repair word for word. `WRITE_REPAIRS=yes cargo test --test repairs` updates `repairs.txt`.
#![allow(clippy::unwrap_used, clippy::string_slice, reason = "a test may panic")]

mod examples_file;

use confq_core::parse;
use std::fmt::Write;

const FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/repairs.txt");

/// The causes of all repairs, and the text after the first one.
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
    examples_file::check(FILE, "WRITE_REPAIRS", said);
}

#[test]
fn every_message_is_one_sentence_with_a_hint() {
    let texts = examples_file::texts(FILE);
    assert!(texts.len() >= 50);
    for text in texts {
        for cause in parse(&text).repairs().iter().flat_map(|repair| &repair.causes) {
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

/// Not the places in a half repaired text.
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

/// Only a part of a large text is tried.
#[test]
fn a_hint_names_the_line_of_the_whole_text() {
    let service = |number: usize| format!("  web-{number}:\n    ports: [\n      80\n    ]\n");
    let text = (0..1000).fold(String::from("services:\n"), |text, number| text + &service(number));
    let broken = text.replace(
        "web-900:\n    ports: [\n      80\n    ]\n",
        "web-900:\n    ports: [\n      80\n",
    );
    let repairs = parse(&broken).repairs();
    let cause = &repairs[0].causes[0];
    assert_eq!(cause.place.unwrap().line, 3603);
    assert_eq!(cause.hint, "write ] at the end of line 3604");
}

#[test]
fn many_changes_on_one_line_take_no_longer_than_on_many() {
    let start = std::time::Instant::now();
    let text = format!("a: [{}]\n", ["${{ a }}"; 50_000].join(", "));
    assert_eq!(parse(&text).repairs()[0].text, text.replace("${{ a }}", "\"${{ a }}\""));
    assert!(start.elapsed().as_secs() < 20);
}

#[test]
fn long_texts_on_many_lines_get_quotes() {
    let value = format!("[INFO] main: {}", "x".repeat(1000));
    let lines = |value: &str| (0..7).map(|number| format!("m{number}: {value}\n")).collect::<String>();
    assert_eq!(parse(&lines(&value)).repairs()[0].text, lines(&format!("\"{value}\"")));
}

#[test]
fn an_open_bracket_above_a_long_list_takes_no_longer() {
    let start = std::time::Instant::now();
    let text = format!("k: [a\n{}", "  - b: 1\n".repeat(4_000));
    assert!(parse(&text).repairs().is_empty());
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
}

/// In the Harbor chart such a repair once dropped a label.
#[test]
fn a_template_gets_no_repair() {
    for text in [
        "spec:\n  name: {{ .Values.name }}\n  {{- if .Values.port }}\n  port {{ .Values.port }}\n  {{- end }}\n  type: \"web\n",
        "c:\n{{- range .Values.x }}\n      - a: 1\n{{ toYaml . | indent 8 }}\n          b: 1\n{{- end }}\n",
        "a: 1\n<% if ENV['X'] %>\n  b: 2\n<% end %>\n",
        "a: <%= Set.blob(\n  filename: \"a.jpg\",\n  type: \"image/jpeg\"\n) %>\n",
    ] {
        let tree = parse(text);
        assert!(tree.needs_to_run() && tree.repairs().is_empty(), "{text}");
        assert_eq!(tree.looks_like(), None, "{text}");
    }
    // quoted braces are normal in Ansible
    let playbook = parse("name: \"{{ user }}\"\nimage: \"nginx\nport: 80\n");
    assert!(!playbook.needs_to_run() && !playbook.repairs().is_empty());
}
