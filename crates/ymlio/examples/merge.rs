//! Merges two changed YAML files, until the command `ymlio merge` is there.

use std::path::PathBuf;
use std::process::ExitCode;
use ymlio::files::Problems;
use ymlio::merging::{FromGit, Request, SetupPlace, SetupReport, install, merge_files, merge_for_git, uninstall};
use ymlio_core::Problem;
use ymlio_core::text::visible;

const HELP: &str = "\
Merge two changed versions of a YAML file, entry by entry.

  merge BASE OURS THEIRS             print the result
  merge BASE OURS THEIRS -o FILE     write it into FILE
  merge --install [--global]         let git use it for *.yml and *.yaml
  merge --uninstall [--global]       take that back

BASE is the version that both others come from. Changes at different paths are both taken. A different change at the same
path is a conflict with the usual marks. Nothing is written without a proof that the result is BASE with exactly the
changes of both files.

  -o, --output FILE    where the result goes, also OURS itself
  -n, --dry-run        write nothing and only show the list
  -f, --force          overwrite a FILE that holds something else
  -h, --help           this text

The exit code is 0 for a result without a conflict, 1 for a conflict and 2 for an error.

A new version of somebody else's file comes into your own one like this:

  helm show values CHART --version OLD > old.yaml
  helm show values CHART --version NEW > new.yaml
  merge old.yaml my-values.yaml new.yaml -o my-values.yaml
";

fn main() -> ExitCode {
    // the checks look for this word
    std::panic::set_hook(Box::new(|information| eprintln!("panic: {information}")));
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().is_some_and(|first| first == "merge") {
        arguments.remove(0);
    }
    match run(&arguments) {
        Ok(is_clean) => ExitCode::from(u8::from(!is_clean)),
        Err(Problems(problems)) => {
            for problem in problems {
                eprintln!("error: {problem}");
                if !problem.hint.is_empty() {
                    eprintln!("\n  tip: {}", visible(&problem.hint));
                }
            }
            ExitCode::from(2)
        }
    }
}

fn wrong(message: impl Into<String>) -> Problems {
    Problem::new("wrong-use", message, "merge --help shows all options").into()
}

/// True if there is no conflict.
fn run(arguments: &[String]) -> Result<bool, Problems> {
    if arguments.first().is_some_and(|first| first == "--git") {
        return run_for_git(arguments.get(1..).unwrap_or_default());
    }
    let (mut files, mut output) = (Vec::new(), None);
    let (mut dry_run, mut force, mut is_global, mut setup) = (false, false, false, None);
    let mut arguments = arguments.iter();
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(true);
            }
            "-o" | "--output" => {
                let file = arguments
                    .next()
                    .ok_or_else(|| wrong(format!("{argument} needs a file")))?;
                output = Some(PathBuf::from(file));
            }
            "-n" | "--dry-run" => dry_run = true,
            "-f" | "--force" => force = true,
            "--global" => is_global = true,
            "--install" => setup = Some(true),
            "--uninstall" => setup = Some(false),
            option if option.starts_with('-') && option.len() > 1 => {
                return Err(wrong(format!("there is no option {option}")));
            }
            file => files.push(PathBuf::from(file)),
        }
    }
    if let Some(installs) = setup {
        if !files.is_empty() {
            return Err(wrong("--install and --uninstall need no file"));
        }
        return set_up(installs, is_global, dry_run);
    }
    let [base, ours, theirs] = <[PathBuf; 3]>::try_from(files).map_err(|files| {
        wrong(format!(
            "merge needs three files and not {}: BASE OURS THEIRS",
            files.len()
        ))
    })?;
    let has_output = output.is_some();
    let answer = merge_files(&Request {
        base,
        ours,
        theirs,
        output,
        force,
        dry_run,
    })?;
    if dry_run {
        print!("{}", answer.list);
    } else {
        eprint!("{}", answer.list);
        if !has_output {
            print!("{}", answer.text);
        }
    }
    answer.notes.iter().for_each(|note| eprintln!("note: {note}"));
    if answer.conflicts > 0 {
        let number = match answer.conflicts {
            1 => "1 conflict is".to_string(),
            number => format!("{number} conflicts are"),
        };
        let place = if dry_run {
            ""
        } else {
            ", look for <<<<<<< in the result"
        };
        eprintln!("{number} left{place}");
    }
    Ok(answer.conflicts == 0)
}

fn run_for_git(arguments: &[String]) -> Result<bool, Problems> {
    let [base, ours, theirs, size, name, labels @ ..] = arguments else {
        return Err(wrong("git has to hand over more"));
    };
    let label = |place: usize| labels.get(place).cloned().unwrap_or_default();
    let (lines, has_conflict) = merge_for_git(&FromGit {
        base: base.into(),
        ours: ours.into(),
        theirs: theirs.into(),
        size: size.parse().unwrap_or(7),
        name: name.clone(),
        our_label: label(0),
        their_label: label(1),
    })?;
    lines.iter().for_each(|line| eprintln!("{line}"));
    Ok(!has_conflict)
}

fn set_up(installs: bool, is_global: bool, dry_run: bool) -> Result<bool, Problems> {
    let place = if is_global {
        SetupPlace::Everywhere
    } else {
        SetupPlace::Repository(".".into())
    };
    let reports = if installs {
        install(&place, dry_run)?
    } else {
        uninstall(&place, dry_run)?
    };
    show(&reports);
    let scope = if is_global {
        "in all repositories"
    } else {
        "in this repository"
    };
    let option = if is_global { " --global" } else { "" };
    match (installs, reports.is_empty(), dry_run) {
        (true, true, _) => eprintln!("git uses ymlio {scope} already, nothing was changed"),
        (false, true, _) => eprintln!("git does not use ymlio {scope}, nothing was changed"),
        (_, _, true) => eprintln!("nothing was changed, without --dry-run these lines would be"),
        (true, ..) => eprintln!(
            "git uses ymlio now for *.yml and *.yaml {scope}, 'ymlio merge --uninstall{option}' takes it back"
        ),
        (false, ..) => eprintln!("git merges YAML files {scope} as before"),
    }
    Ok(true)
}

fn show(reports: &[SetupReport]) {
    for report in reports {
        println!("{}", visible(&report.file.to_string_lossy()));
        for line in &report.removed {
            println!("  - {}", visible(line));
        }
        for line in &report.added {
            println!("  + {}", visible(line));
        }
    }
}
