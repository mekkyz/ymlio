//! Compares the data of two texts before one of them may be written.

use crate::anchors::Unreadable;
use crate::expected::Checked;
use crate::layout::shown_comment;
use crate::problem::{Note, Problem, Result};
use crate::program::PROGRAM;
use crate::reader::Form;
use crate::second_opinion::{self, SecondOpinion};
use crate::suggest::path_of;
use crate::text::excerpt;
use crate::tree::{Node, NodeId, Style, Tree, Visit};
use std::panic::resume_unwind;
use std::thread::Builder;

/// Only a successful comparison creates one, so nothing can be written unchecked.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Proof {
    nodes: usize,
    comments: usize,
    second_opinion: SecondOpinion,
}

impl Proof {
    /// Compares data and comments of two texts. A second parser has to agree on both.
    pub fn same(before: &Tree, after: &Tree) -> Result<Proof> {
        for tree in [before, after] {
            tree.check()?;
        }
        let (old, new) = (before.documents(), after.documents());
        if old.len() != new.len() {
            let message = format!("the number of documents changes from {} to {}", old.len(), new.len());
            return Err(Problem::new("other-data", message, mistake()));
        }
        let mut nodes = 0;
        for (old, new) in old.iter().zip(new) {
            if let (Some(old), Some(new)) = (old.root, new.root) {
                nodes += same_value(before, old, after, new)?;
            }
        }
        let comments = same_comments(before, after)?;
        Proof::of(Checked { nodes, comments }, &[before], after)
    }

    /// `after` is the text that will be written.
    pub(crate) fn of(checked: Checked, before: &[&Tree], after: &Tree) -> Result<Proof> {
        // for less text, it takes longer to start a thread
        const LARGE: usize = 1 << 16;
        let proof = Proof::known(checked, SecondOpinion::Agrees);
        let of_before = || before.iter().try_fold(proof.clone(), |proof, tree| proof.with(tree));
        let of_after = || proof.clone().written(&Unreadable::of(before), after);
        if after.text().len() < LARGE {
            return Ok(of_before()?.and(of_after()?));
        }
        let (before, after) = both(of_before, of_after);
        Ok(before?.and(after?))
    }

    fn and(self, other: Proof) -> Proof {
        let second_opinion = self.second_opinion.and(other.second_opinion);
        Proof { second_opinion, ..self }
    }

    pub(crate) fn known(checked: Checked, second_opinion: SecondOpinion) -> Proof {
        Proof {
            nodes: checked.nodes,
            comments: checked.comments,
            second_opinion,
        }
    }

    /// Refuses a text that no program can read. Mistakes that were there before may stay.
    pub(crate) fn written(self, before: &Unreadable, after: &Tree) -> Result<Proof> {
        after.check()?;
        match after.new_unreadable(before).or_else(|| after.lost_map(before)) {
            Some(problem) => Err(problem.without_place()),
            None => self.with(after),
        }
    }

    pub(crate) fn with(self, tree: &Tree) -> Result<Proof> {
        let second_opinion = self.second_opinion.and(second_opinion::ask(tree)?);
        Ok(Proof { second_opinion, ..self })
    }

    /// The number of nodes compared.
    pub fn nodes(&self) -> usize {
        self.nodes
    }

    /// The number of comments compared.
    pub fn comments(&self) -> usize {
        self.comments
    }

    /// What the second parser said.
    pub fn second_opinion(&self) -> &SecondOpinion {
        &self.second_opinion
    }

    /// A note if the second parser could not read the text.
    pub fn note(&self) -> Option<Note> {
        match &self.second_opinion {
            SecondOpinion::Refused(reason) => Some(Note::new(format!(
                "the second parser cannot read this text, so it was compared only once ({reason})"
            ))),
            SecondOpinion::Agrees | SecondOpinion::NotAsked => None,
        }
    }
}

/// Does two things at the same time, or one after the other where there are no threads, as in a browser.
fn both<One: Send, Two>(one: impl Fn() -> One + Sync, two: impl FnOnce() -> Two) -> (One, Two) {
    // as much as the first thread has on Linux
    const STACK: usize = 8 << 20;
    std::thread::scope(|scope| {
        let thread = Builder::new().stack_size(STACK).spawn_scoped(scope, &one);
        let second = two();
        let first = match thread {
            Ok(thread) => thread.join().unwrap_or_else(|panic| resume_unwind(panic)),
            Err(_) => one(),
        };
        (first, second)
    })
}

pub(crate) fn mistake() -> String {
    format!("nothing was written, this is a mistake in {PROGRAM}, please report it")
}

/// Compares two values with all their data, anchors and aliases, but not their style. Returns the number of nodes.
pub fn same_value(before: &Tree, old: NodeId, after: &Tree, new: NodeId) -> Result<usize> {
    let (mut old_steps, mut new_steps) = (before.walk(old), after.walk(new));
    let mut count = 0;
    loop {
        match (old_steps.next(), new_steps.next()) {
            (None, None) => return Ok(count),
            (Some(Visit::Enter(old)), Some(Visit::Enter(new))) => {
                count += 1;
                if let Some(message) = difference(before, old, after, new, false) {
                    return Err(other_data(before, old, message));
                }
            }
            (Some(Visit::Leave(_)), Some(Visit::Leave(_))) => {}
            (Some(Visit::Enter(id) | Visit::Leave(id)), _) => {
                return Err(other_data(before, id, "the number of entries changes".into()));
            }
            (None, Some(_)) => return Err(other_data(before, old, "the number of entries changes".into())),
        }
    }
}

fn other_data(before: &Tree, id: NodeId, message: String) -> Problem {
    Problem::new("other-data", message, mistake()).at(before.place_of(id))
}

/// Does not look at children. `is_copy` ignores anchors.
pub(crate) fn difference(before: &Tree, old: NodeId, after: &Tree, new: NodeId, is_copy: bool) -> Option<String> {
    let (old_node, new_node) = (before.node(old), after.node(new));
    if old_node.kind != new_node.kind {
        return Some(format!("{} becomes {}", before.describe(old), after.describe(new)));
    }
    if !is_written_alike(before, old_node, after, new_node)
        && let Some(message) = other_content(before, old, after, new)
    {
        return Some(message);
    }
    let anchor = before.anchor(old).filter(|_| !is_copy);
    if anchor != after.anchor(new) {
        let [old, new] = [anchor, after.anchor(new)].map(|name| excerpt(name.unwrap_or_default()));
        return Some(format!("the anchor changes from {old} to {new}"));
    }
    (old_node.has_action != new_node.has_action).then(|| "an action of the template moves".into())
}

/// The same text in the same style has the same content. Block text also depends on its indentation.
fn is_written_alike(before: &Tree, old: &Node, after: &Tree, new: &Node) -> bool {
    old.tag.is_none()
        && new.tag.is_none()
        && old.style == new.style
        && match old.style {
            Style::Plain | Style::Single | Style::Double => before.raw(old.span) == after.raw(new.span),
            _ => old.is_collection(),
        }
}

fn other_content(before: &Tree, old: NodeId, after: &Tree, new: NodeId) -> Option<String> {
    let (old_tag, new_tag) = (before.tag(old), after.tag(new));
    if old_tag != new_tag {
        return Some(format!(
            "the type changes from {} to {}",
            excerpt(&old_tag),
            excerpt(&new_tag)
        ));
    }
    let (old_value, new_value) = (before.value(old), after.value(new));
    let is_null = before.is_tagged(old, "null");
    // the value itself can be a password
    let path = || path_of(after, new).name();
    if old_value != new_value && !is_null {
        return Some(format!("the value of {} changes", path()));
    }
    let forms = (before.reading(old).form, after.reading(new).form);
    // block text cannot stand in brackets, and with an escape all programs read what most of them read before
    let is_block = matches!(before.node(old).style, Style::Literal | Style::Folded);
    let is_clearer = is_block && forms == (Form::OldBreak, Form::Text);
    let has_other_form = forms.0 != forms.1 && !is_null && !is_clearer;
    has_other_form.then(|| format!("the value of {} means something else with quotes than without", path()))
}

fn same_comments(before: &Tree, after: &Tree) -> Result<usize> {
    let mut count = 0;
    let mut new = after.comments();
    for old in before.comments() {
        let text = before.raw(old.span);
        if new.next().is_none_or(|new| after.raw(new.span) != text) {
            let message = format!("the comment {} is lost or changed", shown_comment(text));
            return Err(Problem::new("other-comment", message, mistake()).at(before.place(old.span.start)));
        }
        count += 1;
    }
    match new.next() {
        Some(new) => {
            let message = format!("the comment {} is new", shown_comment(after.raw(new.span)));
            Err(Problem::new("other-comment", message, mistake()))
        }
        None => Ok(count),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    fn compare(before: &str, after: &str) -> Result<Proof> {
        Proof::same(&parse(before), &parse(after))
    }

    #[test]
    fn the_layout_does_not_matter() {
        let before = "# top\na: &x [1, 'two', \"on\"] # why\nb: *x\nc: ~\nd: |\n  one\n  two\n";
        let after = "# top\na: &x\n  - 1 # why\n  - two\n  - 'on'\nb: *x\nc:\nd: \"one\\ntwo\\n\"\n";
        let proof = compare(before, after).unwrap();
        assert_eq!((proof.nodes(), proof.comments()), (12, 2));
        assert_eq!(proof.note(), None);
        assert!(!cfg!(feature = "second-opinion") || *proof.second_opinion() == SecondOpinion::Agrees);
    }

    #[test]
    fn every_change_of_the_data_is_found() {
        for (before, after, expected) in [
            ("a: 1", "a: 2", "the value of a changes"),
            ("a: 1", "a: '1'", "the type changes"),
            ("a: 1", "a: 1.0", "the type changes"),
            ("a: x", "a: [x]", "a single value becomes a list"),
            ("a: 1\nb: 2", "b: 2\na: 1", "the value of b changes"),
            ("a: [1, 2]", "a: [1]", "the number of entries"),
            ("a: [1]", "a: [1, 2]", "the number of entries"),
            ("a: 1", "a: 1\nb: 2", "the number of entries"),
            ("a: &x 1", "a: 1", "the anchor changes"),
            (
                "a: &x 1\nb: &y 1\nc: *x",
                "a: &x 1\nb: &y 1\nc: *y",
                "the value of c changes",
            ),
            ("a: !x 1", "a: 1", "the type changes"),
            // only the end is the same as in the tag of YAML
            ("a: !my:null x", "a: !my:null y", "the value of a changes"),
            ("a: 1", "a: 1\n---\nb: 1", "the number of documents"),
            ("a: 1 # x", "a: 1", "the comment \"# x\" is lost"),
            ("a: 1 # x", "a: 1 # y", "is lost or changed"),
            ("a: 1", "a: 1 # y", "the comment \"# y\" is new"),
        ] {
            let problem = compare(before, after).unwrap_err();
            assert!(problem.message.contains(expected), "{before} to {after}: {problem}");
        }
    }

    /// Either direction has been missed before.
    #[test]
    fn quotes_count_where_some_program_needs_them() {
        for word in [
            "on",
            "Off",
            "no",
            "YES",
            "y",
            "N",
            "12:30:00",
            "-1:30",
            "190:20:30.15",
            "=",
            "<<",
            "2001-12-14",
            "1e3",
            "1_0",
        ] {
            for quoted in [
                format!("\"{word}\""),
                format!("'{word}'"),
                format!("|-\n  {word}"),
                format!("!!str {word}"),
            ] {
                let (plain, quoted) = (format!("a: {word}\n"), format!("a: {quoted}\n"));
                assert!(compare(&plain, &quoted).is_err(), "{word} may become {quoted}");
                assert!(compare(&quoted, &plain).is_err(), "{quoted} may become {word}");
                compare(&quoted, &format!("a: \"{word}\"\n")).unwrap();
            }
        }
        for word in ["hello", "nothing", "a:b", "v1.2", "80, 443", "-x", "---x"] {
            compare(&format!("a: {word}\n"), &format!("a: \"{word}\"\n")).unwrap();
        }
    }

    /// Whatever wrote the text, it comes past here.
    #[test]
    fn a_text_that_no_program_can_read_is_never_proven() {
        let prove = |before: &str, after: &str| {
            let (before, after) = (parse(before), parse(after));
            Proof::of(Checked::default(), &[&before], &after).map_err(|problem| problem.code)
        };
        for (before, after, expected) in [
            ("", "a: *x\n", "unknown-alias"),
            ("a: *x\n", "a: *x\nb: *x\n", "unknown-alias"),
            ("a: *x\n", "a: *y\n", "unknown-alias"),
            ("a: &x 1\nb: *x\n", "a: 1\nb: *x\n", "unknown-alias"),
            ("a: 1\n", "a: [1\n", "unclosed-bracket"),
        ] {
            assert_eq!(prove(before, after).unwrap_err(), expected, "{before:?} to {after:?}");
        }
        for (before, after) in [("a: *x\nb: *x\n", "c: *x\n"), ("", "a: &x 1\nb: *x\n")] {
            prove(before, after).unwrap();
        }
    }

    #[test]
    fn two_things_are_done_at_the_same_time() {
        use std::sync::mpsc::channel;
        use std::time::Duration;
        let ((send_one, receive_one), (send_two, receive_two)) = (channel(), channel());
        let receive_one = std::sync::Mutex::new(receive_one);
        // each one waits for the other
        let wait = Duration::from_secs(20);
        let one = || {
            send_two.send(1).unwrap();
            receive_one.lock().unwrap().recv_timeout(wait)
        };
        let two = || {
            send_one.send(2).unwrap();
            receive_two.recv_timeout(wait)
        };
        assert_eq!(both(one, two), (Ok(2), Ok(1)));
    }

    #[test]
    fn a_large_text_is_compared_like_a_small_one() {
        let long = "x".repeat(70_000);
        let deep = format!("a: {}{}\n", "[".repeat(5_000), "]".repeat(5_000));
        for text in [format!("a: {long}\n"), format!("{deep}b: {long}\n")] {
            let proof = compare(&text, &text).unwrap();
            assert_eq!(proof.note(), None);
            let problem = compare(&text, &text.replacen('a', "b", 1)).unwrap_err();
            assert_eq!(problem.code, "other-data");
        }
        let template = format!("{{{{- if .x }}}}\na: {long}\n{{{{- end }}}}\n");
        assert_eq!(
            compare(&template, &template).unwrap().note().is_some(),
            cfg!(feature = "second-opinion")
        );
        // the mistake of the old text comes first, as if one was asked after the other
        let (plain, open) = (format!("a: {long}\n"), format!("a: [{long}\n"));
        let [before, mut wrong] = [&template, &plain].map(|text| parse(text).valid().unwrap());
        let root = wrong.first_root().unwrap();
        wrong.nodes[root].style = Style::Flow;
        let prove = |before: &Tree, after: &Tree| Proof::of(Checked::default(), &[before], after);
        let after = parse(&open);
        let code = |proof: Result<Proof>| proof.map_err(|problem| problem.code).err();
        let asks = cfg!(feature = "second-opinion");
        assert_eq!(
            code(prove(&wrong, &after)),
            Some(if asks { "second-opinion" } else { "unclosed-bracket" })
        );
        assert_eq!(code(prove(&wrong, &before)), asks.then_some("second-opinion"));
        assert_eq!(code(prove(&before, &wrong)), asks.then_some("second-opinion"));
    }

    #[test]
    fn a_text_with_a_mistake_proves_nothing() {
        assert_eq!(compare("a: [1", "a: [1").unwrap_err().code, "unclosed-bracket");
    }

    #[test]
    fn a_template_is_compared_only_once_and_says_so() {
        let text = "{{- if .x }}\na: {{ .y }}\n{{- end }}\n";
        let proof = compare(text, text).unwrap();
        assert_eq!(proof.note().is_some(), cfg!(feature = "second-opinion"));
    }
}
