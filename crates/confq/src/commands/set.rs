//! `confq set`: change or add values.

use super::changes::{Form, Request, Work, change};
use super::image_tag::NewTag;
use super::json_changes::wants_json_of_changes;
use super::{Entry, Group, dry_run, json_format, language, switch, yaml_file};
use crate::command_line::{Call, HIDDEN_VALUE, completion, example};
use crate::failure::{Answer, Failure, Result};
use crate::input::{STANDARD_INPUT, read};
use crate::output::say_note;
use crate::places::{Choice, Named, Wanted, refuse_files_as_paths};
use clap::{Arg, Command};
use confq_core::program::PROGRAM;
use confq_core::suggest::from_other_tools;
use confq_core::{ReadAs, SetOptions};
use std::io::IsTerminal;

pub(super) const ENTRY: Entry = Entry {
    name: "set",
    group: Some(Group::Change),
    line: "change or add values",
    summary: "Change or add values, every other line stays the same",
    text: "
All changes are made or none. TOML and HCL work too. In .env and INI, all is text.

A text stays a text and keeps its quotes: \"3.9\" becomes \"3.10\" and not the
number 3.1. In place of anything else, and for a new key, VALUE is read as YAML:
8080 is a number, '[a, b]' is a list. --text and --yaml choose for all values.

If only the last key of PATH is missing, it is added at the end of its map. A
new key that looks like a typo needs --create. [+] adds an item at the end of a
list, [name=web] is the item with this name, [*] every entry of all documents.

FILE can be a folder or a pattern in quotes. Then all values at PATH are changed
in all files, or none, and a list shows them. A new key needs --create then,
with --where or a [*]. Templates such as '{{- if }}' are left out and named.

--where and --without choose documents. If they start with the same [*] as PATH,
they choose entries, such as single services. =80 finds 80 and \"80\", not 8080.
With - as FILE, the changed text is printed. FILE:LINE is the value there.",
    usage: "FILE PATH VALUE [PATH VALUE]... [OPTIONS]\nFILE:LINE VALUE [OPTIONS]",
    examples: "
  confq set compose.yml services.web.image nginx:1.29
  confq set k8s.yml spec.replicas 3 --where spec.replicas=1   # if it is still 1
  confq set compose.yml 'services.web.ports[+]' 8443:443 --dry-run
  confq set compose.yml services.web.deploy.replicas 2 --create
  confq set k8s spec.replicas 3 --where kind=Deployment   # all files in k8s
  confq set k8s '[**].image' 'ghcr.io/shop/*:2.1' --tag   # all images of shop
  confq set - metadata.name test < service.yml | kubectl apply -f -",
    define,
    run,
};

fn define(command: Command) -> Command {
    let command = command
        .arg(yaml_file().help("The file, a folder or a pattern in quotes"))
        .arg(
            Arg::new("words")
                .value_names(["PATH", "VALUE"])
                .num_args(0..)
                .add(completion::path_completer())
                .help("Pairs of a path and a value"),
        )
        .arg(dry_run("Show the changed lines, write nothing"))
        .arg(switch("text", "Write every VALUE as a text, exactly as given"))
        .arg(switch("yaml", "Read every VALUE as YAML, or as it is in TOML and HCL"))
        .arg(switch("tag", "A new tag for images, VALUE is such as 'shop/*:2.1'"))
        .arg(switch("stdin", "Take the VALUE from standard input, as a text"))
        .arg(switch("create", "Add all that is missing, also a key like a typo"));
    Choice::flags_for_changes(command.arg(json_format("How to show what changed")).arg(language()))
}

fn run(call: &Call) -> Result<Answer> {
    let word = call.needed("file", "FILE")?;
    let mut words = call.values("words");
    refuse_files_as_paths(call, &word, &words)?;
    let named = Named::read(&word);
    let is_secret = call.has("stdin");
    if is_secret {
        words.push(value_from_input(call, &named, words.len())?);
    }
    let mut rest = words.as_slice();
    let mut steps = Vec::new();
    if let Some(wanted) = Wanted::line(&word, &named) {
        let [value, more @ ..] = rest else {
            return Err(Failure::wrong_use("VALUE is missing"));
        };
        steps.push(Work::Set {
            wanted,
            value: value.clone(),
            form: Form::Asked,
        });
        rest = more;
    }
    match rest {
        [] if steps.is_empty() => return Err(Failure::wrong_use("PATH is missing")),
        [path] if steps.is_empty() => return Err(without_value(call, path)),
        _ => {}
    }
    for pair in rest.chunks(2) {
        let [path, value] = pair else {
            if call.hides_values() {
                // it can be the second half of a password
                let failure = Failure::wrong_use("there is no VALUE for the last word");
                return Err(failure.tip("a value with a blank in it needs quotes"));
            }
            let path = pair.concat();
            return Err(Failure::wrong_use(format!("there is no VALUE for the path {path}"))
                .tip(format!("set takes pairs: {PROGRAM} set FILE PATH VALUE PATH VALUE")));
        };
        let wanted = Wanted::path(call, path)?;
        steps.push(Work::Set {
            wanted,
            value: value.clone(),
            form: Form::Asked,
        });
    }
    call.only_one("text", "yaml")?;
    let steps = with_new_tag(call, steps)?;
    let read_as = match (call.has("text"), call.has("yaml")) {
        _ if is_secret => ReadAs::Text,
        (true, _) => ReadAs::Text,
        (_, true) => ReadAs::Yaml,
        _ => ReadAs::LikeBefore,
    };
    let request = Request {
        steps,
        choice: Choice::of_changes(call)?,
        options: SetOptions {
            read_as,
            creates_path: call.has("create"),
        },
        is_trial: call.has("dry-run"),
        has_json: wants_json_of_changes(call, &named.file)?,
        is_secret,
    };
    change(call, &named.file, &request)
}

/// The text from a pipe or a file, without its last line break. A message never repeats it.
fn value_from_input(call: &Call, named: &Named, count: usize) -> Result<String> {
    for other in ["yaml", "tag"] {
        call.only_one("stdin", other)?;
    }
    if named.file == STANDARD_INPUT {
        let message = "standard input can be the file or the value, not both";
        return Err(Failure::wrong_use(message));
    }
    match (named.line, count) {
        (None, 0) => return Err(Failure::wrong_use("PATH is missing")),
        (None, 1) | (Some(_), 0) => {}
        (None, _) => {
            let failure = Failure::wrong_use("--stdin is for one PATH, without a VALUE behind it");
            return Err(failure.tip("all other values need a call of their own"));
        }
        (Some(_), _) => {
            return Err(Failure::wrong_use(
                "--stdin is for FILE:LINE alone, without a VALUE behind it",
            ));
        }
    }
    let from_file = || example(format!("such as {} < password.txt", call.corrected("", "")));
    if std::io::stdin().is_terminal() {
        let failure = Failure::new("nothing comes from standard input, so there is no value");
        return Err(failure.tip(from_file()));
    }
    let content = read(call, STANDARD_INPUT)?;
    let text =
        String::from_utf8(content).map_err(|_| Failure::new("the value from standard input is no UTF-8 text"))?;
    let text = text.strip_suffix('\n').unwrap_or(&text);
    let text = text.strip_suffix('\r').unwrap_or(text);
    if text.is_empty() {
        // the command in front of the pipe has failed, or the file is empty
        let failure = Failure::new("standard input is empty, so there is no value");
        return Err(failure.tip("'' as VALUE and without --stdin writes an empty text"));
    }
    Ok(text.to_string())
}

fn with_new_tag(call: &Call, steps: Vec<Work>) -> Result<Vec<Work>> {
    if !call.has("tag") {
        let is_typed = |_: &&Work| !call.has("stdin");
        let patterns = steps.iter().filter(is_typed).filter(|work| is_pattern_for_images(work));
        patterns.for_each(|_| {
            say_note("a * in the name of an image is written as it is, only --tag reads it as any letters");
        });
        return Ok(steps);
    }
    for other in ["text", "yaml", "create"] {
        if call.has(other) {
            return Err(Failure::wrong_use(format!("use --tag or --{other}, not both")));
        }
    }
    let [Work::Set { wanted, value, .. }] = steps.as_slice() else {
        return Err(Failure::wrong_use("--tag takes one PATH and one VALUE"));
    };
    let (wanted, tag) = (wanted.clone(), NewTag::read(value)?);
    Ok(vec![Work::Tag { wanted, tag }])
}

/// Such as `ghcr.io/shop/*:2.1` for `[**].image`, where the flag was probably forgotten.
fn is_pattern_for_images(work: &Work) -> bool {
    let Work::Set { wanted, value, .. } = work else {
        return false;
    };
    let path = wanted.address().map(ToString::to_string).unwrap_or_default();
    let is_image = path == "image" || path.ends_with(".image");
    is_image && NewTag::read(value).is_ok_and(|tag| tag.name().contains('*'))
}

/// Helps somebody who writes `PATH=VALUE` as for other programs.
fn without_value(call: &Call, path: &str) -> Failure {
    let failure = Failure::wrong_use("VALUE is missing");
    match path
        .split_once('=')
        .filter(|(path, _)| !path.is_empty() && !path.contains('['))
    {
        Some((left, value)) => {
            // yq writes .a = "b"
            let value = value.trim();
            let text = value.strip_prefix('"').and_then(|text| text.strip_suffix('"'));
            let left = left.trim();
            let right = from_other_tools(left).map_or(left.to_string(), |right| right.to_string());
            let value = text.unwrap_or(value);
            let value = if call.hides_values() { HIDDEN_VALUE } else { value };
            let command = call.corrected_with(path, &right, value);
            failure.tip(format!("did you mean {command}"))
        }
        None => failure,
    }
}
