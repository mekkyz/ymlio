//! The built program from outside.

use std::process::Command;

#[test]
fn says_that_it_is_not_ready() {
    let output = Command::new(env!("CARGO_BIN_EXE_ymlio")).arg("split").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8(output.stderr).unwrap().contains("not ready yet"));
}
