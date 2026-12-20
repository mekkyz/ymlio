//! The comparison of two texts before one of them may be written.

use crate::expected::Checked;
use crate::problem::{Note, Problem, Result};
use crate::second_opinion::{self, SecondOpinion};
use crate::text::excerpt;
use crate::tree::{NodeId, Tree, Visit};

/// Shows that a new text holds what it should. Only a successful comparison makes one, so nothing can be written that
/// was not compared.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Proof {
    nodes: usize,
    comments: usize,
    second_opinion: SecondOpinion,
}

impl Proof {
    /// Compares two whole texts: the same documents with the same data and the same comments, in the same order.
    /// A second parser has to read the same in both.
    pub fn same(before: &Tree, after: &Tree) -> Result<Proof> {
        for tree in [before, after] {
            if let Some(problem) = tree.problems().first() {
                return Err(problem.clone());
            }
        }
        let (old, new) = (before.documents(), after.documents());
        if old.len() != new.len() {
            let message = format!("the number of documents changes from {} to {}", old.len(), new.len());
            return Err(Problem::new("other-data", message, MISTAKE));
        }
        let mut nodes = 0;
        for (old, new) in old.iter().zip(new) {
            if let (Some(old), Some(new)) = (old.root, new.root) {
                nodes += same_value(before, old, after, new)?;
            }
        }
        let comments = same_comments(before, after)?;
        let second_opinion = second_opinion::ask(before)?.and(second_opinion::ask(after)?);
        Ok(Proof {
            nodes,
            comments,
            second_opinion,
        })
    }

    /// Asks the second parser about texts that were compared with what they should hold.
    pub(crate) fn of(checked: Checked, texts: &[&Tree]) -> Result<Proof> {
        let mut second_opinion = SecondOpinion::Agrees;
        for tree in texts {
            second_opinion = second_opinion.and(second_opinion::ask(tree)?);
        }
        Ok(Proof {
            nodes: checked.nodes,
            comments: checked.comments,
            second_opinion,
        })
    }

    /// A comparison with a text that the second parser knows already.
    pub(crate) fn known(checked: Checked, second_opinion: SecondOpinion) -> Proof {
        Proof {
            nodes: checked.nodes,
            comments: checked.comments,
            second_opinion,
        }
    }

    /// Asks the second parser about one more text.
    pub(crate) fn with(self, tree: &Tree) -> Result<Proof> {
        let second_opinion = self.second_opinion.and(second_opinion::ask(tree)?);
        Ok(Proof { second_opinion, ..self })
    }

    /// How many nodes were compared.
    pub fn nodes(&self) -> usize {
        self.nodes
    }

    /// How many comments were compared.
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

pub(crate) const MISTAKE: &str = "nothing was written, this is a mistake in ymlio, please report it";

/// Compares two values with everything in them and returns the number of nodes: kinds, tags, values, order, names of
/// anchors and aliases, and what programs with YAML 1.1 and 1.2 read. How a value is written may be different.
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
    Problem::new("other-data", message, MISTAKE).at(before.place(before.node(id).span.start))
}

/// What is different between two nodes, without looking at what is in them. A copy has no anchor.
pub(crate) fn difference(before: &Tree, old: NodeId, after: &Tree, new: NodeId, is_copy: bool) -> Option<String> {
    let (old_node, new_node) = (before.node(old), after.node(new));
    if old_node.kind != new_node.kind {
        return Some(format!("{} becomes {}", before.describe(old), after.describe(new)));
    }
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
    if old_value != new_value && !is_null {
        return Some(format!(
            "the value changes from {} to {}",
            excerpt(&old_value),
            excerpt(&new_value)
        ));
    }
    if before.reading(old).form != after.reading(new).form && !is_null {
        return Some(format!(
            "{} means something else with quotes than without",
            excerpt(&old_value)
        ));
    }
    let anchor = before.anchor(old).filter(|_| !is_copy);
    if anchor != after.anchor(new) {
        let [old, new] = [anchor, after.anchor(new)].map(|name| excerpt(name.unwrap_or_default()));
        return Some(format!("the anchor changes from {old} to {new}"));
    }
    (old_node.has_action != new_node.has_action).then(|| "an action of the template moves".into())
}

/// Compares all comments in their order and returns their number.
fn same_comments(before: &Tree, after: &Tree) -> Result<usize> {
    let mut count = 0;
    let mut new = after.comments();
    for old in before.comments() {
        let text = before.raw(old.span);
        if new.next().is_none_or(|new| after.raw(new.span) != text) {
            let message = format!("the comment {} is lost or changed", excerpt(text));
            return Err(Problem::new("other-comment", message, MISTAKE).at(before.place(old.span.start)));
        }
        count += 1;
    }
    match new.next() {
        Some(new) => {
            let message = format!("the comment {} is new", excerpt(after.raw(new.span)));
            Err(Problem::new("other-comment", message, MISTAKE))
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
            ("a: 1", "a: 2", "the value changes"),
            ("a: 1", "a: '1'", "the type changes"),
            ("a: 1", "a: 1.0", "the type changes"),
            ("a: x", "a: [x]", "a single value becomes a list"),
            ("a: 1\nb: 2", "b: 2\na: 1", "the value changes"),
            ("a: [1, 2]", "a: [1]", "the number of entries"),
            ("a: [1]", "a: [1, 2]", "the number of entries"),
            ("a: 1", "a: 1\nb: 2", "the number of entries"),
            ("a: &x 1", "a: 1", "the anchor changes"),
            (
                "a: &x 1\nb: &y 1\nc: *x",
                "a: &x 1\nb: &y 1\nc: *y",
                "the value changes",
            ),
            ("a: !x 1", "a: 1", "the type changes"),
            // only the end is the same as in the tag of YAML
            ("a: !my:null x", "a: !my:null y", "the value changes"),
            ("a: 1", "a: 1\n---\nb: 1", "the number of documents"),
            ("a: 1 # x", "a: 1", "the comment \"# x\" is lost"),
            ("a: 1 # x", "a: 1 # y", "is lost or changed"),
            ("a: 1", "a: 1 # y", "the comment \"# y\" is new"),
        ] {
            let problem = compare(before, after).unwrap_err();
            assert!(problem.message.contains(expected), "{before} to {after}: {problem}");
        }
    }

    /// Both directions, because one of them was missed once.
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
