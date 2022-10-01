//! Writes files as the program does, for tests that kill it, start it several times or put links in its way.
//!
//! - `writer FOLDER LETTER` writes 20 files that hold only this letter, half of them in the folder `sub`
//! - `writer FOLDER LETTER FILE` writes only this file
//! - `writer --add FILE LINE` reads a file and writes it again with one line more

use std::path::Path;
use std::process::ExitCode;
use ymlio::files::{Options, Outcome, Planned, Problems, change_file, write};

const SIZE: usize = 64 << 10;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let options = Options {
        force: true,
        ..Options::default()
    };
    let result = match arguments.as_slice() {
        ["--add", file, line] => add(Path::new(file), line, &options),
        [folder, letter] => {
            let name = |number| format!("{}part-{number:02}.yml", if number % 2 == 1 { "sub/" } else { "" });
            let planned = (0..20)
                .map(|number| Planned::file(name(number), letter.repeat(SIZE)))
                .collect();
            write(Path::new(folder), planned, &options)
        }
        [folder, letter, file] => write(
            Path::new(folder),
            vec![Planned::file(*file, letter.repeat(SIZE))],
            &options,
        ),
        _ => {
            eprintln!("usage: writer FOLDER LETTER [FILE] or writer --add FILE LINE");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(outcome) => {
            outcome.notes.iter().for_each(|note| eprintln!("note: {note}"));
            ExitCode::SUCCESS
        }
        Err(problems) => {
            eprintln!("{problems}");
            ExitCode::FAILURE
        }
    }
}

fn add(file: &Path, line: &str, options: &Options) -> Result<Outcome, Problems> {
    change_file(file, options, |old| Ok([old, line.as_bytes(), b"\n"].concat()))
}
