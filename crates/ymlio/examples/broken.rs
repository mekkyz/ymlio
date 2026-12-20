//! `broken FILE...` says why each file cannot be read, as every command of the program does.

use std::process::ExitCode;
use ymlio::broken::explain;
use ymlio_core::{parse, text::decode};

fn main() -> ExitCode {
    let mut count = 0_u8;
    for name in std::env::args().skip(1) {
        let content = match std::fs::read(&name) {
            Ok(content) => content,
            Err(error) => {
                eprintln!("error: {name}: {error}");
                return ExitCode::from(2);
            }
        };
        match decode(&content).map(|text| explain(&name, &parse(text))) {
            Ok(Some(broken)) => println!("error: {broken}\n"),
            Ok(None) => continue,
            Err(problem) => println!("error: {name}: {problem}\n"),
        }
        count = 1;
    }
    ExitCode::from(count)
}
