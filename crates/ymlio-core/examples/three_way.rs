//! Merges three files for the checks from outside: `merge BASE OURS THEIRS OUT`. The exit code is 1 for a conflict.

use std::process::ExitCode;
use ymlio_core::text::decode;
use ymlio_core::three_way::{Labels, merge};
use ymlio_core::{Problem, Result};

fn main() -> ExitCode {
    // the checks look for this word
    std::panic::set_hook(Box::new(|information| eprintln!("panic: {information}")));
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match run(&arguments) {
        Ok(has_conflicts) => ExitCode::from(u8::from(has_conflicts)),
        Err(problem) => {
            eprintln!("error: {problem}");
            ExitCode::from(2)
        }
    }
}

fn run(arguments: &[String]) -> Result<bool> {
    let [base, ours, theirs, out] = arguments else {
        return Err(Problem::new("usage", "merge BASE OURS THEIRS OUT", ""));
    };
    let wrong = |error: std::io::Error| Problem::new("file-access", error.to_string(), "");
    let read = |file: &String| std::fs::read(file).map_err(wrong);
    let (base, ours, theirs) = (read(base)?, read(ours)?, read(theirs)?);
    let merged = merge(decode(&base)?, decode(&ours)?, decode(&theirs)?);
    eprintln!("way: {:?}, {} conflicts", merged.way, merged.conflicts());
    merged.notes.iter().for_each(|note| eprintln!("note: {note}"));
    std::fs::write(out, merged.text(&Labels::default())).map_err(wrong)?;
    Ok(merged.has_conflicts())
}
