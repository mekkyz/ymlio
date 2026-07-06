//! Checks our reading with an independent parser, because two parsers of our own could share a mistake.

use crate::problem::Result;
use crate::tree::Tree;

/// The answer of the second parser. Different data is an error, not an opinion.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum SecondOpinion {
    /// It reads the same data.
    Agrees,
    /// It cannot read the text, for this reason. That says nothing against our reading.
    Refused(String),
    /// The feature `second-opinion` is off.
    NotAsked,
}

impl SecondOpinion {
    /// The weaker of two opinions.
    pub(crate) fn and(self, other: SecondOpinion) -> SecondOpinion {
        if self == SecondOpinion::Agrees { other } else { self }
    }
}

/// Compares the tree with what the second parser reads.
#[cfg(not(feature = "second-opinion"))]
pub fn ask(_tree: &Tree) -> Result<SecondOpinion> {
    Ok(SecondOpinion::NotAsked)
}

/// Compares the tree with what the second parser reads.
#[cfg(feature = "second-opinion")]
pub fn ask(tree: &Tree) -> Result<SecondOpinion> {
    if tree.is_toml() {
        return crate::toml::second_opinion::compare(tree);
    }
    if tree.is_settings() {
        return Ok(SecondOpinion::NotAsked);
    }
    granit::compare(tree)
}

#[cfg(feature = "second-opinion")]
mod granit {
    use super::SecondOpinion;
    use crate::parser::without_comments;
    use crate::problem::{Problem, Result};
    use crate::text::BYTE_ORDER_MARK;
    use crate::tree::{Kind, NodeId, Style, Syntax, Tree, Visit};
    use granit_parser::{Event, Parser, ScalarStyle};
    use std::borrow::Cow;
    use std::collections::HashMap;

    #[derive(PartialEq, Eq, Debug)]
    struct Step<'text> {
        kind: Option<Kind>,
        value: Cow<'text, str>,
        style: Option<Style>,
        tag: Option<String>,
        anchor: Option<Cow<'text, str>>,
    }

    impl Step<'_> {
        const LEAVE: Step<'static> = Step {
            kind: None,
            value: Cow::Borrowed(""),
            style: None,
            tag: None,
            anchor: None,
        };
    }

    pub(super) fn compare(tree: &Tree) -> Result<SecondOpinion> {
        // libyaml and the official test suite disagree on blanks at the very end of block text
        let is_disputed = tree.text().ends_with([' ', '\t']);
        compare_with(tree, true).or_else(|problem| {
            if tree.is_template() {
                // it takes an action for normal text
                Ok(SecondOpinion::Refused("it does not know template actions".into()))
            } else if is_disputed {
                compare_with(tree, false)
            } else {
                Err(problem)
            }
        })
    }

    fn compare_with(tree: &Tree, is_like_libyaml: bool) -> Result<SecondOpinion> {
        let text = if tree.syntax == Syntax::JsonLines {
            as_documents(tree.text())
        } else if tree.is_json() {
            without_comments(tree)
        } else {
            Cow::Borrowed(tree.text())
        };
        let theirs = match read(&text, is_like_libyaml) {
            Ok(documents) => documents,
            Err(reason) => return Ok(SecondOpinion::Refused(reason)),
        };
        let ours = tree.documents();
        if ours.len() != theirs.len() {
            let message = format!(
                "a second parser reads {} documents and not {}",
                theirs.len(),
                ours.len()
            );
            return Err(Problem::new("second-opinion", message, HINT));
        }
        for (ours, theirs) in ours.iter().zip(theirs) {
            let mut theirs = theirs.into_iter();
            for visit in ours.root.iter().flat_map(|root| tree.walk(*root)) {
                let (Visit::Enter(id) | Visit::Leave(id)) = visit;
                let own = if let Visit::Enter(_) = visit {
                    step(tree, id)
                } else {
                    Step::LEAVE
                };
                if theirs.next().as_ref() != Some(&own) {
                    let place = tree.place_of(id);
                    return Err(
                        Problem::new("second-opinion", "a second parser reads this value differently", HINT).at(place),
                    );
                }
            }
        }
        Ok(SecondOpinion::Agrees)
    }

    /// It does not know that a line can be a document.
    fn as_documents(text: &str) -> Cow<'_, str> {
        let lines = text.trim_start_matches(BYTE_ORDER_MARK).split(['\n', '\r']);
        let mut documents = String::with_capacity(text.len() + text.len() / 8);
        for line in lines.filter(|line| !line.trim_matches([' ', '\t']).is_empty()) {
            documents.push_str("--- ");
            documents.push_str(line);
            documents.push('\n');
        }
        documents.into()
    }

    const HINT: &str = "nothing was written, write this place in a simpler way or report it";

    fn step<'tree>(tree: &'tree Tree, id: NodeId) -> Step<'tree> {
        let node = tree.node(id);
        Step {
            kind: Some(node.kind),
            value: tree.value(id),
            style: Some(node.style),
            tag: tree.explicit_tag(id),
            anchor: tree.anchor(id).map(Cow::Borrowed),
        }
    }

    fn read(text: &str, is_like_libyaml: bool) -> std::result::Result<Vec<Vec<Step<'_>>>, String> {
        const DEEPEST: usize = 10_000;
        let options = granit_parser::options! {
            strict_indentation: false,
            emit_anchor_events: true,
            emit_comments: false,
            emit_unresolved_aliases: true,
            block_scalar_eof_without_line_feed: is_like_libyaml,
            flow_nesting_limit: DEEPEST,
            block_nesting_limit: DEEPEST,
        };
        let mut documents: Vec<Vec<Step>> = Vec::new();
        let mut names = HashMap::new();
        for next in Parser::new_from_str_with_options(text, options) {
            let (event, _) = next.map_err(|error| format!("line {}: {}", error.marker().line(), error.info()))?;
            let tag = event.tag().map(ToString::to_string);
            let step = match event {
                Event::DocumentStart { .. } => {
                    documents.push(Vec::new());
                    continue;
                }
                Event::Anchor { anchor_id, name, .. } => {
                    // a comment comes after the node that it belongs to
                    if let Some(step) = documents.last_mut().and_then(|steps| steps.last_mut()) {
                        step.anchor = Some(name.clone());
                    }
                    names.insert(anchor_id, name);
                    continue;
                }
                Event::Alias { anchor_id, .. } => alias(names.get(&anchor_id).cloned().unwrap_or_default()),
                Event::UnresolvedAlias { name, .. } => alias(name),
                Event::Scalar { value, style, .. } => {
                    let (style, value) = match style {
                        ScalarStyle::Plain { implicit: true, .. } => (Style::Empty, Cow::Borrowed("")),
                        ScalarStyle::Plain { .. } => (Style::Plain, value),
                        ScalarStyle::SingleQuoted { .. } => (Style::Single, value),
                        ScalarStyle::DoubleQuoted { .. } => (Style::Double, value),
                        ScalarStyle::Literal { .. } => (Style::Literal, value),
                        ScalarStyle::Folded { .. } => (Style::Folded, value),
                        _ => return Err("it has a style that is not known here".into()),
                    };
                    Step {
                        kind: Some(Kind::Scalar),
                        value,
                        style: Some(style),
                        tag,
                        anchor: None,
                    }
                }
                Event::SequenceStart { style, .. } => collection(Kind::List, style, tag),
                Event::MappingStart { style, .. } => collection(Kind::Map, style, tag),
                Event::SequenceEnd { .. } | Event::MappingEnd { .. } => Step::LEAVE,
                _ => continue,
            };
            if let Some(steps) = documents.last_mut() {
                steps.push(step);
            }
        }
        Ok(documents)
    }

    fn alias(name: Cow<'_, str>) -> Step<'_> {
        Step {
            kind: Some(Kind::Alias),
            value: name,
            style: Some(Style::Plain),
            tag: None,
            anchor: None,
        }
    }

    fn collection(kind: Kind, style: granit_parser::StructureStyle, tag: Option<String>) -> Step<'static> {
        let style = if style == granit_parser::StructureStyle::Flow {
            Style::Flow
        } else {
            Style::Block
        };
        Step {
            kind: Some(kind),
            value: Cow::Borrowed(""),
            style: Some(style),
            tag,
            anchor: None,
        }
    }
}

#[cfg(all(test, feature = "second-opinion"))]
mod tests {
    use super::*;
    use crate::{Kind, parse};

    #[test]
    fn the_second_parser_agrees() {
        for text in [
            "a: &x [1, 'two', \"th\\u0072ee\"]\nb: *x\nc: |+\n  text\n\nd: >-\n  a\n  b\ne:\n",
            "%TAG !e! tag:example.com,2000:\n---\n!e!a {b: !!str 1}\n--- !own\n- ! x\n...\n",
            "part: *from_another_part\n",
            "text: |\n  no line break at the end",
            "text: |+\n  blanks at the end\n   ",
            "text: |+\n\n  \n ",
            "text: |+\n ",
            "",
            "# only a comment",
        ] {
            assert_eq!(
                ask(&parse(text).valid().unwrap()).unwrap(),
                SecondOpinion::Agrees,
                "{text}"
            );
        }
    }

    #[test]
    fn another_reading_is_found() {
        let text = "a: &x 1\nb: [two, *x]\n";
        let root = parse(text).documents()[0].root.unwrap();
        for wrong in parse(text).below(root).collect::<Vec<_>>() {
            let mut tree = parse(text).valid().unwrap();
            let node = &mut tree.nodes[wrong];
            match node.kind {
                Kind::Scalar | Kind::Alias => node.span.end -= 1,
                Kind::Map | Kind::List => node.style = crate::Style::Empty,
            }
            assert_eq!(ask(&tree).unwrap_err().code, "second-opinion", "{wrong:?}");
        }
    }

    #[test]
    fn a_text_that_it_cannot_read_is_refused() {
        let tree = parse("{{ if x }}\na: 1\n{{ end }}\n").valid().unwrap();
        assert!(matches!(ask(&tree), Ok(SecondOpinion::Refused(_))));
    }
}
