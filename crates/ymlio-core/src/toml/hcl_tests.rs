use super::{Language, parse_hcl};
use crate::lint::lint_other;
use crate::second_opinion::{SecondOpinion, ask};
use crate::{Editor, Path, ReadAs, SetOptions};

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
    let tree = parse_hcl(MAIN).valid().unwrap();
    let options = SetOptions {
        read_as,
        creates_path: false,
    };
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
        for (name, language) in [
            ("main.tf", Language::Terraform),
            ("main.tofu", Language::Terraform),
            ("x.tfvars", Language::TerraformVariables),
            ("x.tfvars.example", Language::TerraformVariables),
            ("a/terragrunt.HCL", Language::Hcl),
        ] {
            assert_eq!(Language::of(name, text), is_hcl.then_some(language), "{name} {text:?}");
        }
        assert_eq!(Language::of("x.yml", text), None);
    }
}

#[test]
fn what_is_no_value_is_refused() {
    let tags = "resource.aws_instance.web";
    for (at, new, expected) in [
        ("resource.aws_instance.web.count", "1\nx = 2", "the new value"),
        ("resource.aws_instance.web.count", "[1", "not closed"),
        ("resource.aws_instance.web.new", "1", "cannot be added to HCL yet"),
        (tags, "1", "cannot be replaced as a whole"),
    ] {
        let problem = set_as(at, new, ReadAs::Yaml).unwrap_err();
        assert!(problem.contains(expected), "{new}: {problem}");
    }
}

// only the second parser knows the grammar of an expression
#[cfg(feature = "second-opinion")]
#[test]
fn an_expression_with_a_mistake_is_refused() {
    for new in ["1 +", "var.", "var.a b", "local.x ? 1"] {
        let problem = set_as("resource.aws_instance.web.count", new, ReadAs::Yaml).unwrap_err();
        assert!(
            problem.contains("a second parser cannot read the new text"),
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
fn a_mistake_has_its_line() {
    for (text, expected) in [
        ("a {\n  b = 1\n", "line 1, column 3"),
        ("a = \"x\n", "line 1, column 5"),
        ("a = 1\na = 2\n", "line 2, column 1"),
        ("a = <<X\n  b\n", "line 1, column 5"),
        ("a = [1 2\n", "line 1, column 5"),
        ("a = 1 }\n", "line 1, column 7"),
        ("a = 1 /* b\n", "line 1, column 7"),
        ("a\n", "line 1, column 2"),
        ("\"a\" = 1\n", "line 1, column 1"),
        ("a = ${b\n", "line 1, column 6"),
    ] {
        let problem = parse_hcl(text).valid().map(drop).unwrap_err();
        assert!(problem.to_string().contains(expected), "{text}: {problem}");
        let report = lint_other(Language::Hcl, text.as_bytes(), &[]).unwrap();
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
    let report = lint_other(Language::Terraform, text.as_bytes(), &[]).unwrap();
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
