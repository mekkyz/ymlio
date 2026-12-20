//! Writes files like the program, for scripts that kill it or start it many times at once.

use std::path::Path;
use std::process::ExitCode;
use ymlio::files::{Options, Outcome, Planned, Problems, read_file, write, write_file};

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
        // 20 files with only this letter, half of them in a folder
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

/// Adds a line, and tries again if another writer was faster.
fn add(file: &Path, line: &str, options: &Options) -> Result<Outcome, Problems> {
    loop {
        let old = read_file(file)?;
        let new = [&old, line.as_bytes(), b"\n"].concat();
        match write_file(file, new, Some(old), options) {
            Err(Problems(problems)) if problems.iter().any(|problem| problem.code == "changed") => {}
            result => return result,
        }
    }
}
