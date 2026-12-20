//! The program ymlio.

use std::process::ExitCode;
use ymlio_core::Problem;

fn main() -> ExitCode {
    let problem = Problem::new(
        "not-ready",
        "version 1.0 is not ready yet",
        "use the last release until then",
    );
    eprintln!("ymlio: {problem}, {}", problem.hint);
    ExitCode::from(2)
}
