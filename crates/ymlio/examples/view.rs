//! Opens the interactive view, until the program itself does that.
//!
//! - `view FILE` opens a file, `view -` standard input, and `view` lets you choose one
//! - `--plain` asks and answers line by line, `--no-mouse` leaves the mouse to the terminal
//! - `--line NUMBER` and `--column NUMBER` name the place to start, `--theme dark|light|terminal` names the colours

use std::path::PathBuf;
use std::process::ExitCode;
use ymlio::view::{Colours, Options, choose, has_person, open};
use ymlio_core::{Problem, Result};

fn read_arguments() -> Result<(Option<PathBuf>, Options)> {
    let wrong = |message: String| Problem::new("wrong-use", message, "view [FILE] [--plain] [--no-mouse]");
    let (mut file, mut options) = (None, Options::default());
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().unwrap_or_default();
        match argument.as_str() {
            "--plain" => options.is_plain = true,
            "--no-mouse" => options.without_mouse = true,
            "--line" => options.line = value().parse().ok(),
            "--column" => options.column = value().parse().ok(),
            "--theme" => {
                options.colours = match value().as_str() {
                    "dark" => Colours::Dark,
                    "light" => Colours::Light,
                    "terminal" => Colours::Terminal,
                    other => return Err(wrong(format!("there is no theme {other}"))),
                }
            }
            option if option.starts_with("--") => return Err(wrong(format!("there is no option {option}"))),
            name => file = Some(PathBuf::from(name)),
        }
    }
    Ok((file, options))
}

fn run() -> Result<()> {
    let (file, options) = read_arguments()?;
    if !has_person() {
        return Err(Problem::new("no-terminal", "the view needs a terminal", ""));
    }
    let file = match file {
        Some(file) => Some(file),
        None => choose(&options)?,
    };
    file.map_or(Ok(()), |file| open(&file, &options))
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("error: {problem}");
            if !problem.hint.is_empty() {
                eprintln!("\n  tip: {}", problem.hint);
            }
            ExitCode::from(2)
        }
    }
}
