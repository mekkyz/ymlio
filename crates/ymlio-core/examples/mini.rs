//! A tiny program for the checks from outside. It writes files without any of the care that the real program takes.

use std::collections::HashMap;
use std::error::Error;
use std::fs;
use std::path::{Path as Folder, PathBuf};
use ymlio_core::{
    Editor, File, PutBackOptions, SetOptions, SplitOptions, Tree, combine, delete_order, is_yaml_name, parse, text,
};

type Answer<Value = ()> = Result<Value, Box<dyn Error>>;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    if let Err(problem) = run(&arguments) {
        eprintln!("mini: {problem}");
        std::process::exit(2);
    }
}

fn run(arguments: &[&str]) -> Answer {
    match arguments {
        ["split", file] => split(file, "."),
        ["split", file, "-o", folder] => split(file, folder),
        ["combine", folder, "--into", file] => put_back(folder, file),
        ["combine", inputs @ .., output] if inputs.len() > 1 => combine_files(inputs, output),
        ["set", file, pairs @ ..] if !pairs.is_empty() && pairs.len().is_multiple_of(2) => set(file, pairs),
        ["delete", file, paths @ ..] if !paths.is_empty() => delete(file, paths),
        ["get", file, path] => get(file, path),
        ["patch", file, patch] => apply_patch(file, patch),
        // a stand-in, so that the check of templates can run: the real rules are somewhere else
        ["lint", file] => read(file).map(|_| ()),
        _ => Err("split FILE [-o DIR], combine FILE... OUT, combine DIR --into FILE, set FILE PATH VALUE..., delete FILE PATH..., get FILE PATH, patch FILE PATCH".into()),
    }
}

fn read(file: &str) -> Answer<String> {
    let bytes = fs::read(file).map_err(|error| format!("{file}: {error}"))?;
    Ok(text::decode(&bytes)
        .map_err(|problem| format!("{file}: {problem}"))?
        .to_string())
}

fn write(file: &Folder, content: &str) -> Answer {
    Ok(fs::write(file, content).map_err(|error| format!("{}: {error}", file.display()))?)
}

fn split(file: &str, folder: &str) -> Answer {
    let content = read(file)?;
    let plan = parse(&content).valid()?.plan_split(&SplitOptions::default())?;
    if plan.files().is_empty() && plan.folders().is_empty() {
        return Err("there is nothing to split, the map or the list is empty".into());
    }
    for file in plan.files() {
        let target = Folder::new(folder).join(&file.name);
        fs::create_dir_all(target.parent().unwrap_or(Folder::new(".")))?;
        write(&target, &file.part.text)?;
    }
    for name in plan.folders() {
        fs::create_dir_all(Folder::new(folder).join(name))?;
    }
    plan.notes().for_each(|note| eprintln!("note: {note}"));
    Ok(())
}

fn combine_files(inputs: &[&str], output: &str) -> Answer {
    let file = |name: &&str| -> Answer<File> {
        Ok(File {
            is_text: !is_yaml_name(name),
            ..File::yaml(*name, read(name)?)
        })
    };
    let files = inputs.iter().map(file).collect::<Answer<Vec<_>>>()?;
    write(Folder::new(output), &combine(&files)?.text)
}

/// All files and folders below a folder, with `/` between the parts of their names.
fn below(folder: &Folder, before: &str, files: &mut Vec<(String, PathBuf)>, folders: &mut Vec<String>) -> Answer {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = format!("{before}{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            below(&entry.path(), &format!("{name}/"), files, folders)?;
            folders.push(name);
        } else {
            files.push((name, entry.path()));
        }
    }
    Ok(())
}

fn put_back(folder: &str, file: &str) -> Answer {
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
    let part = |(name, place): &(String, PathBuf)| -> Answer<File> {
        let text = read(&place.to_string_lossy())?;
        Ok(File {
            is_text: is_text(name),
            ..File::yaml(name, text)
        })
    };
    let files = found.iter().map(part).collect::<Answer<Vec<_>>>()?;
    let back = tree.put_back(
        &files,
        &PutBackOptions {
            folders: &folders,
            ..PutBackOptions::default()
        },
    )?;
    back.parts
        .iter()
        .for_each(|part| eprintln!("{:?}: {}", part.action, part.name));
    finish(file, &content, &back.changed.text, &back.changed.notes)
}

fn finish(file: &str, before: &str, after: &str, notes: &[ymlio_core::Note]) -> Answer {
    notes.iter().for_each(|note| eprintln!("note: {note}"));
    if before == after {
        Ok(())
    } else {
        write(Folder::new(file), after)
    }
}

/// The document that has the path, or the first one for a new key.
fn document(tree: &Tree, path: &str) -> Answer<usize> {
    Ok(tree.choose_document(&path.parse()?, None)?)
}

fn set(file: &str, pairs: &[&str]) -> Answer {
    let content = read(file)?;
    let tree = parse(&content).valid()?;
    let mut editor = Editor::new(&tree)?;
    for [path, value] in pairs.as_chunks::<2>().0 {
        editor.set(document(&tree, path)?, &path.parse()?, value, SetOptions::default())?;
    }
    let changed = editor.finish()?;
    finish(file, &content, &changed.text, &changed.notes)
}

fn delete(file: &str, paths: &[&str]) -> Answer {
    let content = read(file)?;
    let tree = parse(&content).valid()?;
    let mut editor = Editor::new(&tree)?;
    let paths = paths.iter().map(|path| path.parse()).collect::<Result<Vec<_>, _>>()?;
    for path in delete_order(&paths) {
        editor.delete(tree.choose_document(&path, None)?, &path)?;
    }
    let changed = editor.finish()?;
    finish(file, &content, &changed.text, &changed.notes)
}

fn get(file: &str, path: &str) -> Answer {
    let content = read(file)?;
    let tree = parse(&content).valid()?;
    let shown = tree.get(document(&tree, path)?, &path.parse()?)?;
    print!("{}", shown.single.unwrap_or(shown.text));
    Ok(())
}

fn apply_patch(file: &str, patch: &str) -> Answer {
    let (content, patch) = (read(file)?, read(patch)?);
    let tree = parse(&content).valid()?;
    let mut editor = Editor::new(&tree)?;
    editor.patch(document(&tree, "")?, &patch)?;
    let changed = editor.finish()?;
    finish(file, &content, &changed.text, &changed.notes)
}
