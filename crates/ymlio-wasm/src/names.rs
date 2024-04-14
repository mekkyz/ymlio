//! Names of files that the program refuses, with the rules of `crates/ymlio/src/files/name.rs` that hold on every system.

use ymlio_core::text::excerpt;
use ymlio_core::{Plan, Problem, Tree};

const LONGEST: usize = 255;

/// The first name of a plan that the program would not write, with the place of its key.
pub(crate) fn check(tree: &Tree, plan: &Plan) -> Result<(), Problem> {
    let refuse = |name: &str, (what, hint): Refused| {
        let message = format!("the file name {} {what}", excerpt(name));
        Problem::new("file-name", message, hint)
    };
    for file in plan.files() {
        let Err(refused) = check_name(&file.name) else {
            continue;
        };
        let key = tree
            .find(file.part.document, &file.part.path)
            .ok()
            .and_then(|found| found.key);
        let place = key.map_or(file.part.place, |key| tree.place(tree.node(key).span.start));
        return Err(refuse(&file.name, refused).at(place));
    }
    let mut folders = plan.folders().iter();
    folders.try_for_each(|name| check_name(name).map_err(|refused| refuse(name, refused)))
}

type Refused = (String, &'static str);

fn check_name(name: &str) -> Result<(), Refused> {
    if name.contains('\\') {
        return Err(("contains a backslash".into(), "use \"/\" between folders"));
    }
    let mut letters = name.chars();
    if letters.next().is_some_and(|letter| letter.is_ascii_alphabetic()) && letters.next() == Some(':') {
        let hint = "names are relative to the target folder";
        return Err(("starts with a drive letter".into(), hint));
    }
    name.split('/').try_for_each(check_part)
}

fn check_part(part: &str) -> Result<(), Refused> {
    let refuse = |what: String| Err((what, "choose another name"));
    if part.ends_with(['.', ' ']) {
        return refuse(format!(
            "has a dot or a space at the end of {}, which Windows removes",
            excerpt(part)
        ));
    }
    if part.len() > LONGEST {
        let what = format!("has a part that is longer than {LONGEST} bytes");
        return Err((what, "choose a shorter name"));
    }
    if is_device(part) {
        let part = excerpt(part);
        return refuse(format!("uses {part}, which is a device on Windows and not a file"));
    }
    if part.eq_ignore_ascii_case(".git") || part.eq_ignore_ascii_case("git~1") {
        return refuse("leads into the data of git".into());
    }
    Ok(())
}

fn is_device(part: &str) -> bool {
    let stem = part.split(['.', ':']).next().unwrap_or_default();
    let stem = stem.trim_end_matches(' ').to_uppercase();
    let port = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"));
    let mut number = port.unwrap_or_default().chars();
    let devices = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "CLOCK$"];
    devices.contains(&stem.as_str())
        || matches!(
            (number.next(), number.next()),
            (Some('0'..='9' | '¹' | '²' | '³'), None)
        )
}
