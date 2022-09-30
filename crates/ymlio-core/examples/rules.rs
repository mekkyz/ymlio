//! `rules lint [--format text|json|github|sarif] [--ignore RULE,...] FILE...`, `rules diff OLD NEW`, `rules why FILE PATH`
//! and `rules lines OLD NEW`, to compare the answers with those of other programs. The exit code is 0 without and 1 with a
//! finding or a difference, 2 is an error.

use std::process::ExitCode;
use ymlio_core::compare::{Data, compare};
use ymlio_core::lint::{Checked, Format, Rule, lint};
use ymlio_core::preview::Preview;
use ymlio_core::suggest::paths;
use ymlio_core::why::why;
use ymlio_core::{Path, Problem, Result, parse, text};

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match words.as_slice() {
        ["lint", options @ ..] => run_lint(options),
        ["diff", old, new] => run_diff(old, new),
        ["why", name, path] => run_why(name, path),
        ["lines", old, new] => run_lines(old, new),
        _ => Err(Problem::new(
            "usage",
            "write lint, diff, why or lines and the names of files",
            "",
        )),
    };
    match result {
        Ok(is_clean) => ExitCode::from(u8::from(!is_clean)),
        Err(problem) => {
            eprintln!("error: {problem}");
            if !problem.hint.is_empty() {
                eprintln!("  tip: {}", text::visible(&problem.hint));
            }
            ExitCode::from(2)
        }
    }
}

fn read(name: &str) -> Result<Vec<u8>> {
    let unreadable = |error: std::io::Error| Problem::new("unreadable", format!("{name}: {error}"), "");
    if name != "-" {
        return std::fs::read(name).map_err(unreadable);
    }
    let mut data = Vec::new();
    std::io::Read::read_to_end(&mut std::io::stdin(), &mut data).map_err(unreadable)?;
    Ok(data)
}

fn shown_name(name: &str) -> &str {
    if name == "-" { "standard input" } else { name }
}

fn run_lint(options: &[&str]) -> Result<bool> {
    let (mut format, mut ignored, mut names) = (Format::Text, Vec::<Rule>::new(), Vec::new());
    let mut options = options.iter();
    while let Some(option) = options.next() {
        let mut value = || options.next().copied().unwrap_or_default();
        match *option {
            "--format" => format = value().parse()?,
            "--ignore" => ignored.extend(value().split(',').map(str::parse).collect::<Result<Vec<Rule>>>()?),
            name => names.push(name),
        }
    }
    let mut files = Vec::new();
    for name in names {
        let name_in_message = |problem: Problem| Problem {
            message: format!("{}: {problem}", shown_name(name)),
            place: None,
            ..problem
        };
        let report = lint(&read(name)?, &ignored).map_err(name_in_message)?;
        if let Some(place) = report.template {
            eprintln!(
                "note: {}: template, not checked (line {} is no YAML before the template has run)",
                shown_name(name),
                place.line
            );
        }
        files.push(Checked {
            name: shown_name(name).to_string(),
            findings: report.findings,
        });
    }
    print!("{}", format.write(&files));
    Ok(files.iter().all(|file| file.findings.is_empty()))
}

fn run_diff(old: &str, new: &str) -> Result<bool> {
    let contents = [read(old)?, read(new)?];
    let in_file = |name: &str, problem: Problem| {
        Problem::new(
            problem.code,
            format!("{}: {problem}", shown_name(name)),
            problem.hint.clone(),
        )
    };
    let [old_text, new_text] = &contents;
    let old_tree = parse(text::decode(old_text).map_err(|problem| in_file(old, problem))?);
    let new_tree = parse(text::decode(new_text).map_err(|problem| in_file(new, problem))?);
    for (name, tree) in [(old, &old_tree), (new, &new_tree)] {
        if let Some(problem) = tree.problems().first() {
            let message = format!("{}: this is not valid YAML: {problem}", shown_name(name));
            return Err(Problem::new(problem.code, message, problem.hint.clone()));
        }
    }
    let old_data = Data::read(&old_tree).map_err(|problem| in_file(old, problem))?;
    let new_data = Data::read(&new_tree).map_err(|problem| in_file(new, problem))?;
    let report = compare(&old_data, &new_data);
    for difference in &report.differences {
        println!("{difference}");
    }
    if report.differences.is_empty() {
        eprintln!("no difference in meaning");
    } else if !report.is_complete {
        let shown = report.differences.len();
        eprintln!("there are more differences, only the first {shown} are shown");
    }
    Ok(report.differences.is_empty())
}

fn run_why(name: &str, path: &str) -> Result<bool> {
    let content = read(name)?;
    let tree = parse(text::decode(&content)?);
    let path: Path = path.parse()?;
    let with_hint = |mut problem: Problem| {
        if let Some(path) = paths(&tree, 0, &path).first() {
            problem.hint = format!("did you mean {path}");
        }
        problem
    };
    print!("{}", why(&tree, 0, &path).map_err(with_hint)?);
    Ok(true)
}

fn run_lines(old: &str, new: &str) -> Result<bool> {
    let contents = [read(old)?, read(new)?];
    let [old_text, new_text] = &contents;
    let preview = Preview::new(text::decode(old_text)?, text::decode(new_text)?, 3);
    print!("{}", preview.unified(old, new));
    eprintln!("{}", preview.summary());
    Ok(preview.hunks.is_empty())
}
