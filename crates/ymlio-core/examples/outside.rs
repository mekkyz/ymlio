//! A program for the checks from outside. It has every command that they call, but writes files without the care of the
//! real program. The exit code is 1 for a finding or a difference and 2 for an error.

use std::collections::HashMap;
use std::fs;
use std::path::{Path as Folder, PathBuf};
use std::process::ExitCode;
use ymlio_core::compare::{Data, compare};
use ymlio_core::lint::{Checked, Format, Rule, lint};
use ymlio_core::preview::Preview;
use ymlio_core::suggest::paths;
use ymlio_core::why::why;
use ymlio_core::{
    Changed, Editor, File, Path, Problem, PutBackOptions, Result, SetOptions, SplitOptions, Tree, combine,
    delete_order, is_yaml_name, parse, text,
};

const USAGE: &str = "split FILE [-o DIR], combine FILE... OUT, combine DIR --into FILE, set FILE PATH VALUE..., \
                     delete FILE PATH..., get FILE PATH, patch FILE PATCH, diff OLD NEW, lines OLD NEW, why FILE PATH, \
                     lint [--format FORMAT] [--ignore RULE,...] FILE...";

fn main() -> ExitCode {
    // the checks look for this word
    std::panic::set_hook(Box::new(|information| eprintln!("panic: {information}")));
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    match run(&arguments) {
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

/// True if there is nothing to report.
fn run(arguments: &[&str]) -> Result<bool> {
    match arguments {
        ["lint", options @ ..] => return run_lint(options),
        ["diff", old, new] => return run_diff(old, new),
        ["lines", old, new] => return show_lines(old, new),
        ["why", file, path] => explain_value(file, path),
        ["get", file, path] => get(file, path),
        ["split", file] => split(file, "."),
        ["split", file, "-o", folder] => split(file, folder),
        ["combine", folder, "--into", file] => put_back(folder, file),
        ["combine", inputs @ .., output] if inputs.len() > 1 => combine_files(inputs, output),
        ["set", file, pairs @ ..] if !pairs.is_empty() && pairs.len().is_multiple_of(2) => set(file, pairs),
        ["delete", file, paths @ ..] if !paths.is_empty() => delete(file, paths),
        ["patch", file, patch] => apply_patch(file, patch),
        _ => Err(Problem::new("usage", "this command is not known", USAGE)),
    }?;
    Ok(true)
}

fn file_problem(file: impl std::fmt::Display, error: &std::io::Error) -> Problem {
    Problem::new("file-access", format!("{file}: {error}"), "")
}

fn in_file(name: &str, problem: Problem) -> Problem {
    Problem {
        message: format!("{}: {problem}", shown_name(name)),
        place: None,
        ..problem
    }
}

fn read_bytes(file: &str) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    let result = if file == "-" {
        std::io::Read::read_to_end(&mut std::io::stdin(), &mut data).map(drop)
    } else {
        fs::read(file).map(|content| data = content)
    };
    result.map_err(|error| file_problem(file, &error))?;
    Ok(data)
}

fn read(file: &str) -> Result<String> {
    let bytes = read_bytes(file)?;
    let text = text::decode(&bytes).map_err(|problem| in_file(file, problem))?;
    Ok(text.to_string())
}

fn write(file: &Folder, content: &str) -> Result<()> {
    fs::write(file, content).map_err(|error| file_problem(file.display(), &error))
}

fn create_folder(folder: &Folder) -> Result<()> {
    fs::create_dir_all(folder).map_err(|error| file_problem(folder.display(), &error))
}

fn shown_name(name: &str) -> &str {
    if name == "-" { "standard input" } else { name }
}

fn split(file: &str, folder: &str) -> Result<()> {
    let content = read(file)?;
    let plan = parse(&content).valid()?.plan_split(&SplitOptions::default())?;
    if plan.files().is_empty() && plan.folders().is_empty() {
        let message = "there is nothing to split, the map or the list is empty";
        return Err(Problem::new("nothing-to-split", message, ""));
    }
    for file in plan.files() {
        let target = Folder::new(folder).join(&file.name);
        create_folder(target.parent().unwrap_or(Folder::new(".")))?;
        write(&target, &file.part.text)?;
    }
    for name in plan.folders() {
        create_folder(&Folder::new(folder).join(name))?;
    }
    plan.notes().for_each(|note| eprintln!("note: {note}"));
    Ok(())
}

fn combine_files(inputs: &[&str], output: &str) -> Result<()> {
    let file = |name: &&str| -> Result<File> {
        Ok(File {
            is_text: !is_yaml_name(name),
            ..File::yaml(*name, read(name)?)
        })
    };
    let files = inputs.iter().map(file).collect::<Result<Vec<_>>>()?;
    let changed = combine(&files)?;
    changed.notes.iter().for_each(|note| eprintln!("note: {note}"));
    write(Folder::new(output), &changed.text)
}

/// All files and folders below a folder, with `/` between the parts of their names.
fn below(folder: &Folder, before: &str, files: &mut Vec<(String, PathBuf)>, folders: &mut Vec<String>) -> Result<()> {
    let wrong = |error| file_problem(folder.display(), &error);
    for entry in fs::read_dir(folder).map_err(wrong)? {
        let entry = entry.map_err(wrong)?;
        let name = format!("{before}{}", entry.file_name().to_string_lossy());
        if entry.file_type().map_err(wrong)?.is_dir() {
            below(&entry.path(), &format!("{name}/"), files, folders)?;
            folders.push(name);
        } else {
            files.push((name, entry.path()));
        }
    }
    Ok(())
}

fn put_back(folder: &str, file: &str) -> Result<()> {
    let content = read(file)?;
    let tree = parse(&content).valid()?;
    let plan = tree.plan_split(&SplitOptions::default())?;
    let (mut found, mut folders) = (Vec::new(), Vec::new());
    below(Folder::new(folder), "", &mut found, &mut folders)?;
    let marks: HashMap<&str, bool> = plan
        .files()
        .iter()
        .map(|file| (file.name.as_str(), file.mark.is_some()))
        .collect();
    let is_text = |name: &str| marks.get(name).copied().unwrap_or_else(|| !is_yaml_name(name));
    let part = |(name, place): &(String, PathBuf)| -> Result<File> {
        Ok(File {
            is_text: is_text(name),
            ..File::yaml(name, read(&place.to_string_lossy())?)
        })
    };
    let files = found.iter().map(part).collect::<Result<Vec<_>>>()?;
    let options = PutBackOptions {
        folders: &folders,
        ..PutBackOptions::default()
    };
    let back = tree.put_back(&files, &options)?;
    for part in &back.parts {
        eprintln!("{:?}: {}", part.action, part.name);
    }
    finish(file, &content, &back.changed)
}

fn finish(file: &str, before: &str, changed: &Changed) -> Result<()> {
    changed.notes.iter().for_each(|note| eprintln!("note: {note}"));
    if before == changed.text {
        Ok(())
    } else {
        write(Folder::new(file), &changed.text)
    }
}

/// The only document that has the path, or the only one.
fn document(tree: &Tree, path: &Path) -> Result<usize> {
    tree.choose_document(path, None)
}

fn change(file: &str, change: impl FnOnce(&Tree, &mut Editor) -> Result<()>) -> Result<()> {
    let content = read(file)?;
    let tree = parse(&content).valid()?;
    let mut editor = Editor::new(&tree)?;
    change(&tree, &mut editor)?;
    finish(file, &content, &editor.finish()?)
}

fn set(file: &str, pairs: &[&str]) -> Result<()> {
    change(file, |tree, editor| {
        for [path, value] in pairs.as_chunks::<2>().0 {
            let path = path.parse()?;
            editor.set(document(tree, &path)?, &path, value, SetOptions::default())?;
        }
        Ok(())
    })
}

fn delete(file: &str, paths: &[&str]) -> Result<()> {
    let paths = paths.iter().map(|path| path.parse()).collect::<Result<Vec<_>>>()?;
    change(file, |tree, editor| {
        for path in delete_order(&paths) {
            editor.delete(document(tree, &path)?, &path)?;
        }
        Ok(())
    })
}

fn apply_patch(file: &str, patch: &str) -> Result<()> {
    let patch = read(patch)?;
    change(file, |tree, editor| {
        editor.patch(document(tree, &Path::default())?, &patch).map(drop)
    })
}

/// Calls a function with the document of a path. If the path is wrong, the hint names the one that was probably meant.
fn with_path<Answer>(
    file: &str,
    path: &str,
    answer: impl FnOnce(&Tree, usize, &Path) -> Result<Answer>,
) -> Result<Answer> {
    let content = read(file)?;
    let tree = parse(&content).valid()?;
    let path = path.parse()?;
    let found = document(&tree, &path).and_then(|document| answer(&tree, document, &path));
    found.map_err(|mut problem| {
        if let Some(path) = paths(&tree, 0, &path).first() {
            problem.hint = format!("did you mean {path}");
        }
        problem
    })
}

fn get(file: &str, path: &str) -> Result<()> {
    let shown = with_path(file, path, |tree, document, path| tree.get(document, path))?;
    print!("{}", shown.single.unwrap_or(shown.text));
    Ok(())
}

fn explain_value(file: &str, path: &str) -> Result<()> {
    let answer = with_path(file, path, |tree, document, path| {
        why(tree, document, path).map(|why| why.to_string())
    })?;
    print!("{answer}");
    Ok(())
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
        let report = lint(&read_bytes(name)?, &ignored).map_err(|problem| in_file(name, problem))?;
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
    let (old_text, new_text) = (read(old)?, read(new)?);
    let valid = |name, text| match parse(text).valid() {
        Ok(tree) => Ok(tree),
        Err(problem) => Err(in_file(
            name,
            Problem {
                message: format!("this is not valid YAML: {}", problem.message),
                ..problem
            },
        )),
    };
    let (old_tree, new_tree) = (valid(old, &old_text)?, valid(new, &new_text)?);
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

fn show_lines(old: &str, new: &str) -> Result<bool> {
    let (old_text, new_text) = (read(old)?, read(new)?);
    let preview = Preview::new(&old_text, &new_text, 3);
    print!("{}", preview.unified(old, new));
    eprintln!("{}", preview.summary());
    Ok(preview.hunks.is_empty())
}
