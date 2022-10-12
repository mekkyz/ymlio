//! The history of one value of a YAML file through git, until the command `ymlio log` is there.

use std::io::{IsTerminal, Write};
use std::process::ExitCode;
use ymlio::history::{Layout, Request, history, to_json, to_text};
use ymlio_core::{Problem, Result};

const HELP: &str = "\
The history of one value of a YAML file through git.

log FILE PATH    the commits that changed this value, or the values below this key
log FILE:LINE    the same for the value in this line, also FILE:LINE:COLUMN
log FILE         each value of the file with its last change

  -n, --number N       only the newest N commits, without a path N values
      --since TIME     only changes since then, such as 2026-08-01 or \"2 weeks ago\"
  -p, --patch          show the lines of each change
      --comments       list commits that changed nothing but a comment too
      --document NAME  the document, if the file has several: its number or its name
      --format FORMAT  text (default) or json
      --color WHEN     auto (default), always or never
  -h, --help           this text
";

#[derive(Default)]
struct Arguments {
    request: Request,
    wants_help: bool,
    wants_json: bool,
    colour: Option<bool>,
}

fn wrong(message: String) -> Problem {
    Problem::new("wrong-use", message, "log --help shows all options")
}

fn read_arguments(arguments: impl Iterator<Item = String>) -> Result<Arguments> {
    let mut found = Arguments::default();
    let mut names = Vec::new();
    let mut arguments = arguments.peekable();
    let mut has_options = true;
    while let Some(argument) = arguments.next() {
        if !has_options || !argument.starts_with('-') || argument == "-" {
            names.push(argument);
            continue;
        }
        let (option, inline) = match argument.split_once('=') {
            Some((option, value)) if option.starts_with("--") => (option.to_string(), Some(value.to_string())),
            _ => match argument.strip_prefix("-n").filter(|number| !number.is_empty()) {
                Some(number) => ("-n".to_string(), Some(number.to_string())),
                None => (argument, None),
            },
        };
        let has_inline = inline.is_some();
        let mut value = || {
            let next = inline.clone().or_else(|| arguments.next());
            next.ok_or_else(|| wrong(format!("{option} needs a value")))
        };
        match option.as_str() {
            "-n" | "--number" => {
                let number = value()?;
                let parsed = number.parse().map_err(|_| wrong(format!("{number} is no number")))?;
                found.request.most = Some(parsed);
            }
            "--since" => found.request.since = Some(value()?),
            "--document" => found.request.document = Some(value()?),
            "--format" => match value()?.as_str() {
                "json" => found.wants_json = true,
                "text" => found.wants_json = false,
                other => return Err(wrong(format!("there is no format {other}, only text and json"))),
            },
            "--color" => match value()?.as_str() {
                "always" => found.colour = Some(true),
                "never" => found.colour = Some(false),
                "auto" => found.colour = None,
                other => return Err(wrong(format!("{other} is not auto, always or never"))),
            },
            _ if has_inline => return Err(wrong(format!("there is no option {option} with a value"))),
            "-p" | "--patch" => found.request.has_lines = true,
            "--comments" => found.request.has_comments = true,
            "-h" | "--help" => found.wants_help = true,
            "--" => has_options = false,
            other => return Err(wrong(format!("there is no option {other}"))),
        }
    }
    let mut names = names.into_iter();
    if let Some(file) = names.next() {
        found.request.file = file;
    } else if !found.wants_help {
        return Err(wrong("the file is missing".into()));
    }
    found.request.path = names.next();
    match names.next() {
        Some(other) => Err(wrong(format!("{other} is too much, there is one file and one path"))),
        None => Ok(found),
    }
}

/// Colours only for people: in a terminal, and not where somebody or a build server switched them off.
fn has_colour() -> bool {
    let is_set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    let is_dumb = std::env::var_os("TERM").is_some_and(|terminal| terminal == "dumb");
    std::io::stdout().is_terminal() && !is_set("NO_COLOR") && !is_set("CI") && !is_dumb
}

/// The columns of the terminal. In a pipe or a file there is no limit.
fn width() -> Option<usize> {
    const LEAST: usize = 40;
    const USUAL: usize = 80;
    let output = std::io::stdout();
    if !output.is_terminal() {
        return None;
    }
    let asked = terminal_size::terminal_size_of(&output).map(|(width, _)| usize::from(width.0));
    let named = || std::env::var("COLUMNS").ok()?.parse().ok();
    Some(asked.or_else(named).unwrap_or(USUAL).max(LEAST))
}

fn run() -> Result<()> {
    let arguments = std::env::args_os().skip(1);
    let arguments: std::result::Result<Vec<_>, _> = arguments.map(std::ffi::OsString::into_string).collect();
    let arguments = arguments.map_err(|_| wrong("an argument is not UTF-8".into()))?;
    let arguments = read_arguments(arguments.into_iter())?;
    if arguments.wants_help {
        print(HELP);
        return Ok(());
    }
    let report = history(&arguments.request)?;
    if arguments.wants_json {
        print(&to_json(&report));
        return Ok(());
    }
    let layout = Layout {
        width: width(),
        has_colour: arguments.colour.unwrap_or_else(has_colour),
        has_lines: arguments.request.has_lines,
    };
    print(&to_text(&report, &layout));
    if report.changes.is_empty() {
        eprintln!("note: nothing was changed in this time");
    }
    for note in &report.notes {
        eprintln!("note: {}", ymlio_core::text::visible(note));
    }
    Ok(())
}

/// A reader such as `head` may stop early, that is no mistake.
fn print(text: &str) {
    let _ = std::io::stdout().lock().write_all(text.as_bytes());
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("error: {problem}");
            if !problem.hint.is_empty() {
                eprintln!("\n  tip: {}", ymlio_core::text::visible(&problem.hint));
            }
            ExitCode::from(2)
        }
    }
}
