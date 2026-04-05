//! The commands that also know HCL, the language of Terraform.

#[cfg(test)]
mod workplace;

use workplace::Workplace;

const MAIN: &str = "# web\nresource \"aws_instance\" \"web\" {\n  ami   = \"ami-1\" // new\n  count = var.count\n\n  ingress {\n    from_port = 80\n  }\n  ingress {\n    from_port = 443\n  }\n}\n";

fn place() -> Workplace {
    Workplace::new(&[
        ("main.tf", MAIN),
        ("a.yml", "a: 1\n"),
        ("broken.tf", "a = 1\nb {\n"),
        ("old.hcl", "a: no # x\nb:\n  c: 2\n"),
    ])
}

#[test]
fn values_are_read_and_changed_by_blocks_and_labels() {
    let place = place();
    let first = "resource.aws_instance.web.ami\tami-1\nresource.aws_instance.web.count\tvar.count\n\
                 resource.aws_instance.web.ingress[0].from_port\t80\nresource.aws_instance.web.ingress[1].from_port\t443\n";
    place.run(&["paths", "main.tf"]).expect(0, first, &[]);
    let port = "resource.aws_instance.web.ingress[from_port=443].from_port";
    place.run(&["get", "main.tf", port]).expect(0, "443\n", &[]);
    place
        .run(&["set", "main.tf", port, "8443"])
        .says(0, &["1 line changed"]);
    let ami = ["set", "main.tf", "resource.aws_instance.web.ami", "ami-2"];
    place.run(&ami).says(0, &["1 line changed"]);
    assert_eq!(
        place.read("main.tf"),
        MAIN.replace("443", "8443").replace("ami-1", "ami-2")
    );
    let first = ["delete", "main.tf", "resource.aws_instance.web.ingress[0]"];
    place.run(&first).says(0, &["3 lines removed"]);
}

#[test]
fn a_broken_file_is_explained_and_stays() {
    let place = place();
    place.run(&["lint", "main.tf"]).expect(0, "", &[]);
    place.run(&["lint", "broken.tf"]).says(1, &[]);
    place
        .run(&["set", "broken.tf", "a", "2"])
        .says(2, &["this is not valid HCL"]);
    assert_eq!(place.read("broken.tf"), "a = 1\nb {\n");
    let message = "this is HCL, and only get, paths, set, delete and lint can read it";
    place.run(&["split", "main.tf"]).says(2, &[message]);
}

#[test]
fn what_worked_before_still_works() {
    let place = place();
    place.run(&["lint", "."]).expect(0, "", &["1 file"]);
    place.run(&["get", "old.hcl", "b.c"]).expect(0, "2\n", &[]);
    place.run(&["set", "old.hcl", "b.c", "3"]).says(0, &[]);
    assert_eq!(place.read("old.hcl"), "a: no # x\nb:\n  c: 3\n");
    place.run(&["split", "old.hcl", "-o", "parts"]).says(0, &[]);
}
