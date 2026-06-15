//! JSON with `//` and `/* */`. The comments become blanks, so the same parser reads the rest.

use super::mistakes::first_conflict;
use super::{Finding, Options, Parser, Reading, Templates, is_break, parse_with};
use crate::reader::{Meaning, read as read_word};
use crate::text::{BYTE_ORDER_MARK, Lines, Span, line_start};
use crate::tree::{Comment, Kind, Node, NodeId, Style, Syntax, Token, TokenKind, Tree};
use std::sync::OnceLock;

/// What the name of a file says about JSON in it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Json {
    /// This is YAML, as in `web.yml`.
    #[default]
    Never,
    /// JSON with comments if the text cannot be meant as YAML.
    IfClear,
    /// This is JSON, as in `openapi.json`. A text without comments that is not JSON is read as YAML.
    Expected,
    /// The same for a file whose program refuses comments, as in `package.json`.
    Plain,
    /// The same for a file whose program allows comments and a last comma, as in `tsconfig.json`.
    WithComments,
    /// This is JSON5, as in `renovate.json5`.
    Json5,
    /// A JSON value on each line, as in `events.jsonl`. A text that is not written so is read as [`Json::Expected`].
    Lines,
}

impl Json {
    /// Knows `.json`, `.jsonc`, `.code-workspace`, `.json5`, `.jsonl` and `.ndjson`, and that `web.yml.j2` is not JSON.
    pub fn of_name(name: &str) -> Json {
        let last = name.rsplit(['/', '\\']).next().unwrap_or(name).to_lowercase();
        match last.rsplit_once('.').map(|(_, ending)| ending) {
            Some("jsonc" | "code-workspace") => Json::WithComments,
            Some("json") if allows_comments(name, &last) => Json::WithComments,
            Some("json") if matches!(last.as_str(), "package.json" | "package-lock.json" | "composer.json") => {
                Json::Plain
            }
            Some("json") => Json::Expected,
            Some("json5") => Json::Json5,
            Some("jsonl" | "ndjson") => Json::Lines,
            _ if last.split('.').skip(1).any(|ending| matches!(ending, "yml" | "yaml")) => Json::Never,
            _ => Json::IfClear,
        }
    }

    /// True if the name says that this is JSON.
    pub fn is_named(self) -> bool {
        !matches!(self, Json::Never | Json::IfClear)
    }
}

/// The files of VS Code, TypeScript, ESLint, Angular and others.
fn allows_comments(path: &str, name: &str) -> bool {
    let folder = path.rsplit(['/', '\\']).nth(1).unwrap_or_default();
    let names = [
        ".eslintrc.json",
        "angular.json",
        "api-extractor.json",
        "biome.json",
        "deno.json",
        "devcontainer.json",
        "nx.json",
        "renovate.json",
        "turbo.json",
    ];
    names.contains(&name)
        || name.starts_with("tsconfig")
        || name.starts_with("jsconfig")
        || matches!(folder, ".vscode" | ".devcontainer")
}

#[derive(Debug, Default)]
struct Comments {
    /// Something other than blanks and comments.
    has_value: bool,
    starts_with_bracket: bool,
    spans: Vec<Span>,
    /// The start of a `/*` without its `*/`.
    unclosed: Option<usize>,
    /// `{{` or `{%` outside of quotes and comments.
    has_action: bool,
    /// The first quote that is still open at the end of its line.
    open_quote: Option<usize>,
    /// The first text in single quotes with a backslash, which YAML does not read as an escape.
    single_escape: Option<usize>,
}

/// `None` if this has to be read as YAML.
pub(super) fn parse(text: &str, options: Options) -> Option<Tree<'_>> {
    if options.json == Json::Lines {
        let lines = parse_json(text, Syntax::JsonLines, options);
        if lines.problems.is_empty() {
            return Some(lines);
        }
        let json = Json::Expected;
        let mut whole = parse_with(text, Options { json, ..options });
        whole.json = Json::Lines;
        // YAML takes lines without any key for one long text
        let is_one_text = whole.roots().next().is_some_and(|root| {
            let node = whole.node(root);
            node.is_plain() && whole.raw(node.span).contains(['\n', '\r'])
        });
        let fits = whole.problems.is_empty() && !is_one_text;
        return Some(if fits { whole } else { lines });
    }
    let comments = find_comments(text);
    if comments.starts_with_bracket {
        return parse_with_comments(text, &comments, options);
    }
    if !options.json.is_named() {
        return None;
    }
    let tree = read(text, &comments, Reading::Plain, options);
    let fits = !comments.spans.is_empty() || tree.syntax == Syntax::Json || options.json == Json::Json5;
    if !comments.has_value || fits && tree.problems.is_empty() {
        return Some(tree);
    }
    without_first_bracket(text, options)
}

/// Everything but the first bracket is there.
fn without_first_bracket(text: &str, options: Options) -> Option<Tree<'_>> {
    if parse_with(text, without_json(options)).problems.is_empty() {
        return None;
    }
    let open = first_bracket(text)?;
    let rest = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
    let whole = format!("{open}{rest}");
    if !read(&whole, &find_comments(&whole), Reading::Plain, options)
        .problems
        .is_empty()
    {
        return None;
    }
    let mut tree = read(text, &find_comments(text), Reading::Plain, options);
    let message = format!("the {open} at the start is missing");
    let problem = crate::Problem::new("missing-bracket", message, "add it").at(tree.place(0));
    tree.problems = vec![problem];
    Some(tree)
}

/// The one that belongs to the last bracket.
pub(crate) fn first_bracket(text: &str) -> Option<char> {
    match text.get(..end_before(text, text.len()))?.chars().last()? {
        '}' => Some('{'),
        ']' => Some('['),
        _ => None,
    }
}

/// Several lines with a map or a list on the first one, as many programs write them. `None` for everything else.
pub(super) fn parse_unnamed_lines(text: &str, options: Options) -> Option<Tree<'_>> {
    let mut lines = text.trim_start_matches(BYTE_ORDER_MARK).lines().map(str::trim);
    let is_whole = |line: &str| line.starts_with(['{', '[']) && line.ends_with(['}', ']']);
    if !lines.find(|line| !line.is_empty()).is_some_and(is_whole) || has_action(text) {
        return None;
    }
    let tree = parse_json(text, Syntax::JsonLines, options);
    let first = tree.problems.first().and_then(|problem| problem.place);
    // after two whole lines, a mistake is one in a line
    let is_before = |root: &NodeId| first.is_none_or(|first| tree.node(*root).span.end as usize <= first.offset);
    let is_clear = first.is_none() || tree.roots().take(2).filter(is_before).count() == 2;
    is_clear.then_some(tree)
}

/// Reads a value of a JSON file, which can also be a single word. `None` if this has to be read as YAML.
pub(crate) fn parse_json_value(text: &str) -> Option<Tree<'_>> {
    let options = Options {
        templates: Templates::Never,
        json: Json::Expected,
        ..Options::default()
    };
    let comments = find_comments(text);
    comments
        .has_value
        .then(|| parse_with_comments(text, &comments, options))?
}

fn parse_with_comments<'text>(text: &'text str, comments: &Comments, options: Options) -> Option<Tree<'text>> {
    let is_named = options.json.is_named();
    let has_comments = !comments.spans.is_empty();
    if !has_comments && !is_named {
        return None;
    }
    let tree = read(text, comments, Reading::Plain, options);
    let is_valid = tree.problems.is_empty();
    if !has_comments {
        let fits = is_valid && tree.syntax == Syntax::Json || options.json == Json::Json5;
        if fits {
            return Some(tree);
        }
        let yaml = parse_with(text, without_json(options));
        return (!yaml.problems.is_empty() && !comments.has_action).then_some(tree);
    }
    if is_valid && is_named || options.json == Json::Json5 {
        return Some(tree);
    }
    let yaml = parse_with(text, without_json(options));
    if (is_valid || is_named) && !is_meant_as_yaml(&yaml, comments, is_valid) {
        return Some(tree);
    }
    let is_broken_json = || yaml.looks_like().is_some_and(|words| words.starts_with("JSON"));
    (!comments.has_action && !yaml.problems.is_empty() && is_broken_json()).then_some(tree)
}

fn without_json(options: Options) -> Options {
    Options {
        json: Json::Never,
        ..options
    }
}

/// Reads a JSON text or a part of it, which can also be a single word. An empty one is a mistake.
pub(crate) fn parse_part(text: &str, syntax: Syntax, json: Json) -> Tree<'_> {
    let options = Options {
        templates: Templates::Never,
        json: if json.is_named() { json } else { Json::Expected },
        ..Options::default()
    };
    let mut tree = parse_json(text, syntax, options);
    if !find_comments(text).has_value {
        let hint = "write null, or delete the file if its entry has to go";
        let problem = crate::Problem::new("no-value", "there is no value in the file", hint);
        tree.problems = vec![problem.at(tree.place(0))];
    }
    tree
}

/// Reads a text that is known to be JSON, also if it has mistakes.
pub(crate) fn parse_json(text: &str, syntax: Syntax, options: Options) -> Tree<'_> {
    let reading = if syntax == Syntax::JsonLines {
        Reading::Lines
    } else {
        Reading::Plain
    };
    let json = match syntax {
        Syntax::Json5 => Json::Json5,
        _ => options.json,
    };
    let mut tree = read(text, &find_comments(text), reading, Options { json, ..options });
    if tree.problems.is_empty() && syntax != Syntax::Json5 && tree.syntax == Syntax::Json5 {
        tree.syntax = syntax;
        let at = check(&tree).ok().flatten().unwrap_or_default();
        let rest = text.get(at as usize..).unwrap_or_default();
        let word = rest
            .split([',', ']', '}', ' ', '\t', '\n', '\r'])
            .next()
            .unwrap_or_default();
        let (message, hint) = match hint_for_number(word) {
            Some(hint) => (OTHER_NUMBER, hint),
            None => (
                "only JSON5 allows single quotes and keys without quotes",
                "write texts and keys in double quotes",
            ),
        };
        let problem = crate::Problem::new("not-json", message, hint).at(tree.place(at));
        tree.problems.push(problem);
    }
    tree.syntax = syntax;
    tree
}

fn read<'text>(text: &'text str, comments: &Comments, reading: Reading, options: Options) -> Tree<'text> {
    let has_lines = reading == Reading::Lines;
    let masked = masked(text, &comments.spans);
    let tree = Parser::new(&masked, options, reading).parse();
    let mut tree = Tree {
        text,
        tokens: with_comments(&tree.tokens, &comments.spans),
        nodes: tree.nodes,
        documents: tree.documents,
        problems: tree.problems,
        remarks: tree.remarks,
        syntax: match options.json {
            _ if has_lines => Syntax::JsonLines,
            Json::Json5 => Syntax::Json5,
            _ => Syntax::Json,
        },
        json: options.json,
        toml: None,
        lines: OnceLock::new(),
        anchors: OnceLock::new(),
        comments: OnceLock::new(),
        line_marks: OnceLock::new(),
        large_maps: OnceLock::new(),
        large_lists: OnceLock::new(),
        first_line_end: OnceLock::new(),
    };
    let lines = Lines::new(text);
    // the columns were counted without the comments
    for problem in tree.problems.iter_mut().chain(&mut tree.remarks) {
        problem.place = problem.place.map(|place| lines.place(text, place.offset));
    }
    // where the brackets of a document end
    let is_closed = |span: &Span| tree.raw(*span).ends_with(['}', ']']);
    let roots = tree.roots().map(|root| tree.node(root).span);
    let ends: Vec<usize> = roots.filter(is_closed).map(|span| span.end as usize).collect();
    let is_behind = |at: usize| {
        let count = ends.partition_point(|end| *end <= at);
        let end = count.checked_sub(1).and_then(|last| ends.get(last));
        end.is_some_and(|end| !has_lines || *end > line_start(text, at))
    };
    for problem in &mut tree.problems {
        let is_behind = problem.place.is_some_and(|place| is_behind(place.offset));
        let at = problem.place.map_or(0, |place| place.offset);
        let is_half = problem.code == "wrong-escape" && text.get(at..).is_some_and(|rest| rest.starts_with("\\u"));
        if is_half {
            let message = "this escape is wrong or only one half of a character";
            (problem.message, problem.hint) = (message.into(), "write both halves, such as \\ud83d\\ude00".into());
        } else if problem.code == "wrong-escape" && options.json == Json::Json5 {
            (problem.message, problem.hint) = (ESCAPE_IN_JSON5.0.into(), ESCAPE_IN_JSON5.1.into());
        } else if problem.message.starts_with("a colon") && !is_behind {
            problem.message = "a colon is missing before this".into();
            problem.hint = "write it behind the key".into();
        } else if problem.code == "control-character" {
            problem.message = problem.message.replace("YAML", "JSON");
        } else if has_lines && problem.code == "unclosed-bracket" {
            problem.message = problem.message.replace("never closed", "not closed on its line");
            problem.hint = "write each value on one line, or call the file .json if it is a single value".into();
        } else if let Some((message, hint)) = in_words_of_json(problem.code, is_behind, has_lines) {
            (problem.message, problem.hint) = (message.into(), hint.into());
        }
    }
    let first = tree
        .problems
        .first()
        .and_then(|problem| problem.place)
        .map(|place| place.offset);
    let is_before_first = |at: usize| first.is_none_or(|first| line_start(text, at) <= first);
    let conflict = first.and_then(|_| first_conflict(text));
    let own = match (comments.unclosed, comments.open_quote) {
        _ if let Some(conflict) = conflict => {
            tree.problems.clear();
            Err(conflict)
        }
        (Some(at), quote) if quote.is_none_or(|quote| at < quote) => {
            tree.problems.clear();
            Err(Finding::new(
                at,
                "unclosed-comment",
                "the /* is never closed",
                "add a */",
            ))
        }
        // the parser goes on to the next quote, and its mistake is only a consequence
        (_, Some(at)) if is_before_first(at) => {
            tree.problems.clear();
            let message = "this quote is not closed on its line";
            Err(Finding::new(at, "unclosed-quote", message, "add the missing quote"))
        }
        _ if let Some(at) = comments.single_escape.filter(|at| is_before_first(*at)) => {
            tree.problems.clear();
            Err(Finding::new(at, UNCLEAR, SINGLE_ESCAPE.0, SINGLE_ESCAPE.1))
        }
        _ if options.json == Json::Json5
            && let Some(at) = other_line_end(text, &comments.spans) =>
        {
            tree.problems.clear();
            let message = "this comment has an invisible line break (U+2028 or U+2029), which ends it in JSON5";
            Err(Finding::new(at, "not-json", message, "remove the invisible character"))
        }
        _ if first.is_none() => check(&tree),
        _ => Ok(None),
    };
    keep_first(&mut tree.problems, has_lines);
    match own {
        Ok(None) => {}
        Ok(Some(_)) => tree.syntax = Syntax::Json5,
        Err(finding) => {
            let place = lines.place(text, finding.at);
            let problem = crate::Problem::new(finding.code, finding.message, finding.hint).at(place);
            tree.problems.insert(0, problem);
        }
    }
    tree
}

/// After a mistake the parser forgets the open brackets, so the next ones are only consequences.
fn keep_first(problems: &mut Vec<crate::Problem>, has_lines: bool) {
    let line = |problem: &crate::Problem| problem.place.map(|place| place.line);
    if has_lines {
        problems.dedup_by_key(|problem| line(problem));
    } else {
        problems.truncate(1);
    }
}

const WRONG_ESCAPE: (&str, &str) = ("JSON does not know this escape", "write \\\\ for a backslash");

const ESCAPE_IN_JSON5: (&str, &str) = ("this escape cannot be read here", "write the character itself");

/// The parser speaks of YAML and can show the text that it does not understand.
fn in_words_of_json(code: &str, is_behind: bool, has_lines: bool) -> Option<(&'static str, &'static str)> {
    // these are about the line and not about JSON
    if matches!(
        code,
        "merge-conflict" | "foreign-space" | "control-character" | "byte-order-mark"
    ) {
        return None;
    }
    if is_behind {
        let hint = if has_lines {
            "put each value on a line of its own"
        } else {
            "remove it, or put a comma between the values and [ ] around them"
        };
        return Some((MORE_TEXT, hint));
    }
    match code {
        "missing-comma" | "second-colon" => Some(("a comma is missing before this", "add it")),
        "extra-comma" | "wrong-bracket" | "unclosed-bracket" | "unclosed-quote" => None,
        "wrong-escape" => Some(WRONG_ESCAPE),
        _ if has_lines => Some((NO_MEANING, "check the quotes and the commas on this line")),
        _ => Some((
            NO_MEANING,
            "check the quotes and the commas on this line and on the one above",
        )),
    }
}

/// The code of a problem with JSON5 that YAML would read in another way.
pub(crate) const UNCLEAR: &str = "unclear-json5";

const SINGLE_ESCAPE: (&str, &str) = (
    "a text in single quotes with a backslash cannot be read here",
    "write it in double quotes",
);

const NO_MEANING: &str = "this has no meaning in JSON";

fn other_line_end(text: &str, comments: &[Span]) -> Option<usize> {
    comments.iter().find_map(|comment| {
        let comment_text = text.get(comment.range()).filter(|text| text.starts_with("//"))?;
        Some(comment.start as usize + comment_text.find(['\u{2028}', '\u{2029}'])?)
    })
}

const MORE_TEXT: &str = "there is more text behind the last bracket";

/// True for a map or a list with a comment in it or in front of it. `/*/` and `//cdn/x` can also be words.
pub(crate) fn is_commented(text: &str) -> bool {
    let comments = find_comments(text);
    let is_clear = |comment: &Span| {
        let inside = text.get(comment.range()).unwrap_or_default();
        inside
            .get(2..)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
    };
    comments.starts_with_bracket && comments.spans.iter().any(is_clear)
}

pub(crate) fn has_comments(text: &str) -> bool {
    !find_comments(text).spans.is_empty()
}

/// True for `{{` or `{%` outside of quotes and comments.
pub(crate) fn has_action(text: &str) -> bool {
    find_comments(text).has_action
}

/// The comments of a JSON text. `None` if a text or a comment has no end.
pub(crate) fn closed_comments(text: &str) -> Option<Vec<Span>> {
    let comments = find_comments(text);
    (comments.unclosed.is_none() && comments.open_quote.is_none()).then_some(comments.spans)
}

fn find_comments(text: &str) -> Comments {
    let bytes = text.as_bytes();
    let byte = |at: usize| bytes.get(at).copied();
    let line_end = |at: usize| {
        let rest = bytes.get(at..).unwrap_or_default();
        at + rest.iter().take_while(|byte| !is_break(Some(**byte))).count()
    };
    let mut comments = Comments::default();
    let mut at = if text.starts_with(BYTE_ORDER_MARK) {
        BYTE_ORDER_MARK.len()
    } else {
        0
    };
    // the last character that is no blank and in no comment
    let mut before = None;
    while let Some(here) = byte(at) {
        comments.starts_with_bracket |= before.is_none() && matches!(here, b'{' | b'[');
        let next = byte(at + 1);
        let end = match (here, next) {
            (b' ' | b'\t' | b'\n' | b'\r', _) => {
                at += 1;
                continue;
            }
            (b'/', Some(b'/')) => line_end(at),
            (b'/', Some(b'*')) => {
                let rest = text.get(at + 2..).unwrap_or_default();
                rest.find("*/").map_or_else(
                    || {
                        comments.unclosed = Some(at);
                        text.len()
                    },
                    |length| at + 2 + length + 2,
                )
            }
            (b'"' | b'\'', _) if here == b'"' || matches!(before, None | Some(b'{' | b'[' | b',' | b':')) => {
                let end = end_of_quotes(bytes, at);
                if end.is_none() {
                    comments.open_quote.get_or_insert(at);
                }
                let start = at;
                at = end.unwrap_or_else(|| line_end(at));
                if here == b'\'' && text.get(start..at).is_some_and(|quoted| quoted.contains('\\')) {
                    comments.single_escape.get_or_insert(start);
                }
                before = Some(here);
                continue;
            }
            _ => {
                let close = match (here, next) {
                    (b'{', Some(b'{')) => Some("}}"),
                    (b'{', Some(b'%')) => Some("%}"),
                    _ => None,
                };
                comments.has_action |= close.is_some();
                // a comment in an action belongs to the template
                let rest = close.and_then(|close| Some(text.get(at..)?.find(close)? + close.len()));
                at += rest.unwrap_or(1);
                before = Some(here);
                continue;
            }
        };
        comments.spans.push(Span::new(at, end));
        at = end;
    }
    comments.has_value = before.is_some();
    comments
}

/// Behind the closing quote. `None` if there is none on this line.
fn end_of_quotes(bytes: &[u8], start: usize) -> Option<usize> {
    let quote = bytes.get(start);
    let mut at = start + 1;
    while let Some(byte) = bytes.get(at) {
        match byte {
            b'\n' | b'\r' => return None,
            b'\\' if !is_break(bytes.get(at + 1).copied()) => at += 1,
            _ if Some(byte) == quote => return Some(at + 1),
            _ => {}
        }
        at += 1;
    }
    None
}

/// The end of the last word before this place, comments and blanks not counted.
pub(crate) fn end_before(text: &str, at: usize) -> usize {
    let comments = find_comments(text).spans;
    let mut end = at;
    loop {
        end = text
            .get(..end)
            .unwrap_or_default()
            .trim_end_matches([' ', '\t', '\n', '\r'])
            .len();
        let next = comments.partition_point(|comment| (comment.end as usize) < end);
        match comments.get(next).filter(|comment| comment.end as usize == end) {
            Some(comment) => end = comment.start as usize,
            None => return end,
        }
    }
}

/// The text with blanks in place of the comments, so every other character keeps its place.
#[cfg(feature = "second-opinion")]
pub(crate) fn without_comments<'text>(tree: &Tree<'text>) -> std::borrow::Cow<'text, str> {
    let spans: Vec<Span> = tree.comments().map(|comment| comment.span).collect();
    masked(tree.text, &spans)
}

/// The same for these comments.
pub(crate) fn masked<'text>(text: &'text str, comments: &[Span]) -> std::borrow::Cow<'text, str> {
    if comments.is_empty() {
        return text.into();
    }
    let mut masked = String::with_capacity(text.len());
    let mut at = 0;
    for comment in comments {
        masked.push_str(text.get(at..comment.start as usize).unwrap_or_default());
        let inside = text.get(comment.range()).unwrap_or_default().bytes();
        masked.extend(inside.map(|byte| if is_break(Some(byte)) { char::from(byte) } else { ' ' }));
        at = comment.end as usize;
    }
    masked.push_str(text.get(at..).unwrap_or_default());
    masked.into()
}

/// Puts the comments back between the blanks.
fn with_comments(tokens: &[Token], comments: &[Span]) -> Vec<Token> {
    let mut found = Vec::with_capacity(tokens.len());
    let mut open = comments.iter().peekable();
    for token in tokens {
        if !matches!(token.kind, TokenKind::Space | TokenKind::Break) {
            // only a text with mistakes has a comment inside of a word
            while open.next_if(|comment| comment.start < token.span.end).is_some() {}
            found.push(*token);
            continue;
        }
        let mut start = token.span.start;
        while start < token.span.end {
            let Some(comment) = open.peek().filter(|comment| comment.start < token.span.end) else {
                found.push(Token {
                    kind: token.kind,
                    span: Span { start, ..token.span },
                });
                break;
            };
            if start < comment.start {
                found.push(Token {
                    kind: token.kind,
                    span: Span {
                        start,
                        end: comment.start,
                    },
                });
            }
            if token.span.start <= comment.start {
                found.push(Token {
                    kind: TokenKind::Comment,
                    span: **comment,
                });
            }
            start = comment.end.min(token.span.end);
            if comment.end > token.span.end {
                break;
            }
            open.next();
        }
    }
    found
}

/// True if each comment is a word such as `//example.com/logo.png` for YAML, or already in quotes or behind a `#`.
fn is_meant_as_yaml(yaml: &Tree, comments: &Comments, is_valid_json: bool) -> bool {
    if !yaml.problems.is_empty() {
        return false;
    }
    if yaml.is_template() {
        return true;
    }
    // as in http://example.com, where a # behind it is a comment of YAML
    let is_in_url = |comment: &Span| {
        let before = yaml.text.get(..comment.start as usize).unwrap_or_default();
        before.ends_with(':')
            && before
                .trim_end_matches(':')
                .ends_with(|last: char| last.is_ascii_alphanumeric())
    };
    let spans = comments
        .spans
        .iter()
        .filter(|comment| is_valid_json || !is_in_url(comment));
    let spans: Vec<Span> = spans.copied().collect();
    // a # in such a comment would hide the rest of it, but the /* of /lib/* starts no comment
    let is_hidden = |inner: Comment| {
        let next = spans.partition_point(|comment| comment.end <= inner.span.start);
        spans.get(next).is_some_and(|comment| comment.start < inner.span.start)
    };
    if is_valid_json && yaml.comments().any(is_hidden) {
        return false;
    }
    let is_inside = |span: Span| {
        let next = spans.partition_point(|comment| comment.start < span.start);
        spans.get(next).is_some_and(|comment| comment.start < span.end)
    };
    let is_word = |id: NodeId| {
        let node = yaml.node(id);
        let raw = yaml.raw(node.span);
        let has_no_value = || {
            let entry = yaml
                .parent(id)
                .and_then(|map| yaml.entries(map).find(|(key, _)| *key == id));
            entry.is_some_and(|(_, value)| yaml.node(value).outer().is_empty())
        };
        !raw.contains([' ', '\t', '\n', '\r', '"']) && !has_no_value()
    };
    let nodes = yaml.roots().flat_map(|root| yaml.below(root));
    nodes
        .filter(|id| yaml.node(*id).style == Style::Plain && is_inside(yaml.node(*id).span))
        .all(is_word)
}

/// Finds what YAML allows and JSON does not. Returns the first place that only JSON5 allows.
fn check(tree: &Tree) -> Result<Option<u32>, Finding> {
    let has_lines = tree.syntax == Syntax::JsonLines;
    let wrong_mark = |token: &Token| {
        let at = token.span.start as usize;
        let (message, hint) = match token.kind {
            TokenKind::Comment if has_lines => ("a file with a JSON value on each line has no comments", "remove it"),
            TokenKind::ByteOrderMark if at > 0 => ("the invisible mark U+FEFF has no meaning here", "remove it"),
            TokenKind::Comment if tree.raw(token.span).starts_with('#') => (
                "JSON has no comments with #",
                "write // in front of the comment, if the program that reads the file knows it",
            ),
            TokenKind::DocumentStart | TokenKind::DocumentEnd | TokenKind::Directive => {
                ("this line has no meaning in JSON", "remove it")
            }
            TokenKind::Anchor | TokenKind::Alias => (
                "anchors and aliases have no meaning in JSON",
                "write the value itself, or put the text in double quotes",
            ),
            TokenKind::Tag => (
                "a tag has no meaning in JSON",
                "remove it, or put the text in double quotes",
            ),
            TokenKind::Question => ("a question mark has no meaning in JSON", "remove it"),
            _ => return None,
        };
        Some(Finding::new(at, "not-json", message, hint))
    };
    if let Some(finding) = tree.tokens.iter().find_map(wrong_mark) {
        return Err(finding);
    }
    if let Some(second) = tree.documents.get(1).filter(|_| !has_lines) {
        return Err(Finding::new(
            second.span.start as usize,
            "not-json",
            MORE_TEXT,
            "remove it",
        ));
    }
    let mut only_in_json5 = None;
    // each open map or list, with the number of children seen so far
    let mut open: Vec<(NodeId, usize)> = Vec::new();
    for visit in tree.roots().flat_map(|root| tree.walk(root)) {
        let id = match visit {
            crate::Visit::Enter(id) => id,
            crate::Visit::Leave(_) => {
                open.pop();
                continue;
            }
        };
        let mut is_key = false;
        if let Some((around, count)) = open.last_mut() {
            is_key = tree.node(*around).kind == Kind::Map && count.is_multiple_of(2);
            *count += 1;
        }
        let node = tree.node(id);
        if check_node(tree, node, is_key)? == Syntax::Json5 {
            only_in_json5.get_or_insert(node.span.start);
        }
        if node.is_collection() {
            open.push((id, 0));
        }
    }
    Ok(only_in_json5)
}

fn check_node(tree: &Tree, node: &Node, is_key: bool) -> Result<Syntax, Finding> {
    let start = node.span.start as usize;
    let raw = tree.raw(node.span);
    let wrong = |message: &str, hint: &str| Err(Finding::new(start, "not-json", message, hint));
    let is_json5 = tree.json == Json::Json5;
    let unclear = |message: &str, hint: &str| Err(Finding::new(start, UNCLEAR, message, hint));
    match (node.kind, node.style) {
        (Kind::Map, Style::Flow) if is_key && text_before(tree, start).ends_with('{') => Err(Finding::new(
            start - 1,
            "not-json",
            "{{ }} has no meaning in JSON",
            "write all of it in double quotes, such as \"{{ name }}\"",
        )),
        (Kind::Map | Kind::List, _) if is_key => wrong("a key in JSON has to be a text", "put it in double quotes"),
        (Kind::Map, _) if node.is_bare => {
            wrong("a pair in a list needs braces in JSON", "write it as {\"key\": value}")
        }
        (Kind::Map | Kind::List, Style::Flow) => Ok(Syntax::Json),
        (Kind::Map, _) => wrong("a map needs braces in JSON", "write it as {\"key\": value}"),
        (Kind::List, _) => wrong("a list needs brackets in JSON", "write it as [1, 2]"),
        (_, Style::Empty) if is_key => wrong("a key is missing before the colon", "write it in double quotes"),
        (_, Style::Empty) => wrong("a value is missing here", "write null if it is empty"),
        (_, Style::Double | Style::Single) if raw.contains(['\n', '\r']) => wrong(
            "a text in quotes has to end on its line in JSON",
            "add the missing quote, or write \\n for a line break",
        ),
        (_, Style::Double) => match wrong_escape(raw) {
            Some(place) if is_json5 => Err(Finding::new(
                start + place,
                "wrong-escape",
                ESCAPE_IN_JSON5.0,
                ESCAPE_IN_JSON5.1,
            )),
            Some(place) => Err(Finding::new(
                start + place,
                "wrong-escape",
                WRONG_ESCAPE.0,
                WRONG_ESCAPE.1,
            )),
            None => Ok(Syntax::Json),
        },
        (_, Style::Single) if raw.len() > 2 && raw.contains("''") => wrong(
            "a comma is missing between two texts",
            "add it, or put the whole text in double quotes",
        ),
        (_, Style::Single) => Ok(Syntax::Json5),
        (_, Style::Plain) if is_key && is_name(raw) => Ok(Syntax::Json5),
        (_, Style::Plain) if is_key && raw.contains(':') => unclear(
            "after a key without quotes, a space is needed behind the colon here",
            "add the space, or write the key in double quotes",
        ),
        (_, Style::Plain) if is_key && is_json5 => wrong("this key cannot be read here", "write it in double quotes"),
        (_, Style::Plain) if is_key => wrong("this key needs double quotes in JSON", "write it in double quotes"),
        (_, Style::Plain) => match read_word(raw).yaml12 {
            _ if matches!(raw, "null" | "true" | "false") || crate::write::is_json_number(raw) => Ok(Syntax::Json),
            Meaning::Integer(_) | Meaning::Float(_) if is_number_in_json5(raw) => Ok(Syntax::Json5),
            _ if let Some(place) = second_word(raw) => Err(Finding::new(
                start + place,
                "missing-comma",
                "a comma is missing before this",
                "add it",
            )),
            _ if is_json5 && is_other_number(raw) => unclear(
                "this number cannot be read here",
                "write it in the usual way, such as 255 or 0xff",
            ),
            Meaning::Integer(_) | Meaning::Float(_) if let Some(hint) = hint_for_number(raw) => {
                wrong(OTHER_NUMBER, hint)
            }
            _ => wrong(
                "a text needs double quotes in JSON, only numbers, true, false and null have none",
                "write it in double quotes",
            ),
        },
        _ => wrong("this has no meaning in JSON", "write it in double quotes"),
    }
}

fn text_before<'text>(tree: &Tree<'text>, at: usize) -> &'text str {
    tree.text.get(..at).unwrap_or_default()
}

/// Behind the line break of `1` and `2` on two lines, which YAML reads as one text.
fn second_word(raw: &str) -> Option<usize> {
    let (first, rest) = raw.split_once(['\n', '\r'])?;
    let is_value = |word: &str| matches!(word, "null" | "true" | "false") || crate::write::is_json_number(word);
    let blanks = rest.len() - rest.trim_start().len();
    is_value(first.trim_end()).then_some(first.len() + 1 + blanks)
}

/// JSON5 knows them, but YAML takes them for a text.
pub(crate) fn is_other_number(raw: &str) -> bool {
    let digits = raw.trim_start_matches(['+', '-']);
    let hex = digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X"));
    matches!(digits, "Infinity" | "NaN")
        || hex.is_some_and(|hex| !hex.is_empty() && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

const OTHER_NUMBER: &str = "JSON writes this number in another way";

/// How to write a number of YAML or JSON5 in JSON. `None` if this is not one.
fn hint_for_number(raw: &str) -> Option<&'static str> {
    if !matches!(read_word(raw).yaml12, Meaning::Integer(_) | Meaning::Float(_)) {
        return None;
    }
    let digits = raw.trim_start_matches(['+', '-']);
    Some(match digits.as_bytes() {
        [b'0', b'x' | b'o', ..] => "write it with the digits 0 to 9 only, such as 255",
        [b'0', b'0'..=b'9', ..] => "remove the zero in front, or write it in double quotes if it is a text",
        [b'.', b'0'..=b'9', ..] => "write a 0 before the dot",
        [b'0'..=b'9', ..] if digits.ends_with('.') => "remove the dot at the end",
        [b'0'..=b'9', ..] => "remove the plus",
        _ => "write another number, null, or a text in double quotes",
    })
}

/// The place of the first escape that only YAML knows.
fn wrong_escape(raw: &str) -> Option<usize> {
    let bytes = raw.as_bytes();
    let mut at = 0;
    while let Some(byte) = bytes.get(at) {
        if *byte == b'\\' {
            if !matches!(
                bytes.get(at + 1),
                Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' | b'u')
            ) {
                return Some(at);
            }
            at += 1;
        }
        at += 1;
    }
    None
}

fn is_name(raw: &str) -> bool {
    let is_letter = |letter: char| letter.is_alphabetic() || matches!(letter, '_' | '$');
    raw.starts_with(is_letter)
        && raw.chars().all(|letter| is_letter(letter) || letter.is_numeric())
        && !matches!(read_word(raw).yaml12, Meaning::Null | Meaning::Boolean(_))
}

/// `0xFF`, `+1`, `.5` and `5.`, but not `017` or `0o17`.
fn is_number_in_json5(raw: &str) -> bool {
    let digits = raw.trim_start_matches(['+', '-']);
    if let Some(hex) = digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        return raw == digits && hex.bytes().all(|byte| byte.is_ascii_hexdigit());
    }
    let has_zero_in_front = digits.len() > 1 && digits.starts_with('0') && digits.as_bytes().get(1) != Some(&b'.');
    raw.len() - digits.len() <= 1
        && !has_zero_in_front
        && digits
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'.' | b'e' | b'E' | b'+' | b'-'))
}
