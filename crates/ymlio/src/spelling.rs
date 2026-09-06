//! Keys that none of the files has, and the ones that were probably meant.

use crate::command_line::{Call, example, shell_word};
use crate::conditions::{AtEntries, Condition, Conditions, Fit, OtherValue};
use crate::failure::{Cause, Failure, Result};
use crate::files::read_content;
use crate::input::{STANDARD_INPUT, yaml_of};
use crate::language::parse_named;
use crate::places::{Named, document_names, lists_them, takes_one_value};
use ymlio_core::suggest::{
    address_without_slips, address_without_typing_mistakes, closest_address, corrected_alike, from_other_tools,
    needs_language, with_forgotten_star, with_star_for_any_depth,
};
use ymlio_core::{Address, Kind, Path, Step, Tree, json, parse};

/// A path or a condition on the command line.
pub(crate) struct Spelling {
    typed: String,
    address: Address,
    /// `None` for a path.
    condition: Option<Condition>,
    /// A path of `set` or `delete`, which can be new or gone. Then a letter at the end does not count as a mistake.
    can_be_missing: bool,
    /// True if a file has the key and the value of the condition.
    fits: bool,
    /// The path, and what its entries have of the condition.
    path: Address,
    at_entries: AtEntries,
    /// The way from the entries on, if the key and the value are deeper there.
    deeper: Option<Address>,
    /// The path and the condition with a `[*]` that ask the same in all files. `Some(None)` if there are none.
    with_star: Option<Option<(Address, Address)>>,
    /// The same condition with a value that is there.
    other_value: Option<OtherValue>,
    /// What stands behind the address, such as `=nginx:1.27`.
    end: String,
    /// The entries of the path, for a condition that is not about them.
    entries: Option<Address>,
    is_there: bool,
    meant: Option<Address>,
    similar: Option<Address>,
    /// With another key in front of the first `[*]`.
    other_start: Option<Address>,
}

/// A path or a condition as it was typed, its address and what stands behind it, such as `=nginx:1.27`.
pub(crate) type Word<'typed> = (&'typed str, &'typed Address, &'typed str);

/// The command with the same correction in several paths and conditions, `None` if only one of them has the mistake.
pub(crate) fn corrected_everywhere(call: &Call, words: &[Word], wrong: &Address, right: &Address) -> Option<String> {
    let others = other_paths(call, words);
    let others = others.iter().map(|(typed, address)| (typed.as_str(), address, ""));
    let corrected = words.iter().copied().chain(others).filter_map(|(typed, address, end)| {
        let right = corrected_alike(address, wrong, right)?;
        Some((typed, format!("{right}{end}")))
    });
    let corrected: Vec<_> = corrected.collect();
    let pairs: Vec<_> = corrected
        .iter()
        .map(|(typed, right)| (*typed, right.as_str()))
        .collect();
    let command = Some(pairs).filter(|pairs| pairs.len() > 1);
    let command = command.and_then(|pairs| call.corrected_words(&pairs))?;
    Some(format!("did you mean {command}"))
}

/// The other paths of a `set` or `delete`, without those that are also a value.
fn other_paths(call: &Call, known: &[Word]) -> Vec<(String, Address)> {
    let step = match call.command().as_str() {
        "ymlio set" => 2,
        "ymlio delete" => 1,
        _ => return Vec::new(),
    };
    let words = call.values("words");
    let is_alone = |typed: &&String| words.iter().filter(|word| word == typed).count() == 1;
    let is_other = |typed: &&String| known.iter().all(|(known, ..)| known != typed);
    let paths = words.chunks_exact(step).filter_map(<[String]>::first);
    let paths = paths.filter(is_alone).filter(is_other);
    paths
        .filter_map(|typed| Some((typed.clone(), typed.parse().ok()?)))
        .collect()
}

/// The path with the closest key in place of a wrong one in front of its first `[*]`.
pub(crate) fn with_other_start(tree: &Tree, path: &Address) -> Option<Address> {
    let (start, rest) = path.split_before_stars();
    closest_address(tree, &start).map(|start| start.join(&rest))
}

/// The command that puts an item in the middle of a list, for a path such as `ports[+1]` or `ports[0+]`.
fn insert_command(call: &Call, typed: &str) -> Option<String> {
    let (list, inside) = typed.strip_suffix(']')?.rsplit_once('[')?;
    let position = match (inside.strip_prefix('+'), inside.strip_suffix('+')) {
        (Some(number), None) => number.parse::<usize>().ok()?,
        (None, Some(number)) => number.parse::<usize>().ok()?.checked_add(1)?,
        _ => return None,
    };
    let mut pointer = String::new();
    for step in list.parse::<Path>().ok()?.steps() {
        let name = match step {
            Step::Index(index) => index.to_string(),
            _ => step.as_key()?.to_string(),
        };
        let is_simple = |letter: char| letter.is_alphanumeric() || "_-.".contains(letter);
        if name.is_empty() || !name.chars().all(is_simple) {
            return None;
        }
        pointer = format!("{pointer}/{name}");
    }
    let file = call.value("file").filter(|file| Named::read(file).line.is_none())?;
    let is_set = call.command() == "ymlio set" && file != STANDARD_INPUT && std::path::Path::new(&file).is_file();
    if !is_set {
        return None;
    }
    let words = call.values("words");
    let pair = words
        .chunks(2)
        .find(|pair| pair.first().is_some_and(|path| path == typed))?;
    let value = value_in_patch(pair.get(1)?, call.has("text"))?;
    let print = print_command(&format!("[{{op: add, path: {pointer}/{position}, value: {value}}}]"));
    let document = document_flag(call, &file)?;
    let trial = if call.has("dry-run") { " --dry-run" } else { "" };
    let command = format!("{print} | ymlio patch {} -{document}{trial}", shell_word(&file));
    Some(format!(
        "[+] adds an item at the end, and this puts one in front of [{position}]: {command}"
    ))
}

/// The command that prints a patch for `ymlio patch FILE -`.
pub(crate) fn print_command(patch: &str) -> String {
    let patch = shell_word(patch);
    // some shells read a backslash in the words of echo
    let print = if patch.contains('\\') { "printf '%s\\n'" } else { "echo" };
    format!("{print} {patch}")
}

/// The document of this call for `ymlio patch`, which has no `--where`. `None` if it is not a single one.
fn document_flag(call: &Call, file: &str) -> Option<String> {
    let flag = |name: &str| format!(" --document {}", shell_word(name));
    if let Some(name) = call.value("document") {
        return Some(flag(&name));
    }
    let conditions = Conditions::of(call).ok()?;
    if conditions.is_empty() {
        return Some(String::new());
    }
    let content = read_content(std::path::Path::new(file)).ok()?;
    let tree = parse_named(file, yaml_of(file, std::str::from_utf8(&content).ok()?));
    let fitting = conditions.documents(&tree, &Address::default(), Fit::Yes).ok()?;
    let [number] = fitting.as_slice() else { return None };
    let names = document_names(&tree);
    Some(if names.len() > 1 {
        flag(names.get(*number)?)
    } else {
        String::new()
    })
}

/// The value as it can stand between other ones in `{ }`. `None` if it needs lines of its own, an anchor or a tag.
fn value_in_patch(value: &str, is_text: bool) -> Option<String> {
    let typed = value.trim();
    // YAML reads {{ x }} as a map in a map
    let is_action = typed.starts_with("{{") || !typed.starts_with(['[', '{']);
    let has_quotes = typed.starts_with(['"', '\'']);
    if is_text || value.contains("{{") && !has_quotes {
        return (is_text || is_action).then(|| json::string(value));
    }
    let tree = parse(value).valid().ok()?;
    let [document] = tree.documents() else { return None };
    let root = document.root?;
    let node = tree.node(root);
    if node.tag.is_some() || node.anchor.is_some() || typed.contains('\n') {
        return None;
    }
    // without its comment, which would take in the rest of the patch
    let written = || tree.raw(node.span).to_string();
    match node.kind {
        Kind::Scalar if tree.is_tagged(root, "str") => Some(json::string(&tree.value(root))),
        Kind::Scalar => Some(written()),
        Kind::Map | Kind::List => typed.starts_with(['[', '{']).then(written),
        Kind::Alias => None,
    }
}

/// Reads a path of the command line. `end` stands behind it in the same word, such as `=nginx:1.27`.
pub(crate) fn read_path(call: &Call, typed: &str, end: &str) -> Result<Address> {
    let problem = match typed.parse() {
        Ok(address) => return Ok(address),
        Err(problem) => problem,
    };
    // a mistake in a path is wrong use and no problem of the file
    let failure = Failure::wrong_use(problem.message);
    let tip = |right: &Address| {
        let file = call.file().unwrap_or_default();
        if takes_one_value(call) && right.count_stars() > 0 {
            return lists_them(&Named::read(&file).file, right);
        }
        call.did_you_mean(&format!("{typed}{end}"), &format!("{right}{end}"))
    };
    let with_dot = with_quoted_dot(typed);
    // the whole file
    let other = from_other_tools(typed).or_else(|| (typed == ".").then(Address::default));
    let is_known = |address: &Option<Address>| is_in_named_file(call, address.as_ref()?);
    let is_dot_in_file = is_known(&with_dot);
    if is_dot_in_file == Some(true)
        && is_known(&other) != Some(true)
        && let Some(right) = &with_dot
    {
        return Err(failure.tip(tip(right)));
    }
    let Some(right) = other else {
        return Err(if needs_language(typed) {
            no_language()
        } else {
            let command = insert_command(call, typed);
            let command = command.unwrap_or_else(|| problem.hint + &items_command(call, typed).unwrap_or_default());
            failure.tip(command)
        });
    };
    let is_there = is_known(&Some(right.clone()));
    // a..b has one dot too many, unless there is a b below a
    let is_slip = right.count_stars() == 0 || typed.trim_start_matches('.').contains("..");
    if is_there == Some(false) && is_slip && !typed.starts_with('$') {
        return Err(failure.tip(problem.hint));
    }
    let program = if typed.starts_with('$') { "JSONPath" } else { "yq" };
    let failure = Failure::wrong_use(format!("the path {typed} is written as for {program}")).tip(tip(&right));
    // nobody has looked into the files of a folder yet
    Err(if is_there.is_none() && with_dot.is_some() {
        failure.tip(problem.hint)
    } else {
        failure
    })
}

/// The command that shows the numbers of the items, for a path such as `ports[-1]`.
fn items_command(call: &Call, typed: &str) -> Option<String> {
    let (list, _) = typed.split_once("[-")?;
    let items: Address = format!("{list}[*]").parse().ok()?;
    let file = Named::read(&call.file().filter(|file| file != STANDARD_INPUT)?).file;
    Some(format!(", and {}", lists_them(&file, &items)))
}

/// A key such as `.hidden` needs quotes.
fn with_quoted_dot(typed: &str) -> Option<Address> {
    let name = typed.strip_prefix('.')?;
    let (name, rest) = name.split_at(name.find(['.', '[']).unwrap_or(name.len()));
    let key: Address = format!("\".{name}\"").parse().ok().filter(|_| !name.is_empty())?;
    let whole = format!("{key}{rest}");
    whole.parse().ok()
}

/// `None` if the command line does not name one file that can be read.
fn is_in_named_file(call: &Call, address: &Address) -> Option<bool> {
    let name = Named::read(&call.file()?).file;
    let content = read_content(std::path::Path::new(&name)).ok()?;
    let tree = parse_named(&name, yaml_of(&name, std::str::from_utf8(&content).ok()?));
    Some((0..tree.documents().len()).any(|number| has_entries(&tree, number, address)))
}

/// True if there is a value, or an entry that could have it.
pub(crate) fn has_entries(tree: &Tree, document: usize, address: &Address) -> bool {
    tree.matches(document, address).is_ok_and(|places| !places.is_empty())
}

/// The command with a path in place of one that was written for another program.
pub(crate) fn instead_of(call: &Call, typed: &str, right: &Address) -> String {
    let is_star = |step: &Step| step.as_key() == Some("*");
    let path: ymlio_core::Result<ymlio_core::Path> = typed.parse();
    if path.is_ok_and(|path| path.steps().iter().any(is_star)) {
        format!("every entry is [*]: {}", call.corrected(typed, &right.to_string()))
    } else {
        call.did_you_mean(typed, &right.to_string())
    }
}

/// The command for `services[image=nginx].ports` if `services` is a map.
pub(crate) fn as_condition(call: &Call, typed: &str, address: &Address) -> Option<String> {
    let takes_conditions = matches!(
        call.command().as_str(),
        "ymlio get" | "ymlio paths" | "ymlio set" | "ymlio delete"
    );
    let (path, condition) = address.for_entries_of_map().filter(|_| takes_conditions)?;
    let has_other_paths = match call.command().as_str() {
        "ymlio set" => call.values("words").len() > 2,
        "ymlio delete" => call.values("words").len() > 1,
        _ => false,
    };
    let has_star = |flag: &&str| call.values(flag).iter().any(|condition| condition.contains("[*"));
    // the condition would not fit the other paths, or another one would not fit this path
    let command = if has_other_paths || call.is_unclear(typed) || ["where", "without"].iter().any(has_star) {
        format!("{} --where {}", shell_word(&path.to_string()), shell_word(&condition))
    } else {
        call.with_condition(typed, &path.to_string(), &condition)
    };
    Some(format!(
        "[key=value] is an item of a list, for the entries of a map: {command}"
    ))
}

const YQ: &str = "https://github.com/mikefarah/yq can do this";

pub(crate) fn no_language() -> Failure {
    Failure::wrong_use("ymlio has paths, but no language like the one of yq")
        .tip("for entries that have a key or a value, or do not, see --where and --without in 'ymlio get --help'")
        .tip(YQ)
}

impl Spelling {
    pub(crate) fn of_path(typed: &str, address: &Address) -> Spelling {
        Spelling {
            typed: typed.to_string(),
            address: address.clone(),
            condition: None,
            can_be_missing: false,
            fits: false,
            path: Address::default(),
            at_entries: AtEntries::default(),
            deeper: None,
            with_star: Some(None),
            other_value: None,
            end: String::new(),
            entries: None,
            is_there: false,
            meant: None,
            similar: None,
            other_start: None,
        }
    }

    /// A path of a change.
    pub(crate) fn of_changed_path(typed: &str, address: &Address) -> Spelling {
        Spelling {
            can_be_missing: true,
            ..Spelling::of_path(typed, address)
        }
    }

    pub(crate) fn of_condition(condition: &Condition, path: &Address) -> Spelling {
        let has_entries = condition.address.count_stars() == 0 && path.count_stars() > 0;
        Spelling {
            end: condition.end(),
            entries: has_entries.then(|| path.split_at_star(path.count_stars()).0),
            condition: Some(condition.clone()),
            path: path.clone(),
            ..Spelling::of_path(&condition.typed, &condition.address)
        }
    }

    /// A condition of a change, whose tip can name another way to ask the same.
    pub(crate) fn of_changed_places(condition: &Condition, path: &Address) -> Spelling {
        Spelling {
            with_star: (!condition.is_without).then_some(None),
            ..Spelling::of_condition(condition, path)
        }
    }

    pub(crate) fn look(&mut self, tree: &Tree) {
        if let Some(condition) = &self.condition {
            self.fits = self.fits || condition.is_somewhere(tree);
            self.at_entries = self.at_entries.max(condition.at_entries(tree, &self.path));
            if self.at_entries == AtEntries::Nothing {
                self.deeper = self.deeper.take().or_else(|| condition.deeper(tree, &self.path));
            }
            if !self.fits && self.other_value.is_none() {
                self.other_value = condition.other_value(tree);
            }
        }
        if self.at_entries == AtEntries::Nothing {
            self.look_with_star(tree);
        }
        self.is_there = self.is_there || leads_somewhere(tree, &self.address);
        if self.is_there || self.meant.is_some() {
            return;
        }
        let below_entries = self.entries.as_ref().map(|entries| entries.join(&self.address));
        // a key in quotes, such as "*", is meant as it is
        let other = from_other_tools(self.typed.strip_suffix(self.end.as_str()).unwrap_or(&self.typed));
        let without_mistakes = if self.can_be_missing {
            address_without_typing_mistakes(tree, &self.address)
        } else {
            let with_star = || with_forgotten_star(tree, &self.address).filter(|_| self.condition.is_some());
            address_without_slips(tree, &self.address).or_else(with_star)
        };
        self.meant = without_mistakes.or_else(|| {
            let mut others = below_entries.into_iter().chain(other);
            others.find(|address| leads_somewhere(tree, address))
        });
        if self.similar.is_none() {
            self.similar = self.meant.clone().or_else(|| closest_address(tree, &self.address));
        }
        if self.other_start.is_none() {
            self.other_start = with_other_start(tree, &self.address);
        }
    }

    /// True if this path was probably meant instead.
    pub(crate) fn means(&self, is_meant: impl FnOnce(&Address) -> bool) -> bool {
        self.meant.as_ref().is_some_and(is_meant)
    }

    /// The word on the command line, its address and what stands behind it.
    pub(crate) fn word(&self) -> Word<'_> {
        (&self.typed, &self.address, &self.end)
    }

    /// The failure if the key is most likely a mistake. The tip corrects it in all `words`, the `paths` and conditions.
    pub(crate) fn mistake(&self, call: &Call, words: &[Word], paths: &[&Address]) -> Option<Failure> {
        if let Some(condition) = self.condition.as_ref().filter(|_| !self.fits)
            && let Some((operator, right)) = condition.operator()
        {
            let flag = condition.flag();
            let failure = Failure::wrong_use(format!("{flag} compares with = and knows no {operator}"));
            return Some(match right {
                Some((other, right)) => failure.tip(call.did_you_mean_flag((flag, &condition.typed), &[other, &right])),
                None => failure.tip(YQ),
            });
        }
        let meant = self.meant.as_ref().filter(|_| !self.is_there)?;
        let message = format!("nothing here has {}, but there is {meant}", self.address);
        let tip = corrected_everywhere(call, words, &self.address, meant).unwrap_or_else(|| self.tip(call, meant));
        let has_new_star = self.address.count_stars() == 0 && meant.count_stars() > 0;
        let is_shared = |path: &&Address| path.count_shared_stars(meant) > 0;
        // a condition for the entries of one path is refused for another one
        let is_refused =
            has_new_star && paths.iter().any(|path| path.count_stars() > 0) && !paths.iter().all(is_shared);
        let failure = Failure::new(message).tip(if is_refused { example(tip) } else { tip });
        Some(failure.because(Cause::MISSING))
    }

    /// The command with the closest key for a `--where`, if no file has the one that was typed.
    pub(crate) fn close_where(&self, call: &Call, words: &[Word]) -> Option<String> {
        self.condition
            .as_ref()
            .filter(|one| !one.is_without && !self.is_there)?;
        let similar = self.similar.as_ref()?;
        let everywhere = corrected_everywhere(call, words, &self.address, similar);
        Some(everywhere.unwrap_or_else(|| self.tip(call, similar)))
    }

    /// What to say about a condition whose key is only deeper than the entries, and the command with that key.
    pub(crate) fn only_deeper(&self, call: &Call) -> Option<(String, String)> {
        let message = format!("no entry here has {}{}", self.typed, self.but_deeper());
        Some((message, self.tip(call, self.deeper()?)))
    }

    fn look_with_star(&mut self, tree: &Tree) {
        let has_places = |number| has_entries(tree, number, &self.path);
        if self.with_star == Some(None) || !(0..tree.documents().len()).any(has_places) {
            return;
        }
        let with_star = || {
            let path = with_star_for_any_depth(tree, &self.path)?;
            let (_, key) = self.address.split_at_star(1);
            let condition = path.split_at_star(1).0.join(&key);
            // then the key would look like a mistake there
            let is_slip = address_without_slips(tree, &condition).is_some();
            (self.address.count_stars() == 1 && !is_slip).then_some((path, condition))
        };
        let here = with_star().filter(|here| self.with_star.as_ref().is_none_or(|known| known.as_ref() == Some(here)));
        self.with_star = Some(here);
    }

    /// The path and the condition with a `[*]`, if they ask the same in all files.
    pub(crate) fn with_star(&self) -> Option<&(Address, Address)> {
        self.with_star.as_ref()?.as_ref()
    }

    /// The command with another value for a `--where` that nothing fits.
    pub(crate) fn meant_value(&self, call: &Call) -> Option<String> {
        let condition = self.condition.as_ref().filter(|one| !one.is_without && !self.fits)?;
        self.other_value.as_ref()?.tip(call, &condition.typed)
    }

    fn deeper(&self) -> Option<&Address> {
        self.deeper.as_ref().filter(|_| self.at_entries == AtEntries::Nothing)
    }

    /// For the end of a message, empty if the key is not deeper than the condition says.
    pub(crate) fn but_deeper(&self) -> String {
        let deeper = self.deeper();
        deeper.map_or_else(String::new, |deeper| format!(", but there is {deeper}{}", self.end))
    }

    /// What to say about a `--without` that leaves out nothing because no entry has its value, and what was probably meant.
    pub(crate) fn idle(&self, call: &Call) -> Option<(String, String)> {
        let condition = self
            .condition
            .as_ref()
            .filter(|one| one.is_without && one.has_value())?;
        let has = match self.at_entries {
            _ if !self.fits => "nothing here",
            AtEntries::Nothing | AtEntries::Key => "no entry here",
            AtEntries::NoEntry | AtEntries::Value => return None,
        };
        let tip = self.other_value.as_ref().and_then(|other| other.tip(call, &self.typed));
        Some((leaves_out_nothing(has, &condition.typed), tip.unwrap_or_default()))
    }

    /// The same for a key alone. This can be right, so it is no error for every command.
    pub(crate) fn idle_key(&self) -> Option<String> {
        let condition = self.condition.as_ref().filter(|one| one.is_without)?;
        let has = match self.at_entries {
            _ if !self.is_there => "nothing here",
            AtEntries::Nothing => "no entry here",
            _ => return None,
        };
        Some(leaves_out_nothing(has, &condition.typed))
    }

    /// The command with another path if this one starts with a key that is nowhere.
    pub(crate) fn advice(&self, call: &Call) -> String {
        let similar = self.similar.as_ref().or(self.other_start.as_ref());
        if let Some(similar) = similar {
            return self.tip(call, similar);
        }
        let other = from_other_tools(&self.typed).filter(|right| right.count_stars() > 0);
        other
            .map(|right| instead_of(call, &self.typed, &right))
            .unwrap_or_default()
    }

    /// For the end of a note: the closest path, if this one leads nowhere.
    pub(crate) fn close(&self) -> String {
        let similar = self.similar.as_ref().filter(|_| !self.is_there);
        similar.map_or_else(String::new, |similar| format!(", close to it is {similar}"))
    }

    fn tip(&self, call: &Call, right: &Address) -> String {
        let right = format!("{right}{}", self.end);
        // the same path can stand behind --without too
        if self.address.count_stars() > 0 {
            call.did_you_mean_everywhere(&self.typed, &right)
        } else {
            call.did_you_mean(&self.typed, &right)
        }
    }
}

fn leaves_out_nothing(who: &str, typed: &str) -> String {
    format!("{who} has {typed}, so --without leaves out nothing")
}

fn leads_somewhere(tree: &Tree, address: &Address) -> bool {
    (0..tree.documents().len()).any(|number| match tree.matches(number, address) {
        Ok(places) => places.iter().any(|place| place.found.is_some()),
        // such as a key that appears twice
        Err(problem) => !problem.is_missing(),
    })
}
