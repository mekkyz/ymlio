//! The YAML at the top of Markdown files.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const TOP: &str = "---\ntitle: Our first post # shown\ndate: 2026-12-01\ndraft: true\ntags: [news, \"team\"]\n";
/// No YAML, and a template action in it.
const PAGE: &str = "---\n\n# Hello\n\nSee {{< figure >}} and: password: hunter2\n- `x`: *y*\n\tend: [\n";

fn post() -> String {
    format!("{TOP}{PAGE}")
}

#[test]
fn get_paths_and_why_read_the_yaml_at_the_top() {
    let post = post();
    for (name, text) in [
        ("post.md", post.clone()),
        ("post.markdown", post.clone()),
        ("POST.MDX", post.clone()),
        ("breaks.md", post.replace('\n', "\r\n")),
        ("mark.md", format!("\u{FEFF}{post}")),
        ("dots.md", post.replace("\n---\n", "\n...\n")),
        ("blanks.md", post.replace("---\n", "--- \n")),
    ] {
        let place = Workplace::new(&[(name, &text)]);
        for (arguments, output) in [
            (vec!["get", name, "title"], "Our first post\n"),
            (vec!["get", name, "tags[1]"], "team\n"),
            (vec!["get", name, "tags[*]"], "news\nteam\n"),
            (vec!["get", name, "title", "--where", "draft=true"], "Our first post\n"),
            (vec!["get", name, "title", "--document", "1"], "Our first post\n"),
            (vec!["get", &format!("{name}:3")], "2026-12-01\n"),
            (vec!["get", "--path", &format!("{name}:4")], "draft\n"),
            (vec!["paths", name, "tags"], "tags[0]\tnews\ntags[1]\tteam\n"),
            (vec!["paths", name, "tags[*]"], "tags[0]\tnews\ntags[1]\tteam\n"),
            (
                vec!["paths", name],
                "title\tOur first post\ndate\t2026-12-01\ndraft\ttrue\ntags[0]\tnews\ntags[1]\tteam\n",
            ),
            (
                vec!["why", name, "draft"],
                "draft: true\n  line 4, column 8\n  every program: true\n",
            ),
        ] {
            place.run(&arguments).expect(0, output, &[]);
        }
    }
    let place = Workplace::new(&[("post.yml", &post)]);
    place
        .run(&["get", "post.yml", "title"])
        .says(2, &["error: post.yml:10"]);
    let input = place.run_with(&post, &["get", "-", "title"]);
    input.says(2, &["error: standard input:10"]);
}

/// Every call that worked with 1.0 has to give the same answer.
#[test]
fn a_file_that_is_yaml_as_a_whole_is_read_as_a_whole_first() {
    let list = "---\ntitle: a\nlist: [1]\n---\n- one\n- two\n";
    let twice = "---\ntitle: a\n---\ntitle: b\n";
    let lines = "---\ntitle: a\n---\n- |\n  one\n  two\n";
    let action = "---\ntitle: a\n---\n{{< figure >}}\n";
    let place = Workplace::new(&[
        ("list.md", list),
        ("twice.md", twice),
        ("lines.md", lines),
        ("action.md", action),
        ("words.md", "Some words\n"),
    ]);
    for (arguments, output) in [
        (
            vec!["paths", "list.md"],
            "title\ta\t1\nlist[0]\t1\t1\n[0]\tone\t2\n[1]\ttwo\t2\n",
        ),
        (vec!["paths", "words.md"], "\tSome words\n"),
        (vec!["get", "list.md", "[1]"], "two\n"),
        (vec!["get", "list.md:5"], "one\n"),
        (vec!["get", "twice.md", "title", "--document", "2"], "b\n"),
        (vec!["get", "twice.md", "[*]"], "a\nb\n"),
        // these end with an error if the page is read too
        (vec!["get", "twice.md", "title"], "a\n"),
        (vec!["get", "lines.md", "[*]"], "a\n"),
        (vec!["get", "action.md", "[*]"], "a\n"),
        (vec!["paths", "action.md", "[*]"], "title\ta\t1\n"),
    ] {
        let ran = place.run(&arguments);
        assert_eq!(
            (ran.code, ran.output.as_str()),
            (0, output),
            "{arguments:?}\n{}",
            ran.messages
        );
    }
}

#[test]
fn messages_say_what_is_missing_at_the_top() {
    let place = Workplace::new(&[
        ("post.md", &post()),
        ("README.md", "# Title\n\nA text: with a colon: twice\n"),
        ("open.md", "---\ntitle: a\n\nHello: a: page\n"),
        ("words.md", "# Title\n\nWords\n"),
        ("wrong.md", "---\ntitle: a: b\n---\n# Title\n\nsecret: hunter2: x\n"),
        // these can be read as a whole
        ("keys.md", "title: a\n"),
        ("begun.md", "---\ntitle: a\n"),
        ("blank.md", "\n---\ntitle: a\n---\n"),
    ]);
    for (arguments, messages) in [
        (
            vec!["get", "README.md", "title"],
            vec![
                "error: README.md: this Markdown file has no YAML at the top\n",
                "tip: it has to start with a line ---, and a second one ends the YAML",
            ],
        ),
        (
            vec!["paths", "README.md", "[*]"],
            vec!["error: README.md: this Markdown file has no YAML at the top\n"],
        ),
        (
            vec!["get", "open.md", "title"],
            vec!["error: open.md: the YAML at the top has no end, a second line with --- is missing\n"],
        ),
        (
            vec!["get", "words.md", "title"],
            vec!["error: words.md: this Markdown file has no YAML at the top\n"],
        ),
        (
            vec!["get", "keys.md", "titel"],
            vec!["did you mean ymlio get keys.md title"],
        ),
        (
            vec!["get", "begun.md", "titel"],
            vec!["did you mean ymlio get begun.md title"],
        ),
        (
            vec!["why", "blank.md", "titel"],
            vec!["did you mean ymlio why blank.md title"],
        ),
        (
            vec!["paths", "keys.md", "title[*]"],
            vec!["title is a single value, so it has no entries"],
        ),
        (
            vec!["get", "post.md:9"],
            vec!["error: post.md: line 9 is below the YAML at the top, which ends on line 5\n"],
        ),
        (
            vec!["get", "post.md", "titel"],
            vec![
                "the keys are title, date, draft, tags",
                "tip: did you mean ymlio get post.md title",
            ],
        ),
        (
            vec!["get", "post.md", ".title"],
            vec!["tip: did you mean ymlio get post.md title"],
        ),
        (vec!["get", "wrong.md", "title"], vec!["error: wrong.md:2:"]),
        (vec!["why", "wrong.md", "title"], vec!["error: wrong.md:2:"]),
    ] {
        let ran = place.run(&arguments);
        ran.expect(2, "", &messages);
        assert!(!ran.messages.contains("hunter2"), "{}", ran.messages);
        assert_eq!(ran.messages.matches("error:").count(), 1, "{}", ran.messages);
    }
}

#[test]
fn the_tab_key_offers_the_keys_at_the_top() {
    let place = Workplace::new(&[("post.md", &post()), ("page.md", "---\ntitle: a\n---\ntext: b\n")]);
    for (name, word, expected) in [
        ("post.md", "t", "tags\ttitle"),
        ("post.md", "tags[", "tags.0\ttags.1"),
        ("page.md", "t", "title"),
    ] {
        let output = place.run(&["__complete", "get", name, word]).output;
        let words = output.lines().filter_map(|line| line.split('\t').next());
        let words: Vec<_> = words.filter(|word| *word != ":0").collect();
        assert_eq!(words.join("\t"), expected);
    }
}
