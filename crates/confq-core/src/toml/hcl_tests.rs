use super::{Dialect, Hcl, parse_hcl};
use crate::lint::lint_in;
use crate::second_opinion::{SecondOpinion, ask};
use crate::tree::Syntax;
use crate::{Address, Editor, JsonWriter, Language, Path, ReadAs, SetOptions};

const MAIN: &str = r##"# The web servers
terraform {
  required_version = ">= 1.5" # keep
  required_providers {
    aws = { source = "hashicorp/aws", version = "~> 5.0" }
  }
}

/* the machine */
resource "aws_instance" "web" {
  ami           = "ami-0abc" // from the pipeline
  instance_type = var.size
  count         = 2
  tags = {
    Name       = "web-${var.env}-${lookup(var.names, "a")}"
    "app/part" = "say \"hi\" $${x}"
    (var.key) : null
  }
  zones     = [for zone in var.zones : upper(zone) if zone != "a"]
  user_data = <<-EOT
    #!/bin/bash
      echo "${var.size}"

    exit
  EOT

  ingress { from_port = 80 }
  ingress {
    from_port   = 443
    cidr_blocks = ["0.0.0.0/0", "10.0.0.0/8"]
  }
}
"##;

fn path(text: &str) -> Path {
    text.parse().unwrap()
}

fn value(text: &str, at: &str) -> String {
    let tree = parse_hcl(text).valid().unwrap();
    let shown = tree.get(0, &path(at)).unwrap();
    shown.single.unwrap_or(shown.text)
}

fn set_as(at: &str, value: &str, read_as: ReadAs) -> Result<(String, Vec<String>), String> {
    let options = SetOptions {
        read_as,
        creates_path: false,
    };
    set_in(Hcl::Terraform, MAIN, (at, value), options)
}

fn set_in(
    hcl: Hcl,
    text: &str,
    (at, value): (&str, &str),
    options: SetOptions,
) -> Result<(String, Vec<String>), String> {
    let tree = Dialect::Hcl(hcl).parse(text).valid().unwrap();
    let mut editor = Editor::new(&tree).unwrap();
    let done = editor.set(0, &path(at), value, options).map(drop);
    let changed = done.and_then(|()| editor.finish());
    let changed = changed.map_err(|problem| problem.to_string())?;
    let notes = changed.notes.into_iter().map(|note| note.message).collect();
    Ok((changed.text, notes))
}

/// The lines that are different, the old ones and the new ones.
fn changed(new: &str) -> String {
    let (old, new): (Vec<_>, Vec<_>) = (MAIN.lines().collect(), new.lines().collect());
    let same = old.iter().zip(&new).take_while(|(old, new)| old == new).count();
    let rest = old.iter().rev().zip(new.iter().rev());
    let below = rest.take_while(|(old, new)| old == new).count();
    let below = below.min(old.len() - same).min(new.len() - same);
    [&old[same..old.len() - below], &new[same..new.len() - below]]
        .map(|lines| lines.join("\n"))
        .join(" => ")
}

#[test]
fn values_are_found_by_blocks_and_labels() {
    for (at, expected) in [
        ("terraform.required_version", ">= 1.5"),
        ("terraform.required_providers.aws.version", "~> 5.0"),
        ("resource.aws_instance.web.ami", "ami-0abc"),
        ("resource.aws_instance.web.instance_type", "var.size"),
        (
            "resource.aws_instance.web.tags.Name",
            "web-${var.env}-${lookup(var.names, \"a\")}",
        ),
        ("resource.aws_instance.web.tags.\"app/part\"", "say \"hi\" $${x}"),
        ("resource.aws_instance.web.tags.\"(var.key)\"", "null"),
        (
            "resource.aws_instance.web.zones",
            "[for zone in var.zones : upper(zone) if zone != \"a\"]",
        ),
        (
            "resource.aws_instance.web.user_data",
            "#!/bin/bash\n  echo \"${var.size}\"\n\nexit\n",
        ),
        ("resource.aws_instance.web.ingress[0].from_port", "80"),
        ("resource.aws_instance.web.ingress[1].cidr_blocks[1]", "10.0.0.0/8"),
        (
            "resource.aws_instance.web.ingress[from_port=443].cidr_blocks[0]",
            "0.0.0.0/0",
        ),
        // the only block is also the first one
        ("terraform[0].required_version", ">= 1.5"),
        (
            "resource.aws_instance.web.ingress[1]",
            "from_port   = 443\ncidr_blocks = [\"0.0.0.0/0\", \"10.0.0.0/8\"]\n",
        ),
    ] {
        let tree = parse_hcl(MAIN).valid().unwrap();
        let address: crate::Address = at.parse().unwrap();
        let (_, found) = tree.choose(&address, None).unwrap();
        assert_eq!(value(MAIN, &found.to_string()), expected, "{at}");
    }
    assert!(parse_hcl(MAIN).is_covered());
}

#[test]
fn a_new_value_changes_nothing_else() {
    for (at, new, expected) in [
        (
            "terraform[0].required_version",
            ">= 1.6",
            "  required_version = \">= 1.5\" # keep =>   required_version = \">= 1.6\" # keep",
        ),
        (
            "resource.aws_instance.web.instance_type",
            "var.big",
            "  instance_type = var.size =>   instance_type = var.big",
        ),
        (
            "resource.aws_instance.web.instance_type",
            "t3.large",
            "  instance_type = var.size =>   instance_type = \"t3.large\"",
        ),
        (
            "resource.aws_instance.web.count",
            "var.count",
            "  count         = 2 =>   count         = var.count",
        ),
        (
            "resource.aws_instance.web.ami",
            "a\"b\\${var.x[\"y\"]}",
            "  ami           = \"ami-0abc\" // from the pipeline =>   ami           = \"a\\\"b\\\\${var.x[\"y\"]}\" // from the pipeline",
        ),
        (
            "resource.aws_instance.web.user_data",
            "one\n\n  two\n",
            "    #!/bin/bash\n      echo \"${var.size}\"\n\n    exit =>     one\n\n      two",
        ),
        (
            "resource.aws_instance.web.ingress[0].from_port",
            "81",
            "  ingress { from_port = 80 } =>   ingress { from_port = 81 }",
        ),
    ] {
        let (text, _) = set_as(at, new, ReadAs::LikeBefore).unwrap_or_else(|problem| panic!("{at}: {problem}"));
        assert_eq!(changed(&text), expected, "{at}");
    }
    let (text, _) = set_as("resource.aws_instance.web.ami", "${x}", ReadAs::Text).unwrap();
    assert!(text.contains("ami           = \"$${x}\" //"), "{text}");
}

#[test]
fn only_a_text_that_is_no_hcl_can_be_yaml() {
    for (text, is_hcl) in [
        ("a: 1\n", false),
        ("- a\n- b\n", false),
        ("a = 1\n", true),
        ("a {\n}\n", true),
        ("a { b: 1 }\n", true),
        ("a = \"b: c\n", true),
        ("", true),
    ] {
        for (name, hcl) in [
            ("main.tf", Hcl::Terraform),
            ("main.tofu", Hcl::Terraform),
            ("x.tfvars", Hcl::Variables),
            ("x.tfvars.example", Hcl::Variables),
            ("a/terragrunt.HCL", Hcl::Plain),
            ("web.nomad", Hcl::Plain),
            ("aws.pkr.hcl", Hcl::Plain),
            ("aws.pkrvars.hcl", Hcl::Variables),
        ] {
            assert_eq!(Language::of_name(name), Language::Hcl(hcl));
            let tree = Language::of_name(name).parse(text);
            assert_eq!(tree.syntax == Syntax::Hcl(hcl), is_hcl, "{name} {text:?}");
        }
        assert!(!Language::of_name("x.yml").parse(text).is_hcl());
    }
}

#[test]
fn what_is_no_value_is_refused() {
    let tags = "resource.aws_instance.web";
    for (at, new, expected) in [
        ("resource.aws_instance.web.count", "1\nx = 2", "the new value"),
        ("resource.aws_instance.web.count", "[1", "not closed"),
        (tags, "1", "is a block, and the new value is a number"),
    ] {
        let problem = set_as(at, new, ReadAs::Yaml).unwrap_err();
        assert!(problem.contains(expected), "{new}: {problem}");
    }
    let problem = set_as("resource.aws_instance.web.count", "3 # more", ReadAs::Yaml).unwrap_err();
    assert!(problem.contains("a comment stands beside the new value"), "{problem}");
}

// only the second parser knows the grammar of an expression
#[cfg(feature = "second-opinion")]
#[test]
fn an_expression_with_a_mistake_is_refused() {
    for new in ["1 +", "var.", "var.a b", "local.x ? 1"] {
        let problem = set_as("resource.aws_instance.web.count", new, ReadAs::Yaml).unwrap_err();
        assert!(
            problem.contains("the new value: a second parser cannot read this"),
            "{new}: {problem}"
        );
    }
}

#[test]
fn a_block_or_a_line_is_deleted_with_its_comment() {
    let delete = |at: &str| {
        let tree = parse_hcl(MAIN).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        editor.delete(0, &path(at)).unwrap();
        editor.finish().unwrap().text
    };
    assert_eq!(delete("resource"), MAIN.split_once("\n/*").unwrap().0);
    assert_eq!(
        delete("resource.aws_instance.web.ingress[0]"),
        MAIN.replace("  ingress { from_port = 80 }\n", "")
    );
    assert_eq!(
        delete("resource.aws_instance.web.count"),
        MAIN.replace("  count         = 2\n", "")
    );
}

#[test]
fn a_comment_in_front_of_an_entry_is_not_about_the_next_one() {
    let text = "x = 1\n/* one */ a = 1\nb = 2\n/* two */\nc = 3\n";
    for (at, expected) in [
        ("b", text.replace("b = 2\n", "")),
        ("c", text.replace("/* two */\nc = 3\n", "")),
        ("a", text.replace(" a = 1", "")),
    ] {
        let tree = parse_hcl(text).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        editor.delete(0, &path(at)).unwrap();
        assert_eq!(editor.finish().unwrap().text, expected, "{at}");
    }
}

#[test]
fn a_mistake_has_its_line() {
    for (text, expected) in [
        ("a {\n  b = 1\n", "line 1, column 3"),
        ("a = \"x\n", "line 1, column 5"),
        ("a = 1\na = 2\n", "line 2, column 1"),
        ("a = <<X\n  b\n", "line 1, column 5"),
        ("a = [1 2\n", "line 1, column 5"),
        ("a = 1 }\n", "line 1, column 7"),
        ("a {\n  b = [1\n  c = 2\n}\n", "line 2, column 7"),
        ("a = f([1)\n", "line 1, column 7"),
        ("a = 1 /* b\n", "line 1, column 7"),
        ("a\n", "line 1, column 2"),
        ("\"a\" = 1\n", "line 1, column 1"),
        ("a = ${b\n", "line 1, column 6"),
    ] {
        let problem = parse_hcl(text).valid().map(drop).unwrap_err();
        assert!(problem.to_string().contains(expected), "{text}: {problem}");
        let report = lint_in(text.as_bytes(), Language::Hcl(Hcl::Plain), &[]).unwrap();
        assert_eq!(report.findings.len(), 1, "{text}");
        assert!(report.findings[0].message.contains("not valid HCL") || text.contains("a = 2"));
    }
}

#[test]
fn the_second_parser_reads_the_same() {
    if !cfg!(feature = "second-opinion") {
        return;
    }
    assert_eq!(ask(&parse_hcl(MAIN)), Ok(SecondOpinion::Agrees));
    // a value that ends one letter too early
    let mut tree = parse_hcl(MAIN);
    let found = tree.find(0, &path("resource.aws_instance.web.count")).unwrap().value;
    tree.nodes[found].span.end -= 1;
    assert_eq!(ask(&tree).unwrap_err().code, "second-opinion");
}

/// The lines and rules that lint finds.
fn findings(text: &str) -> Vec<String> {
    let report = lint_in(text.as_bytes(), Language::Hcl(Hcl::Terraform), &[]).unwrap();
    let show = |finding: &crate::lint::Finding| format!("{} {}", finding.place.line, finding.rule);
    report.findings.iter().map(show).collect()
}

#[test]
fn a_mistake_in_a_long_text_is_found_too() {
    assert_eq!(findings("a = <<EOT\n${b ?\n\"c\nd\" : e}\nEOT\n"), ["3 syntax"]);
    assert_eq!(findings("a = <<EOT\n$${b\n%{ if b }x%{ endif }\nEOT\n"), [""; 0]);
}

#[cfg(feature = "second-opinion")]
#[test]
fn lint_asks_the_second_parser_too() {
    for (text, expected) in [
        ("a = 1\nb = 1 +\n", vec!["2 syntax"]),
        ("a { b { c = 1 } }\n", vec!["1 syntax"]),
        ("a = var.x y\n", vec!["1 syntax"]),
        ("a = <<EOT\n${b\nEOT\n", vec!["2 syntax"]),
        ("a = { b = 1, b = 2 }\n", vec!["1 duplicate-key"]),
        ("a = 1\nc = f({ b = 1, b = 2 })\n", vec!["2 duplicate-key"]),
        ("a = <<EOT\nEOT\nb = <<EOT\nEOT\n", vec![]),
        (MAIN, vec![]),
    ] {
        assert_eq!(findings(text), expected, "{text:?}");
    }
}

#[cfg(feature = "second-opinion")]
#[test]
fn an_empty_long_text_does_not_end_at_a_later_mark() {
    for text in [
        "a = <<EOT\nEOT\n\nb = <<-EOT\n  x\n  EOT\n",
        "a = <<-EÖT\r\n  EÖT\r\nb = <<EÖT\r\nx\r\nEÖT\r\n",
    ] {
        assert_eq!(ask(&parse_hcl(text)), Ok(SecondOpinion::Agrees), "{text:?}");
    }
}

/// Adds a value and returns only the new lines. Nothing else may change.
fn added(hcl: Hcl, text: &str, at: &str, value: &str) -> String {
    let options = SetOptions {
        creates_path: true,
        ..SetOptions::default()
    };
    let (new, _) = set_in(hcl, text, (at, value), options).unwrap_or_else(|problem| panic!("{at}: {problem}"));
    let (old, new): (Vec<_>, Vec<_>) = (text.lines().collect(), new.lines().collect());
    let above = old.iter().zip(&new).take_while(|(old, new)| old == new).count();
    let below = &old[above..];
    assert!(new.ends_with(below), "{at}: {new:#?}");
    new[above..new.len() - below.len()].join("\n")
}

const SMALL: &str = "resource \"aws_instance\" \"web\" {\n  ami  = \"a\" # b\n  tags = {\n    Name     = \"x\"\n    \"a/b\"    = 1 # c\n  }\n\n  ingress {\n    port = 80\n  }\n}\n\nvariable \"size\" {\n  type = string\n}\n";

#[test]
fn a_new_name_gets_its_own_line() {
    let web = "resource.aws_instance.web";
    for (at, value, expected) in [
        ("tags.Env", "prod", "    Env      = \"prod\""),
        ("tags.\"c d\"", "5", "    \"c d\"    = 5"),
        ("size", "t3.large", "  size = \"t3.large\""),
        ("version", "1.10", "  version = \"1.10\""),
        ("count", "var.x + 1", "  count = var.x + 1"),
        ("name", "x-${var.env}", "  name = \"x-${var.env}\""),
        ("text", "hello (world)", "  text = \"hello (world)\""),
        ("provider", "aws.west", "  provider = aws.west"),
        ("labels.a.b", "c", "  labels = { a = { b = \"c\" } }"),
        ("groups[+]", "a", "  groups = [\"a\"]"),
        ("ingress[0].to", "81", "    to   = 81"),
        (
            "ingress[+]",
            "{ port = 1, to = 2 }",
            "\n  ingress {\n    port = 1\n    to   = 2\n  }",
        ),
        ("disk[+].size", "5", "\n  disk {\n    size = 5\n  }"),
        (
            "lifecycle.ignore_changes",
            "all",
            "\n  lifecycle {\n    ignore_changes = all\n  }",
        ),
        (
            "provisioner.local-exec.when",
            "destroy",
            "\n  provisioner \"local-exec\" {\n    when = destroy\n  }",
        ),
    ] {
        assert_eq!(
            added(Hcl::Terraform, SMALL, &format!("{web}.{at}"), value),
            expected,
            "{at}"
        );
    }
}

#[test]
fn a_new_block_comes_behind_the_ones_of_its_kind() {
    for (at, value, expected) in [
        (
            "resource.aws_instance.db.ami",
            "b",
            "resource \"aws_instance\" \"db\" {\n  ami = \"b\"\n}\n",
        ),
        ("resource.aws_eip.\"a.b\"", "{}", "resource \"aws_eip\" \"a.b\" {}\n"),
        (
            "variable.x",
            "{ type = any, default = [] }",
            "\nvariable \"x\" {\n  type    = any\n  default = []\n}",
        ),
        (
            "variable.x.type",
            "list(string)",
            "\nvariable \"x\" {\n  type = list(string)\n}",
        ),
        ("locals.a.b", "1", "\nlocals {\n  a = { b = 1 }\n}"),
        (
            "terraform",
            "{ required_version = \">= 1.5\", required_providers = { aws = { version = \"~> 6.0\" } } }",
            "\nterraform {\n  required_version = \">= 1.5\"\n\n  required_providers {\n    aws = { version = \"~> 6.0\" }\n  }\n}",
        ),
    ] {
        assert_eq!(added(Hcl::Terraform, SMALL, at, value), expected, "{at}");
    }
}

#[test]
fn a_file_without_blocks_gets_values() {
    let text = "region = \"eu\"\ntags   = { a = 1 }\nlist = [\n  1, # one\n  2  # two\n]\n";
    for (at, value, expected) in [
        ("owner", "me", "owner = \"me\""),
        ("variable.x.type", "a", "variable = { x = { type = \"a\" } }"),
        ("net[+].cidr", "10.0.0.0/8", "net = [{ cidr = \"10.0.0.0/8\" }]"),
    ] {
        assert_eq!(added(Hcl::Variables, text, at, value), expected, "{at}");
    }
    for (language, text, at, expected) in [
        (
            Hcl::Terraform,
            "a {\n  b {}\n}\n",
            "/a/b/-/c",
            "a {\n  b {}\n\n  b {\n    c = 1\n  }\n}\n",
        ),
        (
            Hcl::Terraform,
            "a {\n}\n",
            "/a/b/-/c",
            "a {\n  b {\n    c = 1\n  }\n}\n",
        ),
        (
            Hcl::Terraform,
            "a {\n  bcd = <<E\nx\nE\n}\n",
            "a.c",
            "a {\n  bcd = <<E\nx\nE\n  c   = 1\n}\n",
        ),
        (
            Hcl::Variables,
            "a = [<<E\nx\nE\n]\n",
            "a[+]",
            "a = [<<E\nx\nE\n, 1\n]\n",
        ),
        (
            Hcl::Variables,
            "a = {b = <<E\nx\nE\n}\n",
            "a.c",
            "a = {b = <<E\nx\nE\nc = 1\n}\n",
        ),
        (Hcl::Variables, "", "a.b", "a = { b = 1 }\n"),
        (Hcl::Variables, "a = {}\n", "a.b", "a = { b = 1 }\n"),
        (Hcl::Variables, "a = { x : 2 }\n", "a.b", "a = { x : 2, b : 1 }\n"),
        (Hcl::Variables, "a = {\n}\n", "a.b", "a = {\n  b = 1\n}\n"),
        (
            Hcl::Variables,
            "a = {\n  \"x\": 2,\n}\n",
            "a.b",
            "a = {\n  \"x\": 2,\n  \"b\": 1,\n}\n",
        ),
        (
            Hcl::Variables,
            "a = [\n  2 # c\n]\n",
            "a[+]",
            "a = [\n  2, # c\n  1\n]\n",
        ),
        (
            Hcl::Variables,
            "a = [\n  2 /* c */ ]\n",
            "a[+]",
            "a = [\n  2, 1 /* c */ ]\n",
        ),
        (Hcl::Variables, "a = 1 /* b\n*/\n", "b", "a = 1 /* b\n*/\nb = 1\n"),
        (
            Hcl::Terraform,
            "a \"b\" {}\r\n",
            "a.b.c",
            "a \"b\" {\r\n  c = 1\r\n}\r\n",
        ),
        (Hcl::Terraform, "a { b = 1 }\n", "a.c", "a {\n  b = 1\n  c = 1\n}\n"),
        (
            Hcl::Terraform,
            "a {\n\tb {\n\t}\n}\n",
            "a.c",
            "a {\n\tc = 1\n\n\tb {\n\t}\n}\n",
        ),
        (Hcl::Terraform, "a {\n  # x\n}\n", "a.c", "a {\n  # x\n  c = 1\n}\n"),
        (
            Hcl::Terraform,
            "a {}\na {}\n",
            "a[+].c",
            "a {}\na {}\n\na {\n  c = 1\n}\n",
        ),
        (
            Hcl::Terraform,
            "a {\n  b {}\n  b {}\n}\n",
            "a.b[+].c",
            "a {\n  b {}\n  b {}\n  b {\n    c = 1\n  }\n}\n",
        ),
        (
            Hcl::Plain,
            "include \"a\" {}",
            "inputs.x",
            "include \"a\" {}\n\ninputs = { x = 1 }",
        ),
        (
            Hcl::Plain,
            "job \"a\" {\n  group \"b\" {}\n}\n",
            "job.a.group.c.count",
            "job \"a\" {\n  group \"b\" {}\n\n  group \"c\" {\n    count = 1\n  }\n}\n",
        ),
    ] {
        let options = SetOptions {
            creates_path: true,
            ..SetOptions::default()
        };
        let new = set_in(language, text, (at, "1"), options).map(|(text, _)| text);
        assert_eq!(new.as_deref(), Ok(expected), "{at} in {text:?}");
    }
}

#[test]
fn what_is_not_clear_is_not_added() {
    let web = "resource.aws_instance.web";
    for (at, value, expected) in [
        (format!("{web}.disk.size"), "1", "not clear if it is a block or a map"),
        ("foo.bar".into(), "1", "not clear if it is a block or a map"),
        ("foo".into(), "1", "only blocks at its top"),
        ("module".into(), "{}", "needs a name behind module"),
        ("variable.x".into(), "1", "is a block, and the new value is a number"),
        (format!("{web}[+].ami"), "a", "allows only one block"),
        (format!("{web}.\"a b\""), "1", "cannot be a name in HCL"),
        ("locals".into(), "{ a = 1 # b\n}", "is a block"),
    ] {
        let options = SetOptions {
            creates_path: true,
            ..SetOptions::default()
        };
        let problem = set_in(Hcl::Terraform, SMALL, (&at, value), options).unwrap_err();
        assert!(problem.contains(expected), "{at}: {problem}");
    }
    let problem = set_as("resource.aws_eip.a.b", "1", ReadAs::LikeBefore).unwrap_err();
    assert!(problem.contains("The rest of the path is missing too"), "{problem}");
}

#[test]
fn a_type_has_no_quotes_and_a_guess_is_named() {
    let set = |at: &str, value: &str| set_in(Hcl::Terraform, SMALL, (at, value), SetOptions::default()).unwrap();
    let (text, notes) = set("variable.size.type", "number");
    assert_eq!(
        (text, notes.len()),
        (SMALL.replace("type = string", "type = number"), 0)
    );
    let new = "variable.size.default is a new key";
    let (_, notes) = set("variable.size.default", "my_file.txt");
    let guess = "variable.size.default is an expression now, --text writes a text";
    assert_eq!(notes, [new, guess]);
    for value in ["aws_instance.web.id", "var.a", "a b"] {
        assert_eq!(set("variable.size.default", value).1, [new], "{value}");
    }
}

#[test]
fn a_note_names_what_is_new() {
    let web = "resource.aws_instance.web";
    for (at, value, expected) in [
        ("tags.Env", "a", "tags.Env is a new key"),
        ("a[+]", "a", "a is a new key"),
        ("ingress[+].port", "1", "ingress[1] is a new block"),
        ("ingress[0].tags.Env", "1", "ingress.tags is a new key"),
        ("disk[+].size", "1", "disk is a new block"),
    ] {
        let options = SetOptions {
            creates_path: true,
            ..SetOptions::default()
        };
        let (_, notes) = set_in(Hcl::Terraform, SMALL, (&format!("{web}.{at}"), value), options).unwrap();
        assert_eq!(notes, [format!("{web}.{expected}")], "{at}");
    }
}

#[test]
fn only_the_meaning_is_compared() {
    let differences = |old: &str, new: &str| {
        let (old, new) = (parse_hcl(old), parse_hcl(new));
        let data = [&old, &new].map(|tree| crate::compare::Data::read(tree).unwrap());
        let report = crate::compare::compare(&data[0], &data[1]);
        report.differences.iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    for (old, new) in [
        ("a = var.x+1 # b\nc = 1\n", "c = 1\na = var.x + 1\n"),
        ("a = f({ b = 1,\n  c = 2 })\n", "a = f({\n  b = 1,\n  c = 2\n})\n"),
        ("a = \"${var.x}\"\n", "a = var.x\n"),
        ("a = \"b-${ var.x }\"\n", "a = \"b-${var.x}\"\n"),
        ("a = { \"b\" = 1.0 }\n", "a = {\n  b : 1\n}\n"),
        ("a = <<E\nb\nE\n", "a = \"b\\n\"\n"),
        ("a \"b\" {}\n", "a b {\n}\n"),
        (
            "a = [f(\"${g({\n  x = 1\n})} y\")]\n",
            "a = [f(\"${g({\n      x = 1\n    })} y\")]\n",
        ),
        ("a = f(<<E\nb\nE\n, 1)\n", "a = f(<<-E\n    b\n  E\n  , 1)\n"),
    ] {
        assert_eq!(differences(old, new), [""; 0], "{old:?} {new:?}");
    }
    for (old, new, expected) in [
        ("a = \"var.x\"\n", "a = var.x\n", "~ a: \"var.x\" -> var.x"),
        ("a = b - 1\n", "a = b-1\n", "~ a: b - 1 -> b-1"),
        (
            "a = f(\"b  c\")\n",
            "a = f(\"b c\")\n",
            "~ a: f(\"b  c\") -> f(\"b c\")",
        ),
        (
            "a = f({ b = 1\n c = 2 })\n",
            "a = f({ b = 1 })\n",
            "~ a: f({ b = 1 c = 2 }) -> f({ b = 1 })",
        ),
        ("a = 5\n", "a = \"5\"\n", "~ a: 5 -> \"5\""),
        (
            "a = f(<<E\nb\nE\n)\n",
            "a = f(<<E\n b\nE\n)\n",
            "~ a: f(<<E b E ) -> f(<<E b E )",
        ),
        ("a { b = 1 }\n", "a { b = 1 }\na { b = c.d }\n", "+ a[1]: {b = c.d}"),
        ("a { b = 1 }\na { b = 2 }\n", "a { b = 1 }\n", "- a[1]: {b = 2}"),
        ("a = { b = 1 }\n", "a = [1]\n", "~ a: {b = 1} -> [1]"),
    ] {
        assert_eq!(differences(old, new), [expected], "{old:?} {new:?}");
    }
}

#[test]
fn an_expression_in_a_long_text_has_no_margin() {
    let text = "a = <<-E\n    one\n    ${f({\n  b = 1\n})} two\n      three\n\n  E\n";
    assert_eq!(value(text, "a"), "one\n${f({\n  b = 1\n})} two\n  three\n\n");
    let options = SetOptions::default();
    let (new, _) = set_in(Hcl::Plain, text, ("a", "x\n${g(\n1)}\n"), options).unwrap();
    assert_eq!(new, "a = <<-E\n    x\n    ${g(\n1)}\n  E\n");
}

const RULES: &str = "group \"web\" {\n  name = \"web\" # the shop\n  tags = {\n    Name = \"web\" # stays\n    Team = var.team\n  }\n\n  # for everybody\n  rule {\n    port = 80\n  }\n\n  # only inside\n  rule {\n    port = 443 # tls\n    from = [var.cidr]\n  }\n\n  once { x = 1 }\n}\n";

#[test]
fn a_block_gets_new_contents_and_keeps_what_is_the_same() {
    for (at, new, old, expected) in [
        (
            "rule[1]",
            "{ port = 8443, from = [var.cidr] }",
            "port = 443 #",
            "port = 8443 #",
        ),
        (
            "rule[1]",
            "{ port = 443, from = [var.cidr], to = 1 }",
            "[var.cidr]\n",
            "[var.cidr]\n    to   = 1\n",
        ),
        ("rule[1]", "{ port = 443 }", "    from = [var.cidr]\n", ""),
        (
            "rule",
            "[{ port = 443, from = [var.cidr] }]",
            "  # for everybody\n  rule {\n    port = 80\n  }\n\n",
            "",
        ),
        (
            "rule",
            "[{ port = 80 }]",
            "  # only inside\n  rule {\n    port = 443 # tls\n    from = [var.cidr]\n  }\n\n",
            "",
        ),
        ("rule[0]", "{\"port\": \"${var.port}\"}", "port = 80", "port = var.port"),
        (
            "once",
            "{ x = 1, y = 2 }",
            "once { x = 1 }",
            "once {\n    x = 1\n    y = 2\n  }",
        ),
        (
            "once",
            "[{ x = 1 }, { x = 2 }]",
            "once { x = 1 }\n",
            "once { x = 1 }\n\n  once {\n    x = 2\n  }\n",
        ),
        ("once", "{}", "once { x = 1 }", "once { }"),
        ("once", "[]", "\n  once { x = 1 }\n", ""),
    ] {
        let (text, _) = set_in(
            Hcl::Terraform,
            RULES,
            (&format!("group.web.{at}"), new),
            SetOptions::default(),
        )
        .unwrap_or_else(|problem| panic!("{at}: {problem}"));
        assert_eq!(text, RULES.replace(old, expected), "{at} {new}");
    }
    let new = "{\"name\": \"web\", \"tags\": {\"Name\": \"web\", \"Team\": \"api\"}, \"rule\": {\"port\": 81}}";
    let (text, notes) = set_in(Hcl::Terraform, RULES, ("group.web", new), SetOptions::default()).unwrap();
    let expected = "group \"web\" {\n  name = \"web\" # the shop\n  tags = {\n    Name = \"web\" # stays\n    Team = \"api\"\n  }\n\n  \
                    # for everybody\n  rule {\n    port = 81\n  }\n}\n";
    assert_eq!(text, expected);
    assert_eq!(notes, ["2 comments in the old value are gone"]);
}

#[test]
fn the_json_of_a_block_is_the_block() {
    for text in [RULES, MAIN, SMALL] {
        let tree = parse_hcl(text).valid().unwrap();
        for statement in tree.statements().iter().filter(|statement| statement.is_header) {
            let at = crate::suggest::path_of(&tree, statement.node);
            let json = JsonWriter::new(&tree).write(statement.node, &at).unwrap();
            let options = SetOptions::default();
            let (new, notes) = set_in(Hcl::Plain, text, (&at.to_string(), &json), options).unwrap();
            assert_eq!((new.as_str(), notes.len()), (text, 0), "{at} {json}");
        }
    }
}

#[test]
fn json_becomes_hcl() {
    for (json, expected) in [
        ("{\"a\": \"b\"}", "x = { a = \"b\" }\n"),
        (
            "{\"a b\": [1, true, null, {}]}",
            "x = { \"a b\" = [1, true, null, {}] }\n",
        ),
        ("{\"a\": \"${f(var.b, \\\"c\\\")}\"}", "x = { a = f(var.b, \"c\") }\n"),
        ("[\"${f(\\\"~\\\")}\", {}]", "x = [f(\"~\"), {}]\n"),
        ("[\"${~ var.a}\"]", "x = [\"${~ var.a}\"]\n"),
        ("{\"a\": \"b-${var.c}\\n\\\"\"}", "x = { a = \"b-${var.c}\\n\\\"\" }\n"),
        ("{\"${(var.a)}\": \"$${b}\"}", "x = { (var.a) = \"$${b}\" }\n"),
        ("[\"${var.a}\"]", "x = [var.a]\n"),
        ("{\"${f(\\\"a\\\")}\": 1}", "x = { f(\"a\") = 1 }\n"),
        // no JSON stays as it is
        ("{ \"a\" = 1 }", "x = { \"a\" = 1 }\n"),
        ("[\"a\",\"b\"]", "x = [\"a\",\"b\"]\n"),
    ] {
        let options = SetOptions::default();
        let new = set_in(Hcl::Plain, "", ("x", json), options).map(|(text, _)| text);
        assert_eq!(new.as_deref(), Ok(expected), "{json}");
    }
}

#[test]
fn a_block_cannot_become_something_else() {
    for (at, new, expected) in [
        ("group.web", "5", "is a block, and the new value is a number"),
        ("group.web.once", "[1]", "has to be a map"),
        ("group.web.once[0]", "[{}]", "is a block, and the new value is a list"),
        (
            "group.web.rule",
            "5",
            "is a list of blocks, and the new value is a number",
        ),
        ("group.web.rule", "[1]", "has to be a map"),
        ("group.web[0]", "[]", "is a block, and the new value is a list"),
        ("group.web", "{ rule = 1 }", "has to be a map"),
        ("group", "{ web = {} }", "only a single one can be replaced"),
    ] {
        let problem = set_in(Hcl::Terraform, RULES, (at, new), SetOptions::default()).unwrap_err();
        assert!(problem.contains(expected), "{at} {new}: {problem}");
    }
}

#[test]
fn several_blocks_are_deleted_with_the_lines_between_them() {
    let delete = |text: &str, at: &str| {
        let tree = parse_hcl(text).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        editor.delete(0, &path(at)).unwrap();
        editor.finish().unwrap().text
    };
    for (text, at, expected) in [
        ("a {\n  x = 1\n\n  b {}\n\n  b {}\n}\n", "a.b", "a {\n  x = 1\n}\n"),
        ("a {\n  b {}\n\n  b {}\n\n  x = 1\n}\n", "a.b", "a {\n  x = 1\n}\n"),
        (
            "a {\n  b {}\n\n  x = 1\n\n  # c\n  b {}\n\n  y = 1\n}\n",
            "a.b",
            "a {\n  x = 1\n\n  y = 1\n}\n",
        ),
        ("b {}\n\nb {}\n\nc {}\n", "b", "c {}\n"),
        (
            "d = 1\nh \"x\" {\n  b = 1\n}\n\nh \"x\" \"y\" {\n  c = 1\n}\nh \"z\" {}\n",
            "h.x",
            "d = 1\nh \"z\" {}\n",
        ),
        ("a { x = 1 }\n", "a.x", "a { }\n"),
        ("a {\n  x = 1\n}\n", "a.x", "a {\n}\n"),
        ("c {}\nb {}", "b", "c {}\n"),
    ] {
        assert_eq!(delete(text, at), expected, "{text:?}");
    }
}

#[test]
fn what_stands_behind_a_long_text_in_brackets_can_be_deleted() {
    for (text, at, expected) in [
        (
            "a = {\n  b = <<E\n  x\nE\n  c = 1 }\n",
            "a.c",
            "a = {\n  b = <<E\n  x\nE\n  }\n",
        ),
        (
            "a = {\n  b = <<E\n  x\nE\n  c = <<E\n  y\nE\n, }\n",
            "a.c",
            "a = {\n  b = <<E\n  x\nE\n, }\n",
        ),
        ("a = [<<E\n  x\nE\n, 1]\n", "a[1]", "a = [<<E\n  x\nE\n]\n"),
        (
            "a = [<<E\n  x\nE\n,\n  1 # c\n, ]\n",
            "a[1]",
            "a = [<<E\n  x\nE\n,\n  # c\n]\n",
        ),
        ("a = [<<E\n  x\nE\n, 1\n, 2]\n", "a[1]", "a = [<<E\n  x\nE\n, 2]\n"),
        ("a = [1, /* c */ 2 // two\n]\n", "a[1]", "a = [1, /* c */ // two\n]\n"),
        ("a = [1\n, 2 // two\n, 3]\n", "a[1]", "a = [1\n// two\n, 3]\n"),
    ] {
        let tree = parse_hcl(text).valid().unwrap();
        let mut editor = Editor::new(&tree).unwrap();
        editor.delete(0, &path(at)).unwrap();
        assert_eq!(editor.finish().unwrap().text, expected, "{at} in {text}");
    }
}

#[test]
fn every_kind_of_comment_goes_with_its_item() {
    for comment in ["# one", "// one", "/* one */", "/* one */ // more"] {
        for (text, expected) in [
            ("z = [\n  # above\n  1, COMMENT\n  2\n]\n", "z = [\n  2\n]\n"),
            (
                "z = [\n  // above\n  1 COMMENT\n  # rest\n  ,\n  2\n]\n",
                "z = [\n  # rest\n  2\n]\n",
            ),
            // the line of 2 stays
            ("z = [\n  1, /* two */ 2\n]\n", "z = [\n  /* two */ 2\n]\n"),
        ] {
            let text = text.replace("COMMENT", comment);
            let tree = parse_hcl(&text).valid().unwrap();
            let mut editor = Editor::new(&tree).unwrap();
            editor.delete(0, &path("z[0]")).unwrap();
            assert_eq!(editor.finish().unwrap().text, expected, "{text}");
        }
    }
    // this one goes on below
    let text = "z = [\n  1, /* one\n  more */\n  2\n]\n";
    let tree = parse_hcl(text).valid().unwrap();
    let mut editor = Editor::new(&tree).unwrap();
    editor.delete(0, &path("z[0]")).unwrap();
    assert_eq!(editor.finish().unwrap().text, "z = [\n  /* one\n  more */\n  2\n]\n");
}

#[test]
fn the_comments_of_a_line_with_several_items_stay_if_all_of_them_go() {
    let text =
        "z = [\n  # about the two\n  1, 2, # both\n  5\n]\nm = {\n  # about the two\n  a = 1, b = 2,\n  c = 5\n}\n";
    let expected = "z = [\n  # about the two\n  # both\n  5\n]\nm = {\n  # about the two\n  c = 5\n}\n";
    let tree = parse_hcl(text).valid().unwrap();
    let mut editor = Editor::new(&tree).unwrap();
    let places = ["z[1]", "z[0]", "m.a", "m.b"].map(|at| (0, path(at)));
    editor.delete_in_documents(&places).unwrap();
    assert_eq!(editor.finish().unwrap().text, expected);
    let nested = "m = {\n  n = {\n    # about the two\n    a = 1, b = 2,\n    c = 5\n  }\n}\n";
    let tree = parse_hcl(nested).valid().unwrap();
    let mut editor = Editor::new(&tree).unwrap();
    let value = "{\"n\": {\"c\": 5}}";
    editor.set(0, &path("m"), value, SetOptions::default()).unwrap();
    let changed = editor.finish().unwrap().text;
    assert_eq!(changed, nested.replace("    a = 1, b = 2,\n", ""));
}

#[test]
fn one_block_has_the_same_paths_as_several() {
    let one = "a \"b\" {\n  in {\n    x = 1\n    y = 2\n  }\n}\n";
    let two = one.replace("  }\n}", "  }\n  in {\n    x = 3\n  }\n}");
    let places = |text: &str, at: &str| -> Result<String, String> {
        let tree = parse_hcl(text).valid().unwrap();
        let address: Address = at.parse().unwrap();
        let found = tree.matches(0, &address).map_err(|problem| problem.to_string())?;
        let paths: Vec<_> = found.iter().map(|place| place.path.to_string()).collect();
        Ok(paths.join(" "))
    };
    for (at, in_one, in_two) in [
        ("a.b.in[0].x", "a.b.in[0].x", ""),
        ("a.b.in.0.x", "a.b.in[0].x", ""),
        ("/a/b/in/0/x", "/a/b/in/0/x", ""),
        ("a.b.in[x=1].y", "a.b.in[0].y", ""),
        ("a.b.in[*]", "a.b.in[0]", "a.b.in[1]"),
        ("a.b.in[*].x", "a.b.in[0].x", "a.b.in[1].x"),
        ("a[*].in[*].x", "a.b.in[0].x", "a.b.in[1].x"),
        ("a.b.in[*][*]", "a.b.in[0].x a.b.in[0].y", "a.b.in[1].x"),
        ("a.b.in[0][*]", "a.b.in[0].x a.b.in[0].y", ""),
    ] {
        assert_eq!(places(one, at).as_deref(), Ok(in_one), "{at}");
        let both = format!("{in_one} {in_two}");
        assert_eq!(places(&two, at).as_deref(), Ok(both.trim_end()), "{at}");
    }
    for (at, expected) in [
        ("a.b.in[1].x", "there is nothing at a.b.in[1]: there is only one block"),
        ("a.b.in[x=2].y", "no item of the list has this x"),
        ("a.b.in[0][x=1]", "this is a map, not a list"),
    ] {
        let problem = places(one, at).unwrap_err();
        assert!(problem.contains(expected), "{at}: {problem}");
    }
}

#[test]
fn a_new_block_gets_the_blocks_in_it_from_lists() {
    let text = "a \"b\" {\n  in {\n    x = 1\n  }\n}\n";
    let options = SetOptions::default();
    let new = |at: &str, value: &str| set_in(Hcl::Plain, text, (at, value), options);
    let expected = "\na \"c\" {\n  n = \"new\"\n\n  in {\n    x = 2\n  }\n\n  in {\n    x = 3\n  }\n}\n";
    for value in [
        "{\"n\": \"new\", \"in\": [{\"x\": 2}, {\"x\": 3}]}",
        "[{\"n\": \"new\", \"in\": [{\"x\": 2}, {\"x\": 3}]}]",
        "{ n = \"new\", in = [{ x = 2 }, { x = 3 }] }",
    ] {
        let (new, notes) = new("a.c", value).unwrap();
        assert_eq!(new, format!("{text}{expected}"), "{value}");
        assert_eq!(notes, ["a.c is a new block"]);
    }
    // blocks in it can have labels too
    let labels =
        "resource \"a\" \"b\" {\n  dynamic \"in\" {\n    for_each = [1]\n    content {\n      x = 1\n    }\n  }\n}\n";
    let json = "[{\"dynamic\": {\"in\": [{\"for_each\": [1], \"content\": [{\"x\": 1}]}]}}]";
    let (copy, _) = set_in(Hcl::Terraform, labels, ("resource.a.c", json), options).unwrap();
    let blank = labels.replace("[1]\n", "[1]\n\n").replace("\"b\"", "\"c\"");
    assert_eq!(copy, format!("{labels}\n{blank}"));
    let (aligned, _) = new("a.c", "{\"in\": [{\"x\": 2}], \"n\": 1, \"long\": \"b\\n\", \"m\": {}}").unwrap();
    let c = "a \"c\" {\n  n    = 1\n  long = \"b\\n\"\n  m    = {}\n\n  in {\n    x = 2\n  }\n}\n";
    assert_eq!(aligned, format!("{text}\n{c}"));
    // one more with the same label
    let (more, notes) = new("a.b[+]", "{\"in\": [{\"x\": 2}]}").unwrap();
    assert_eq!(more, format!("{text}\na \"b\" {{\n  in {{\n    x = 2\n  }}\n}}\n"));
    assert_eq!(notes, ["a.b[1] is a new block"]);
    // a name that is no block here stays a value
    let (value, _) = new("a.b.other", "[{\"x\": 2}]").unwrap();
    assert!(value.contains("\n  other = [{ x = 2 }]\n"), "{value}");
    let (value, _) = new("a.c", "{\"other\": [{\"x\": 2}]}").unwrap();
    assert!(value.contains("\na \"c\" {\n  other = [{ x = 2 }]\n}\n"), "{value}");
    // two blocks for a single one with a label
    let (two, _) = new("a.b", "[{\"in\": [{\"x\": 1}]}, {\"in\": [{\"x\": 2}]}]").unwrap();
    assert_eq!(two, format!("{text}\na \"b\" {{\n  in {{\n    x = 2\n  }}\n}}\n"));
    let terraform = "resource \"a\" \"b\" {\n  x = 1\n}\n";
    let two = ("resource.a.b", "[{\"x\": 1}, {\"x\": 2}]");
    let problem = set_in(Hcl::Terraform, terraform, two, options).unwrap_err();
    assert!(problem.contains("Terraform allows only one block"), "{problem}");
}

#[test]
fn several_blocks_are_shown_as_they_are() {
    let web = "resource \"a\" \"web\" {\n  in {\n    x = 1\n  }\n  in { x = 2 } # two\n  y = 1\n\n  # three\n  in {\n    x = 3\n  }\n}\n";
    let text = format!(
        "# top\n{web}\noutput \"o\" {{\n  value = 1\n}}\n\n# the other\nresource \"a\" \"api\" {{\n  t = <<E\nz\nE\n}}\n"
    );
    let ins = "in {\n  x = 1\n}\nin { x = 2 } # two\n\n# three\nin {\n  x = 3\n}\n";
    assert_eq!(value(&text, "resource.a.web.in"), ins);
    let (_, api) = text.split_once("\n# the").unwrap();
    let both = format!("{web}\n# the{api}");
    for at in ["resource", "resource.a"] {
        assert_eq!(value(&text, at), both, "{at}");
    }
    let twice = "a {\n  b = { c = 1, c = 2 }\n}\n";
    assert_eq!(value(twice, "a"), "b = { c = 1, c = 2 }\n");
    assert_eq!(value(&text, "output"), "output \"o\" {\n  value = 1\n}\n");
    for text in [RULES, MAIN, SMALL] {
        let tree = parse_hcl(text).valid().unwrap();
        for id in tree.below(tree.first_root().unwrap()) {
            let at = crate::suggest::path_of(&tree, id);
            if tree.node(id).is_collection() {
                tree.get(0, &at).unwrap();
            }
        }
    }
}

#[test]
fn a_long_text_stays_the_same_in_a_block_that_is_shown() {
    let text = "a {\n  b {\n    x = <<E\n      one\n        two\n    E\n    y = f(<<E\n  one\n    E\n      , 1)\n    z = <<-E\n      one\n    E\n  }\n}\n";
    let expected = "x = <<E\n      one\n        two\nE\ny = f(<<E\n  one\nE\n  , 1)\nz = <<-E\n  one\nE\n";
    assert_eq!(value(text, "a.b"), expected);
    let two = text.replace("  }\n}", "  }\n  b { x = 2 }\n}");
    let inside =
        "  x = <<E\n      one\n        two\n  E\n  y = f(<<E\n  one\n  E\n    , 1)\n  z = <<-E\n    one\n  E\n";
    assert_eq!(value(&two, "a.b"), format!("b {{\n{inside}}}\nb {{ x = 2 }}\n"));
}

#[test]
fn a_word_in_a_new_map_or_list_is_a_text_as_a_word_alone() {
    let text =
        "resource \"a\" \"b\" {\n  tags = { Name = \"web\" }\n\n  lifecycle {\n    ignore_changes = [x]\n  }\n}\n";
    let options = SetOptions {
        creates_path: true,
        ..SetOptions::default()
    };
    let set = |at: &str, value: &str| {
        let (new, notes) = set_in(Hcl::Terraform, text, (at, value), options).unwrap();
        let line = new.lines().find(|line| !text.contains(line)).unwrap_or_default();
        (line.trim().to_string(), notes.last().cloned().unwrap_or_default())
    };
    let one = ": 1 word in the new value got quotes, --yaml writes it as it is";
    let two = ": 2 words in the new value got quotes, --yaml writes them as they are";
    for (at, value, expected, note) in [
        ("tags", "{Name: web2}", "tags = {Name: \"web2\"}", one),
        (
            "tags",
            "{ Name = web2, n = 5 }",
            "tags = { Name = \"web2\", n = 5 }",
            one,
        ),
        ("tags", "{Name: \"web2\"}", "tags = {Name: \"web2\"}", ""),
        ("tags", "{Name: var.x}", "tags = {Name: var.x}", ""),
        (
            "tags",
            "{Name: my web, b: [t3.large, true]}",
            "tags = {Name: \"my web\", b: [\"t3.large\", true]}",
            two,
        ),
        ("tags", "{Name: nginx:1.29}", "tags = {Name: \"nginx:1.29\"}", one),
        ("tags", "{Name: lower(web)}", "tags = {Name: lower(web)}", ""),
        ("ids", "[10.0.0.0/8, \"b\"]", "ids  = [\"10.0.0.0/8\", \"b\"]", one),
        (
            "lifecycle.ignore_changes",
            "[tags, ami]",
            "ignore_changes = [tags, ami]",
            "",
        ),
        (
            "script",
            "[my_file.txt]",
            "script = [my_file.txt]",
            ": a part of the new value is an expression now, quotes make it a text",
        ),
    ] {
        let (line, said) = set(&format!("resource.a.b.{at}"), value);
        assert_eq!(line, expected, "{value}");
        if note.is_empty() {
            assert!(!said.contains("new value"), "{value}: {said}");
        } else {
            assert_eq!(said, format!("resource.a.b.{at}{note}"));
        }
    }
    let (_, note) = set("module.net", "{source: \"a\", version: 1.2}");
    assert_eq!(note, format!("module.net{one}"));
    let keys = set("variable.x", "{type: string, default: abc}");
    assert_eq!(
        keys.1,
        "variable.x: 1 word in the new value got quotes, --yaml writes it as it is"
    );
    let values = |value: &str| {
        set_in(Hcl::Variables, "a = 1\n", ("b", value), SetOptions::default())
            .unwrap()
            .0
    };
    assert_eq!(values("var.x"), "a = 1\nb = \"var.x\"\n");
    assert_eq!(values("{c: d}"), "a = 1\nb = {c: \"d\"}\n");
    assert_eq!(values("[1, true]"), "a = 1\nb = [1, true]\n");
}

#[test]
fn hcl_and_its_json_have_no_difference() {
    let text = "a = 1\nb = 1.0\nc = 2.50\nd = var.x\ne = \"x-${ var.y }\"\nf = null\ng = [true]\nh = \"1\"\nin {\n  x = 80\n}\nn \"m\" {}\nn \"m\" {}\no = { (var.k) = 1, \"p-${var.q}\" = 2 }\np = var.x ? 1 : <<-E\n  r\nE\nq { name = var.x }\nq { name = var.y }\n";
    let tree = parse_hcl(text).valid().unwrap();
    let whole = JsonWriter::new(&tree)
        .write(tree.first_root().unwrap(), &Path::default())
        .unwrap();
    // a map can stand for a single block too
    let yaml = whole.replace("[{\"x\": 80}]", "{\"x\": 80}");
    let differences = |other: &str| {
        let other = crate::parse(other);
        let one = crate::compare::Data::read_beside(&tree, &other).unwrap();
        let two = crate::compare::Data::read_beside(&other, &tree).unwrap();
        let there = crate::compare::compare(&one, &two).differences;
        let back = crate::compare::compare(&two, &one).differences;
        assert_eq!(there.len(), back.len());
        there.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")
    };
    let options = SetOptions::default();
    let at_p = JsonWriter::new(&tree).write(tree.find(0, &path("p")).unwrap().value, &path("p"));
    let at_p = format!("[{}, {{}}]", at_p.unwrap());
    let (new, _) = set_in(Hcl::Plain, "s = 1\n", ("s", &at_p), options).unwrap();
    assert_eq!(new, "s = [var.x ? 1 : <<-E\n  r\nE\n, {}]\n");
    for (old, new, expected) in [
        ("", "", ""),
        ("\"h\": \"1\"", "\"h\": 1", "~ h: \"1\" -> 1"),
        ("\"d\": \"${var.x}\"", "\"d\": \"var.x\"", "~ d: var.x -> var.x"),
        ("2.50", "2.51", "~ c: 2.50 -> 2.51"),
        ("{\"x\": 80}", "{\"x\": 81}", "~ in.x: 80 -> 81"),
        ("[{}, {}]", "[{}]", "- n.m[1]: {}"),
    ] {
        for json in [&whole, &yaml] {
            let found = differences(&json.replace(old, new));
            assert_eq!(found.replace("in[0]", "in"), expected, "{new}");
        }
    }
}

#[test]
fn an_empty_list_removes_all_blocks_of_a_name() {
    let text = "p \"a\" {}\np \"b\" { x = 1 }\n\nq \"c\" {\n  in {}\n}\n";
    for (at, expected) in [
        ("p.a", text.replace("p \"a\" {}\n", "")),
        ("p.b", text.replace("p \"b\" { x = 1 }\n", "")),
        ("q.c", text.split("\nq").next().unwrap().to_string()),
        ("q.c.in", text.replace("  in {}\n", "")),
    ] {
        let (new, _) = set_in(Hcl::Plain, text, (at, "[]"), SetOptions::default()).unwrap();
        assert_eq!(new, expected, "{at}");
    }
}

#[test]
fn a_block_is_shown_with_what_stands_beside_its_braces() {
    for text in [
        "a { x = 1\n  y = 2\n}\n",
        "a {\n  x = 1\n  y = 2 }\n",
        "a { x = 1\n  y = 2 }\n",
    ] {
        let shown = value(text, "a");
        let lines: Vec<_> = shown.lines().map(str::trim).collect();
        assert_eq!(lines, ["x = 1", "y = 2"], "{text}");
    }
    assert_eq!(value("a { # x\n  y = 2\n}\n", "a"), "y = 2\n");
}

/// Terraform takes the blanks away that all lines behind `<<-` have.
#[test]
fn a_long_text_keeps_its_own_margin() {
    let text = "a = <<-EOT\n    o\n    p\n  EOT\n";
    let as_text = SetOptions {
        read_as: ReadAs::Text,
        creates_path: false,
    };
    for value in ["\tx\n", "  x\n\n    y\n", "\n\tx\n  y\n", "\u{a0}x\n"] {
        let (new, _) = set_in(Hcl::Plain, text, ("a", value), as_text).unwrap();
        assert_eq!(new, format!("a = <<EOT\n{value}  EOT\n"), "{value:?}");
        assert_eq!(self::value(&new, "a"), value);
    }
    for value in ["x\n\ty\n", "  x\ny\n", "\n"] {
        let (new, _) = set_in(Hcl::Plain, text, ("a", value), as_text).unwrap();
        assert!(new.starts_with("a = <<-EOT\n"), "{new}");
        assert_eq!(self::value(&new, "a"), value);
    }
}

/// A script with `${HOME}` in it is no template of Terraform.
#[test]
fn text_and_stdin_write_a_text_also_in_place_of_a_long_one() {
    let as_read = |read_as| SetOptions {
        read_as,
        creates_path: false,
    };
    for (start, margin) in [("<<-EOT", "    "), ("<<EOT", "")] {
        let text = format!("a = {start}\n{margin}o\n  EOT\n");
        for (value, written) in [
            ("echo ${HOME}\n", "echo $${HOME}\n"),
            ("%{ if x }\n", "%%{ if x }\n"),
            ("a ${\n", "a $${\n"),
            ("$${x} $x 5%\n", "$$${x} $x 5%\n"),
        ] {
            let (new, _) = set_in(Hcl::Plain, &text, ("a", value), as_read(ReadAs::Text)).unwrap();
            assert_eq!(new, format!("a = {start}\n{margin}{written}  EOT\n"), "{value:?}");
        }
        // without --text, it stays what Terraform reads
        let (new, _) = set_in(Hcl::Plain, &text, ("a", "a ${var.b}\n"), as_read(ReadAs::LikeBefore)).unwrap();
        assert_eq!(new, format!("a = {start}\n{margin}a ${{var.b}}\n  EOT\n"));
    }
}

/// Terraform leaves a line with only blanks as it is.
#[test]
fn a_line_with_only_blanks_gets_no_margin() {
    let text = "a = <<-EOT\n    o\n  EOT\n";
    for value in ["x\n  \ny\n", "x\n \n", "  \n"] {
        let (new, _) = set_in(Hcl::Plain, text, ("a", value), SetOptions::default()).unwrap();
        assert_eq!(
            new,
            format!(
                "a = <<-EOT\n{}  EOT\n",
                value.replace('x', "    x").replace('y', "    y")
            )
        );
        assert_eq!(self::value(&new, "a"), value);
    }
}

#[test]
fn a_key_with_an_expression_is_found_in_each_form() {
    let creates = SetOptions {
        read_as: ReadAs::LikeBefore,
        creates_path: true,
    };
    for (key, typed) in [
        ("(var.k)", "\"${(var.k)}\""),
        ("(var.k)", "\"${var.k}\""),
        ("\"${var.k}\"", "\"(var.k)\""),
        ("(\"x-${var.k}\")", "\"${\\\"x-${var.k}\\\"}\""),
    ] {
        let text = format!("locals {{\n  a = {{\n    {key} = 1\n    b = 1\n  }}\n}}\n");
        let (new, notes) = set_in(Hcl::Terraform, &text, (&format!("locals.a.{typed}"), "2"), creates).unwrap();
        assert_eq!(new, text.replacen("= 1", "= 2", 1), "{typed}");
        assert!(notes.is_empty(), "{notes:?}");
    }
    let text = "locals {\n  a = {\n    (var.k) = { c = 1 }\n  }\n}\n";
    let (new, _) = set_in(Hcl::Terraform, text, ("locals.a.\"${var.k}\".d", "2"), creates).unwrap();
    assert_eq!(new, text.replace("c = 1 }", "c = 1, d = 2 }"));
    // another expression, and a text
    for typed in ["\"${var.x}\"", "\"x-${var.k}\"", "\"$${var.k}\""] {
        let (new, _) = set_in(Hcl::Terraform, text, (&format!("locals.a.{typed}"), "2"), creates).unwrap();
        assert!(new.contains(&format!("{typed} = 2")), "{new}");
    }
}

#[test]
fn a_text_with_the_end_mark_in_it_is_written_in_quotes() {
    for text in ["a = <<-EOT\n    o\n  EOT\n", "a = <<EOT\no\nEOT\n"] {
        for (value, expected) in [("x\nEOT\ny\n", "x\\nEOT\\ny\\n"), ("  EOT \n", "  EOT \\n")] {
            let (new, _) = set_in(Hcl::Plain, text, ("a", value), SetOptions::default()).unwrap();
            assert_eq!(new, format!("a = \"{expected}\"\n"));
            assert_eq!(self::value(&new, "a"), value);
        }
        let (new, _) = set_in(Hcl::Plain, text, ("a", "EOT x\n"), SetOptions::default()).unwrap();
        assert!(new.contains("EOT x\n"), "{new}");
    }
}

#[test]
fn a_key_with_an_expression_is_written_as_paths_shows_it() {
    let creates = SetOptions {
        read_as: ReadAs::LikeBefore,
        creates_path: true,
    };
    let text = "locals {\n  a = {\n    b = 1\n  }\n}\n";
    for (key, expected) in [
        ("\"${var.n}\"", Ok("\"${var.n}\" = 2")),
        ("\"${(var.n)}\"", Ok("\"${(var.n)}\" = 2")),
        ("\"x-${var.n}\"", Ok("\"x-${var.n}\" = 2")),
        ("\"(var.n)\"", Ok("(var.n) = 2")),
        ("\"(old)\"", Ok("\"(old)\" = 2")),
        ("\"$${x}\"", Ok("\"$${x}\" = 2")),
        ("\"50%\"", Ok("\"50%\" = 2")),
        ("\"(var.n)\".c", Ok("(var.n) = { c = 2 }")),
        (
            "\"${x\"",
            Err("${x cannot be a key, because a ${ or %{ in it starts nothing"),
        ),
        (
            "c.\"${x\"",
            Err("${x cannot be a key, because a ${ or %{ in it starts nothing"),
        ),
    ] {
        let new = set_in(Hcl::Terraform, text, (&format!("locals.a.{key}"), "2"), creates).map(|(text, _)| text);
        match expected {
            Ok(line) => assert_eq!(new, Ok(text.replace("b = 1", &format!("b = 1\n    {line}"))), "{key}"),
            Err(words) => assert!(new.unwrap_err().contains(words), "{key}"),
        }
    }
    // a file with such a key can be changed too
    let text = "a = { \"$${x}\" = 1, b = 1 }\n";
    let new = set_in(Hcl::Plain, text, ("a.b", "2"), SetOptions::default()).map(|(text, _)| text);
    assert_eq!(new, Ok(text.replace("b = 1", "b = 2")));
}

#[test]
fn json_gives_each_new_key_of_a_map_its_form() {
    let text = "a \"b\" {\n  tags = {\n    x = 1\n  }\n}\n";
    let new = "{\"tags\": {\"x\": 1, \"${f(y)}\": 2, \"g(y)\": 3, \"${var.n}\": 4, \"${(var.n)}\": 5}, \"o\": {\"(var.n)\": 6}}";
    let expected = "a \"b\" {\n  tags = {\n    x = 1\n    f(y) = 2\n    \"g(y)\" = 3\n    \"${var.n}\" = 4\n    (var.n) = 5\n  }\n  o = { \"(var.n)\" = 6 }\n}\n";
    let without_blanks = |text: &str| {
        text.split(' ')
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (new, _) = set_in(Hcl::Plain, text, ("a.b", new), SetOptions::default()).unwrap();
    assert_eq!(without_blanks(&new), without_blanks(expected), "{new}");
    let both = "{\"tags\": {\"${f(y)}\": 2, \"f(y)\": 3}}";
    let problem = set_in(Hcl::Plain, text, ("a.b", both), SetOptions::default()).unwrap_err();
    assert!(problem.contains("the new value has the key f(y) twice"), "{problem}");
}

#[test]
fn a_new_list_keeps_the_lines_of_the_old_one() {
    const LIST: &str = "a \"b\" {\n  l = [ # all\n    \"x\", # one\n    # about y\n    \"y\",\n\n    { c = 1 }\n  ]\n  m = [1, 2]\n}\n";
    let gone = "1 comment in the old value is gone";
    for (at, new, old, expected, note) in [
        // the last one has no comma, as before
        (
            "l",
            "[\"x\", \"y\", { c = 1 }, var.z]",
            "{ c = 1 }\n",
            "{ c = 1 },\n    var.z\n",
            "",
        ),
        ("l", "[\"x\", \"y\"]", "\"y\",\n\n    { c = 1 }\n", "\"y\"\n", ""),
        ("l", "[\"x\", {\"c\": 1}]", "    # about y\n    \"y\",\n", "", gone),
        (
            "l",
            "[\"w\", \"x\", \"z\", {\"c\": 1}]",
            "    # about y\n    \"y\",\n",
            "    \"z\",\n",
            gone,
        ),
        ("l", "[]", "", "", "3 comments in the old value are gone"),
        ("m", "[1, 3]", "[1, 2]", "[1, 3]", ""),
        ("l", "[\n    1\n  ]", "", "", "3 comments in the old value are gone"),
    ] {
        let (text, notes) = set_in(Hcl::Plain, LIST, (&format!("a.b.{at}"), new), SetOptions::default()).unwrap();
        let expected = match old {
            "" => {
                let (before, rest) = LIST.split_once("[ #").unwrap();
                format!("{before}{new}{}", rest.split_once("\n  ]").unwrap().1)
            }
            _ => LIST.replace(old, expected),
        };
        let expected = match new.starts_with("[\"w\"") {
            true => expected.replace("    \"x\"", "    \"w\",\n    \"x\""),
            false => expected,
        };
        assert_eq!((text, notes.concat().as_str()), (expected, note), "{new}");
    }
}

#[test]
fn a_new_map_keeps_the_lines_of_the_old_one() {
    const TAGS: &str = "a \"b\" {\n  tags = {\n    Name = \"x\" # stays\n    # who pays\n    Team = \"ops\"\n  }\n  size = { x = 1 }\n}\n";
    for (at, new, old, expected) in [
        ("tags", "{ Name = \"x\", Team = \"web\" }", "\"ops\"", "\"web\""),
        (
            "tags",
            "{\"Name\": \"x\", \"Env\": \"test\"}",
            "    # who pays\n    Team = \"ops\"\n",
            "    Env  = \"test\"\n",
        ),
        // somebody has given the form
        (
            "tags",
            "{\n    Name = \"y\"\n  }",
            "\"x\" # stays\n    # who pays\n    Team = \"ops\"",
            "\"y\"",
        ),
        ("size", "{ x = 2, y = 3 }", "{ x = 1 }", "{ x = 2, y = 3 }"),
    ] {
        let new = set_in(Hcl::Plain, TAGS, (&format!("a.b.{at}"), new), SetOptions::default());
        assert_eq!(new.map(|(text, _)| text), Ok(TAGS.replace(old, expected)));
    }
    for (new, form) in [("{}", "tags = {}\n"), ("merge(var.a, {})", "tags = merge(var.a, {})\n")] {
        let options = SetOptions {
            read_as: ReadAs::Yaml,
            creates_path: false,
        };
        let (new, notes) = set_in(Hcl::Plain, TAGS, ("a.b.tags", new), options).unwrap();
        assert!(new.contains(form) && notes[0].contains("2 comments"), "{new} {notes:?}");
    }
}
