//! Limits what can be changed in a template. If the effect of an action is unclear, the answer is no.

use crate::entries::{Places, is_gap};
use crate::find::Found;
use crate::lines::{count_breaks, is_line_start, line_end, lines};
use crate::parser::problem_in_definition;
use crate::parser::template::find_actions;
use crate::path::Path;
use crate::problem::{Problem, Result};
use crate::text::Span;
use crate::tree::{Kind, NodeId, Style, TokenKind, Tree};
use crate::write::parse_value;

impl Tree<'_> {
    /// An unquoted `{{ name }}`, which YAML reads as a map in a map. `None` in a template, where it is an action.
    pub fn bare_action(&self, value: NodeId) -> Option<&str> {
        let is_flow_map = |id: NodeId| {
            let node = self.node(id);
            node.kind == Kind::Map && node.style == Style::Flow
        };
        if !is_flow_map(value) {
            return None;
        }
        let mut entries = self.entries(value);
        let (key, inner) = entries.next()?;
        let is_bare = entries.next().is_none() && is_flow_map(key) && self.node(inner).style == Style::Empty;
        let text = self.raw(self.node(value).span);
        (is_bare && text.starts_with("{{") && text.ends_with("}}")).then_some(text)
    }
}

/// True for an action that only Go templates have, as in Helm.
pub fn is_go_action(action: &str) -> bool {
    const FUNCTIONS: [&str; 12] = [
        "and", "default", "eq", "include", "index", "not", "or", "printf", "quote", "required", "template", "tpl",
    ];
    let content = action.trim_start_matches(['{', '-']).trim_start();
    let first = content.split([' ', '\t', '}']).next().unwrap_or_default();
    content.starts_with(['.', '$', '(']) || FUNCTIONS.contains(&first)
}

/// Also finds the other actions of Helm, by a name such as `.Values.x` or `$name` in them.
pub fn is_helm_action(action: &str) -> bool {
    let mut quote = None;
    let mut is_start = true;
    let mut characters = action.trim_start_matches(['{', '-']).chars();
    while let Some(character) = characters.next() {
        match quote {
            Some('"' | '\'') if character == '\\' => drop(characters.next()),
            Some(open) if open == character => quote = None,
            Some(_) => {}
            None if is_start && matches!(character, '.' | '$') => return true,
            None if matches!(character, '"' | '\'' | '`') => quote = Some(character),
            None => {}
        }
        is_start = character.is_whitespace() || matches!(character, '(' | '|' | ',');
    }
    is_go_action(action)
}

/// Also in quotes and in comments.
pub(crate) fn has_helm_action(text: &str) -> bool {
    if !text.contains("{{") {
        return false;
    }
    let mut actions = find_actions(text.as_bytes())
        .into_iter()
        .filter_map(|span| text.get(span.range()));
    actions.any(|action| action.starts_with("{{") && is_helm_action(action))
}

/// True if actions have lines of their own. Then only the rendered text has to be YAML.
pub(crate) fn has_lines_with_actions(text: &str) -> bool {
    let is_action = |line: &str| line.starts_with("{{") || line.starts_with("{%");
    lines(text).any(|line| is_action(line.trim_start()))
}

/// The line of the first `<% %>`, as in Ruby on Rails. It can go over several lines.
pub fn first_ruby_action(text: &str) -> Option<usize> {
    let (before, _) = text.split_once("<%").filter(|(_, rest)| rest.contains("%>"))?;
    Some(1 + count_breaks(before))
}

/// Refuses values behind an alias and values with an action.
pub(crate) fn target(places: &Places, document: usize, path: &Path) -> Result<Found> {
    let found = own_value(places, document, path)?;
    check(places, found.value, path)?;
    Ok(found)
}

/// Refuses only values behind an alias.
pub(crate) fn own_value(places: &Places, document: usize, path: &Path) -> Result<Found> {
    let found = places.tree.find(document, path)?;
    match found.alias {
        Some(alias) => Err(comes_from_alias(places, alias, path)),
        None => Ok(found),
    }
}

pub(crate) fn comes_from_alias(places: &Places, alias: NodeId, path: &Path) -> Problem {
    let tree = places.tree;
    let line = |id: NodeId| places.true_line(tree.node(id).span.start);
    let name = if tree.node(alias).kind == Kind::Alias {
        tree.alias(alias)
    } else {
        ""
    };
    let message = match tree.anchors().target(alias) {
        Some(anchor) => format!(
            "{path} comes from the alias on line {}, change it at the anchor &{name} on line {}",
            line(alias),
            places.true_line(tree.node(anchor).outer_start)
        ),
        None => format!(
            "{path} comes from the merge key on line {}, change it there",
            line(alias)
        ),
    };
    let hint = "a change there counts for every place with this alias";
    Problem::new("through-alias", message, hint).at(tree.place_of(alias))
}

/// Refuses a value with an action in it, or with one after it that could add to it.
pub(crate) fn check(places: &Places, value: NodeId, path: &Path) -> Result<()> {
    let is_open = is_open(places, Some(value).filter(|value| !places.is_absent(*value)));
    check_actions(places, value, path, is_open)
}

/// Why a template has no values, although there is text in one of its definitions.
pub(crate) fn unreadable_definition(tree: &Tree) -> Option<Problem> {
    let problem = problem_in_definition(tree.text()).filter(|_| tree.is_template())?;
    let line = problem.place.map_or(1, |place| place.line);
    let hint = "change the template itself".into();
    Some(Problem { hint, ..problem }.during(format!("the definition around line {line} cannot be read")))
}

/// Refuses a text without a value if a definition or an action can have one.
pub(crate) fn check_empty(places: &Places) -> Result<()> {
    if !places.tree.is_template() {
        return Ok(());
    }
    if let Some(problem) = unreadable_definition(places.tree) {
        return Err(problem);
    }
    let actions = find_actions(places.text.as_bytes());
    let writes = |action: &&Span| !is_silent(places.tree.raw(**action)) && !is_in_comment(places, **action);
    match actions.iter().find(writes) {
        Some(action) => Err(belongs_to_template(places, *action, &Path::default(), CAN_ADD)),
        None => Ok(()),
    }
}

/// Refuses to add to a value that is only `{{ name }}`.
pub(crate) fn check_collection(places: &Places, collection: NodeId, path: &Path) -> Result<()> {
    if places.tree.bare_action(collection).is_some() {
        let action = places.node(collection).span;
        return Err(belongs_to_template(places, action, path, BELONGS));
    }
    check(places, collection, path)
}

/// Refuses a map or a list that an action between its entries or below the last one can change.
pub(crate) fn check_entries(tree: &Tree, collection: NodeId, path: &Path) -> Result<()> {
    if !tree.is_template() {
        return Ok(());
    }
    let (start, end) = (tree.node(collection).span.start, tree.node(collection).span.end);
    let tokens = tree.tokens();
    let first = tokens.partition_point(|token| token.span.start < start);
    let near = tokens.get(first..).unwrap_or_default().iter();
    let is_block = tree.node(collection).style == Style::Block;
    let near = near.take_while(|token| token.span.start < end || is_block && is_gap(token.kind));
    let mut actions = near.filter(|token| token.kind == TokenKind::Template);
    let Some(token) = actions.find(|token| token.span.start < end || !is_silent(tree.raw(token.span))) else {
        return Ok(());
    };
    // the token can have more than the action
    let mut actions = find_actions(tree.text().as_bytes()).into_iter();
    let action = actions.find(|action| action.end > token.span.start);
    let effect = if token.span.start < end { BELONGS } else { CAN_ADD };
    Err(belongs_to_template(
        &Places::new(tree),
        action.unwrap_or(token.span),
        path,
        effect,
    ))
}

/// Refuses a value that would absorb the output of an action after it.
pub(crate) fn check_new_value(places: &Places, old: NodeId, path: &Path, new: &str) -> Result<()> {
    let tree = parse_value(new, places.tree.syntax);
    let value = Places::new(&tree);
    let root = value.root(0).filter(|root| !value.is_absent(*root));
    check_actions(places, old, path, is_open(&value, root))
}

/// True if the next lines could add to the value.
fn is_open(places: &Places, value: Option<NodeId>) -> bool {
    // an anchor or a tag alone can belong to what an action writes below it
    let is_open = |style| matches!(style, Style::Block | Style::Literal | Style::Folded | Style::Empty);
    value.is_none_or(|value| is_open(places.node(value).style))
}

fn check_actions(places: &Places, value: NodeId, path: &Path, is_open: bool) -> Result<()> {
    if !places.tree.is_template() {
        return Ok(());
    }
    let actions = find_actions(places.text.as_bytes());
    let wrong = |action: &Span, effect: &str| Err(belongs_to_template(places, *action, path, effect));
    let (start, end) = own_range(places, value);
    let overlaps = |action: &&Span| (action.start as usize) < end && action.end as usize > start;
    if let Some(action) = actions.iter().find(overlaps) {
        return wrong(action, BELONGS);
    }
    let next = next_content(places, end);
    let behind = |action: &&Span| action.start as usize >= end && (action.start as usize) < next;
    let can_add = |action: &&Span| !is_silent(places.tree.raw(**action)) && !is_in_comment(places, **action);
    match actions.iter().filter(behind).find(can_add).filter(|_| is_open) {
        Some(action) => wrong(action, CAN_ADD),
        None => Ok(()),
    }
}

const BELONGS: &str = "belongs to this value";
const CAN_ADD: &str = "can add something to this value";

fn belongs_to_template(places: &Places, action: Span, path: &Path, effect: &str) -> Problem {
    let name = path.name();
    let place = places.tree.place(action.start);
    let shown = shown_action(places.tree.raw(action));
    let line = places.true_line(action.start);
    let message =
        format!("{name}: the template action {shown} on line {line} {effect}, so only the template decides what it is");
    Problem::new("template-action", message, "change the template itself").at(place)
}

/// From the colon or the dash to the end of the last line, without a comment there.
fn own_range(places: &Places, value: NodeId) -> (usize, usize) {
    let Some(entry) = places.entry_of(value) else {
        let region = places.region(places.node(value).document as usize).span;
        return (region.start as usize, region.end as usize);
    };
    let (start, end) = (entry.mark.unwrap_or(places.start(value)), places.end(value));
    if places.is_flow(entry.owner) {
        return (start, end);
    }
    let last = if is_line_start(places.text, end) {
        end
    } else {
        line_end(places.text, end)
    };
    let comment = places.comments_between(end, last).first();
    (start, comment.map_or(last, |comment| comment.span.start as usize))
}

/// Skips blanks, comments and actions.
fn next_content(places: &Places, at: usize) -> usize {
    let tokens = places.tree.tokens();
    let first = tokens.partition_point(|token| (token.span.start as usize) < at);
    let mut rest = tokens.get(first..).unwrap_or_default().iter();
    rest.find(|token| !is_gap(token.kind))
        .map_or(places.text.len(), |token| token.span.start as usize)
}

fn is_in_comment(places: &Places, action: Span) -> bool {
    let tokens = places.tree.tokens();
    let token = tokens.get(tokens.partition_point(|token| token.span.end <= action.start));
    token.is_some_and(|token| token.kind == TokenKind::Comment)
}

/// What an action has to do with an if, a loop or a variable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Part {
    Opens,
    /// Such as an else.
    GoesOn,
    Ends,
    Sets,
}

pub(crate) fn part_of_block(action: &str) -> Option<Part> {
    let is_jinja = action.starts_with("{%");
    let rest = action.trim_start_matches(['{', '%', '-', '+']).trim_start();
    let end = rest.find(|letter: char| !letter.is_alphanumeric() && letter != '_');
    let (word, rest) = rest.split_at(end.unwrap_or(rest.len()));
    match word {
        "set" if is_jinja && rest.contains('=') => Some(Part::Sets),
        "for" | "macro" | "raw" | "call" | "filter" | "autoescape" | "set" | "block" if is_jinja => Some(Part::Opens),
        "block" if rest.trim_start().starts_with('"') => Some(Part::Opens),
        "if" | "with" => Some(Part::Opens),
        "range" | "define" if !is_jinja => Some(Part::Opens),
        "elif" if is_jinja => Some(Part::GoesOn),
        "else" => Some(Part::GoesOn),
        "break" | "continue" if !is_jinja => Some(Part::GoesOn),
        "end" if !is_jinja => Some(Part::Ends),
        _ if is_jinja && word.starts_with("end") => Some(Part::Ends),
        "" if !is_jinja && !action.starts_with("{#") && is_silent(action) && rest.starts_with('$') => Some(Part::Sets),
        _ => None,
    }
}

/// The first action in this part of the text whose other half is not in it.
pub(crate) fn half_of_block(places: &Places, actions: &[Span], (start, end): (usize, usize)) -> Option<Span> {
    let first = actions.partition_point(|action| (action.end as usize) <= start);
    let here = actions.get(first..).unwrap_or_default().iter();
    let mut open = Vec::new();
    for action in here.take_while(|action| (action.start as usize) < end) {
        if (action.start as usize) < start || action.end as usize > end {
            return Some(*action);
        }
        match part_of_block(places.tree.raw(*action)) {
            Some(Part::Opens) => open.push(*action),
            Some(Part::GoesOn) if open.is_empty() => return Some(*action),
            Some(Part::Ends) if open.pop().is_none() => return Some(*action),
            _ => {}
        }
    }
    open.first().copied()
}

/// Conditions, loops, variables and comments print nothing.
pub(crate) fn is_silent(action: &str) -> bool {
    const GO: [&str; 8] = ["if", "else", "end", "range", "with", "define", "break", "continue"];
    const JINJA: [&str; 16] = [
        "if", "elif", "else", "endif", "for", "endfor", "set", "endset", "macro", "endmacro", "with", "endwith",
        "import", "from", "raw", "endraw",
    ];
    let first_word = |text: &str, words: &[&str]| {
        let end = text
            .find(|letter: char| !letter.is_alphanumeric() && letter != '_')
            .unwrap_or(text.len());
        words.contains(&text.get(..end).unwrap_or_default())
    };
    if let Some(rest) = action.strip_prefix("{%") {
        return first_word(rest.trim_start_matches(['-', '+']).trim_start(), &JINJA);
    }
    let Some(rest) = action.strip_prefix("{{") else {
        return action.starts_with("{#");
    };
    let rest = rest.trim_start_matches('-').trim_start();
    let sets_variable = || {
        let (before, after) = rest.split_once('=').unwrap_or_default();
        let names = before.trim_end_matches(':').trim_end();
        let is_name = |name: &str| {
            let name = name.trim().strip_prefix('$');
            name.is_some_and(|name| name.chars().all(|letter| letter.is_alphanumeric() || letter == '_'))
        };
        !names.is_empty() && names.split(',').all(is_name) && !after.starts_with('=')
    };
    rest.starts_with("/*") || first_word(rest, &GO) || sets_variable()
}

/// What `indent 4` or `nindent 4` does as the last step of an action.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Indent {
    /// The lines start on a new line.
    pub(crate) is_new_line: bool,
    /// The spaces in front of the first line. Jinja leaves it where it is.
    pub(crate) first: usize,
    /// The spaces in front of the others.
    pub(crate) spaces: usize,
}

pub(crate) fn own_indent(action: &str) -> Option<Indent> {
    let inside = action.trim_matches(['{', '}', '-', ' ', '\t', '\r', '\n']);
    let (mut quote, mut depth, mut last) = (None, 0, 0);
    for (at, letter) in inside.char_indices() {
        match (quote, letter) {
            (Some(open), _) => quote = quote.filter(|_| open != letter),
            (None, '"' | '\'' | '`') => quote = Some(letter),
            (None, '(') => depth += 1,
            (None, ')') => depth -= 1,
            (None, '|') if depth == 0 => last = at + 1,
            _ => {}
        }
    }
    let step = inside.get(last..)?.trim_start();
    let end = step.find(|letter: char| !letter.is_ascii_alphabetic())?;
    let (name, rest) = step.split_at_checked(end)?;
    let is_new_line = match name {
        "nindent" => true,
        "indent" => false,
        _ => return None,
    };
    let number = rest.trim_start_matches(['(', ' ']);
    let end = number.find(|letter: char| !letter.is_ascii_digit());
    let spaces = number.get(..end.unwrap_or(number.len()))?.parse().ok()?;
    let is_jinja = rest.starts_with('(');
    let first = if is_jinja && !rest.to_ascii_lowercase().contains("true") {
        0
    } else {
        spaces
    };
    Some(Indent {
        is_new_line,
        first,
        spaces,
    })
}

/// A template action for a message. Its texts are left out, because the one of `default` could be a password.
pub fn shown_action(action: &str) -> String {
    let mut open = String::new();
    let mut rest = action;
    while let Some(start) = rest.find(['"', '\'', '`']) {
        let (before, text) = rest.split_at(start);
        let quote = text.chars().next().unwrap_or_default();
        let mut is_escaped = false;
        let end = text.char_indices().skip(1).find(|(_, letter)| {
            let is_end = *letter == quote && !is_escaped;
            is_escaped = *letter == '\\' && !is_escaped && quote != '`';
            is_end
        });
        let (text, after) = text.split_at(end.map_or(text.len(), |(end, _)| end + 1));
        open.push_str(before);
        // the name of another template
        let is_name = ["include", "template"]
            .iter()
            .any(|word| before.trim_end().ends_with(word));
        if is_name {
            open.push_str(text);
        } else {
            open.push_str(&format!("{quote}...{quote}"));
        }
        rest = after;
    }
    open.push_str(rest);
    let words = open.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() > 60 {
        words.chars().take(60).chain("...".chars()).collect()
    } else {
        words
    }
}

/// New actions could change what the ones around them do.
pub(crate) fn check_new_text(places: &Places, text: &str) -> Result<()> {
    if !places.tree.is_template() {
        return Ok(());
    }
    let is_jinja = places.text.contains("{%");
    let Some(mark) = ["{{", "{%", "{#"]
        .into_iter()
        .find(|mark| text.contains(mark) && (*mark != "{#" || is_jinja))
    else {
        return Ok(());
    };
    let message = format!("the new value has {mark} in it, which would start a new template action");
    Err(Problem::new(
        "template-action",
        message,
        "write it into the template yourself",
    ))
}

pub(crate) fn check_whole(places: &Places) -> Result<()> {
    if !places.tree.is_template() {
        return Ok(());
    }
    let message =
        "this is a template and stays in one piece, because a cut could leave an if or a range without its end";
    Err(Problem::new("template", message, "split what the template produces"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_in_a_message_has_no_texts() {
        for (action, shown) in [
            ("{{ .Values.pw }}", "{{ .Values.pw }}"),
            (
                "{{ .Values.pw | default \"hunter2\" | quote }}",
                "{{ .Values.pw | default \"...\" | quote }}",
            ),
            ("{{ pw | default('hunter2') }}", "{{ pw | default('...') }}"),
            (r#"{{ "it's \"hunter2\"" }}"#, r#"{{ "..." }}"#),
            (r"{{ `\` | hunter }}", "{{ `...` | hunter }}"),
            ("{{ default 'hunter2 }}", "{{ default '...'"),
            (
                "{{- include \"web.labels\" . | nindent 4 }}",
                "{{- include \"web.labels\" . | nindent 4 }}",
            ),
        ] {
            assert_eq!(shown_action(action), shown);
        }
        assert_eq!(shown_action(&format!("{{{{ .{} }}}}", "x".repeat(80))).len(), 63);
    }

    #[test]
    fn braces_without_quotes_are_noticed() {
        let text = "a: {{ name }}\nb: {{name}} \nc: [{{ x | y }}]\nd: {{ a: 1 }: 2}\ne: {a: {b: 1}}\nf: {{ a }, b}\n\
                    g: \"{{ x }}\"\nh: { { x } }\n";
        let tree = crate::parse(text);
        let root = tree.documents()[0].root.unwrap();
        let found: Vec<_> = tree.below(root).filter_map(|id| tree.bare_action(id)).collect();
        assert_eq!(found, ["{{ name }}", "{{name}}", "{{ x | y }}"]);
        for action in [
            "{{ .Values.x }}",
            "{{- .x }}",
            "{{ include \"a\" . }}",
            "{{ $x }}",
            "{{ not .x }}",
        ] {
            assert!(is_go_action(action), "{action}");
        }
        for action in ["{{ name }}", "{{ x | default(1) }}", "{{ included }}", "{{ a.b }}"] {
            assert!(!is_go_action(action), "{action}");
        }
    }

    #[test]
    fn an_action_of_helm_has_a_name_with_a_dot_or_a_dollar_sign() {
        for action in [
            "{{ toYaml .Values.resources }}",
            "{{- upper .Values.x -}}",
            "{{ b64enc $name }}",
            "{{ int (.Values.x) }}",
            "{{ ternary \"a\" 'b' .Values.x }}",
            "{{ lookup \"v1\" \"Secret\" .Release.Namespace \"x\" }}",
            "{{ toYaml . }}",
            "{{ replace \"\\\"\" \"\" .x }}",
            "{{ replace `\\` \"/\" .x }}",
            "{{ include \"name\" }}",
        ] {
            assert!(is_helm_action(action), "{action}");
        }
        for action in [
            "{{ name }}",
            "{{ user.name | default('.x') }}",
            "{{ lookup('env', '$HOME') }}",
            "{{ x ~ \" .y \\\" .z\" }}",
            "{{ a.b }}",
        ] {
            assert!(!is_helm_action(action), "{action}");
        }
        assert!(has_helm_action("# {{ .Values.x }}\n") && has_helm_action("a: {{ y }}\nb: \"{{ .x }}\"\n"));
        assert!(!has_helm_action("a: {{ y }}\nb: .x\nc: '{% if .x %}'\n"));
    }

    #[test]
    fn the_spaces_of_the_last_step_count() {
        let indent = |action| own_indent(action).map(|indent| (indent.is_new_line, indent.first, indent.spaces));
        for (action, expected) in [
            ("{{- include \"x\" . | nindent 4 }}", Some((true, 4, 4))),
            ("{{ toYaml .x | indent 12 }}", Some((false, 12, 12))),
            ("{{ nindent 2 (include \"x\" .) }}", Some((true, 2, 2))),
            ("{{ x | to_nice_yaml(indent=2) | indent(4) }}", Some((false, 0, 4))),
            ("{{ x | indent(4, true) }}", Some((false, 4, 4))),
            ("{{ \"a | indent 2\" | upper }}", None),
            ("{{ include \"x.indented\" . }}", None),
            ("{{ include \"x\" (.y | nindent 4) }}", None),
            ("{{ .x | indent 2 | trim }}", None),
            ("{{ .x | nindent $n }}", None),
        ] {
            assert_eq!(indent(action), expected, "{action}");
        }
    }

    #[test]
    fn only_some_actions_write_something() {
        for silent in [
            "{{ if .x }}",
            "{{- else -}}",
            "{{end}}",
            "{{/* x */}}",
            "{{- /* x */ -}}",
            "{{ $x := 1 }}",
            "{{ $a, $b = f }}",
            "{{ range .x }}",
            "{% if x %}",
            "{%- endfor %}",
            "{# x #}",
            "{%+ set x = 1 %}",
        ] {
            assert!(is_silent(silent), "{silent}");
        }
        for loud in [
            "{{ .x }}",
            "{{ include \"x\" . }}",
            "{{ iffy }}",
            "{{ $x }}",
            "{{ $x == 1 }}",
            "{{ eq $x 1 }}",
            "{% include x %}",
            "{{ end_x }}",
        ] {
            assert!(!is_silent(loud), "{loud}");
        }
    }
}
