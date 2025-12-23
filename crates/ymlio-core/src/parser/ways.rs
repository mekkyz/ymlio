//! The text that a template writes on one way through its blocks. What an action prints is not known, so it stays.

use super::template::{Link, read};
use crate::template::{is_silent, own_indent};
use crate::text::Span;
use std::collections::HashSet;

/// More branches in one block are not tried.
const MOST_BRANCHES: usize = 8;

/// One text that the template can write.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Written {
    pub(crate) text: String,
    /// The place that all ways lead to.
    pub(crate) at: usize,
}

/// Which blanks the program removes around `{% %}`, apart from the ones that a `-` removes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Habits {
    /// The line break behind it, as Ansible does.
    trims: bool,
    /// The blanks in front of it.
    strips: bool,
}

/// The texts on different ways to a place. `None` if there are too many, or if the text there is written elsewhere.
pub(crate) fn ways_to(text: &str, at: usize) -> Option<Vec<Written>> {
    let (actions, links) = read(text);
    let template = Template { text, actions, links };
    if template
        .actions
        .iter()
        .any(|action| (action.start as usize + 1..action.end as usize).contains(&at))
    {
        return None;
    }
    let habits: &[(bool, bool)] = if text.contains("{%") || text.contains("{#") {
        &[(true, false), (true, true), (false, false)]
    } else {
        &[(false, false)]
    };
    let choices = template.choices(at)?;
    let written = |choice: &Vec<bool>| {
        let each = habits.iter().map(|(trims, strips)| {
            let habits = Habits {
                trims: *trims,
                strips: *strips,
            };
            template.write(choice, at, habits)
        });
        each.collect::<Option<Vec<_>>>()
    };
    let all = choices.iter().map(written).collect::<Option<Vec<_>>>()?;
    let mut all: Vec<Written> = all.into_iter().flatten().collect();
    all.dedup();
    Some(all)
}

struct Template<'text> {
    text: &'text str,
    actions: Vec<Span>,
    links: Vec<Link>,
}

/// The branches of one block, and the words of its `if`.
struct Block {
    branches: Vec<usize>,
    /// The words of the `if` or `else if` of each branch, `None` for `else`.
    conditions: Vec<Option<String>>,
    around: Option<usize>,
}

impl Block {
    /// The `else` that counts if no condition is true.
    fn last(&self) -> Option<usize> {
        let is_else = self.conditions.last().is_some_and(Option::is_none);
        self.branches.last().copied().filter(|_| is_else)
    }

    fn opening(&self) -> Option<&String> {
        self.conditions.first()?.as_ref()
    }
}

impl Template<'_> {
    fn start(&self, index: usize) -> usize {
        self.actions
            .get(index)
            .map_or(self.text.len(), |action| action.start as usize)
    }

    /// The words of a condition without `if` and `else`.
    fn condition(&self, index: usize) -> Option<String> {
        let action = self.actions.get(index)?;
        let inside = self.text.get(action.range())?;
        let inside = inside.trim_matches(['{', '}', '%', '-', '+', ' ', '\t', '\r', '\n']);
        let words = inside.split_whitespace();
        let words: Vec<_> = words
            .map(|word| if word == "elif" { "if" } else { word })
            .skip_while(|word| *word == "else")
            .collect();
        (!words.is_empty()).then(|| words.join(" "))
    }

    fn blocks(&self, at: usize) -> Vec<Block> {
        let first = self.links.iter().enumerate().filter(|(_, link)| link.opens());
        let block = |(first, _): (usize, &Link)| {
            let mut block = Block {
                branches: Vec::new(),
                conditions: Vec::new(),
                around: None,
            };
            let mut next = Some(first);
            while let Some(index) = next {
                let Some(link) = self.links.get(index).filter(|link| !link.ends()) else {
                    break;
                };
                next = link.next;
                let end = next.map_or(self.text.len(), |next| self.start(next));
                if (self.start(index)..end).contains(&at) {
                    block.around = Some(index);
                }
                let condition = self.condition(index);
                // nothing behind an else can count
                next = next.filter(|_| condition.is_some());
                block.branches.push(index);
                block.conditions.push(condition);
            }
            block
        };
        first.map(block).collect()
    }

    /// For each way whether an action starts a branch that is taken.
    fn choices(&self, at: usize) -> Option<Vec<Vec<bool>>> {
        let blocks = self.blocks(at);
        let around = |block: &&Block| block.around.is_some();
        let is_defining = |block: &Block| {
            let first = block.branches.first().and_then(|first| self.links.get(*first));
            first.is_some_and(Link::defines)
        };
        let most = blocks.iter().map(|block| block.branches.len()).max().unwrap_or(0);
        if most > MOST_BRANCHES || blocks.iter().filter(around).any(is_defining) {
            return None;
        }
        let mut same = HashSet::new();
        let mut same_else = HashSet::new();
        for block in blocks.iter().filter(around) {
            let place = block.branches.iter().position(|branch| Some(*branch) == block.around);
            match place.and_then(|place| block.conditions.get(place)) {
                Some(Some(condition)) => same.insert(condition),
                _ => block.opening().is_some_and(|opening| same_else.insert(opening)),
            };
        }
        let nth = |block: &Block, number: usize| block.branches.get(number).copied().or_else(|| block.last());
        let equal = |block: &Block| {
            let conditions = block.conditions.iter();
            let place = conditions.flatten().position(|condition| same.contains(condition));
            let branch = place.and_then(|place| block.branches.get(place).copied());
            let is_else = block.opening().is_some_and(|opening| same_else.contains(opening));
            branch
                .or_else(|| block.last().filter(|_| is_else))
                .or_else(|| block.last())
        };
        let choose = |choice: &dyn Fn(&Block) -> Option<usize>| {
            let mut taken = vec![false; self.links.len()];
            for block in blocks.iter().filter(|block| !is_defining(block)) {
                let branch = block.around.or_else(|| choice(block));
                if let Some(taken) = branch.and_then(|branch| taken.get_mut(branch)) {
                    *taken = true;
                }
            }
            taken
        };
        let mut all = vec![choose(&equal)];
        for number in 0..=most {
            let choice = choose(&|block| nth(block, number));
            if !all.contains(&choice) {
                all.push(choice);
            }
        }
        Some(all)
    }

    /// `None` if the place is not written on this way.
    fn write(&self, taken: &[bool], at: usize, habits: Habits) -> Option<Written> {
        let mut out = String::with_capacity(self.text.len());
        let mut place = None;
        // for each open block whether its branch is taken, and how many are not
        let (mut open, mut left_out) = (Vec::new(), 0_usize);
        let mut from = 0;
        let mut before = "";
        for (index, action) in self.actions.iter().enumerate() {
            let content = self.text.get(action.range())?;
            let start = action.start as usize;
            if left_out == 0 {
                self.write_text(&mut out, &mut place, (from, start), (before, content), at, habits);
            }
            let link = self.links.get(index)?;
            if link.is_else() || link.ends() {
                left_out -= usize::from(open.pop() == Some(false));
            }
            if link.opens() || link.is_else() {
                let is_taken = taken.get(index).copied().unwrap_or_default();
                left_out += usize::from(!is_taken);
                open.push(is_taken);
            } else if left_out == 0 && !link.ends() && !is_silent(content) {
                if let Some(indent) = own_indent(content) {
                    out.extend(indent.is_new_line.then_some('\n'));
                    out.extend(std::iter::repeat_n(' ', indent.first));
                }
                if start == at {
                    place = Some(out.len());
                }
                out.extend(
                    content
                        .chars()
                        .map(|letter| if matches!(letter, '\n' | '\r') { ' ' } else { letter }),
                );
            }
            from = action.end as usize;
            before = content;
        }
        if left_out == 0 {
            self.write_text(&mut out, &mut place, (from, self.text.len()), (before, ""), at, habits);
        }
        Some(Written { text: out, at: place? })
    }

    /// Writes the text between two actions without the blanks that they remove.
    fn write_text(
        &self,
        out: &mut String,
        place: &mut Option<usize>,
        (from, to): (usize, usize),
        (before, after): (&str, &str),
        at: usize,
        habits: Habits,
    ) {
        const BLANKS: [char; 4] = [' ', '\t', '\r', '\n'];
        let is_block = |action: &str| action.starts_with("{%") || action.starts_with("{#");
        let whole = self.text.get(from..to).unwrap_or_default();
        let mut text = whole;
        let mut is_line_start = from == 0;
        if ["-}}", "-%}", "-#}"].iter().any(|end| before.ends_with(end)) {
            text = text.trim_start_matches(BLANKS);
        } else if habits.trims && is_block(before) && !before.ends_with("+%}") {
            let rest = text.strip_prefix("\r\n").or_else(|| text.strip_prefix('\n'));
            is_line_start |= rest.is_some();
            text = rest.unwrap_or(text);
        }
        let start = to - text.len();
        if ["{{-", "{%-", "{#-"].iter().any(|mark| after.starts_with(mark)) {
            text = text.trim_end_matches(BLANKS);
        } else if habits.strips && is_block(after) && !after.starts_with("{%+") {
            let stripped = text.trim_end_matches([' ', '\t']);
            if stripped.ends_with(['\n', '\r']) || stripped.is_empty() && is_line_start {
                text = stripped;
            }
        }
        if (from..to).contains(&at) || at == to && after.is_empty() {
            *place = Some(out.len() + at.saturating_sub(start).min(text.len()));
        }
        out.push_str(text);
    }
}

#[cfg(test)]
mod tests {
    use super::{Written, ways_to};
    use std::collections::BTreeSet;

    /// The different texts, with a mark at the place.
    fn ways(text: &str, to: &str) -> BTreeSet<String> {
        let ways = ways_to(text, text.rfind(to).unwrap()).unwrap();
        let marked = |way: Written| {
            let (before, after) = way.text.split_at(way.at);
            format!("{before}@{after}")
        };
        ways.into_iter().map(marked).collect()
    }

    fn set<const N: usize>(ways: [&str; N]) -> BTreeSet<String> {
        ways.map(String::from).into()
    }

    #[test]
    fn each_way_has_one_branch_of_each_block() {
        let text = "{{ if a }}b{{ else if c }}d{{ else }}e{{ end }}{{ if f }}g{{ end }}{{ if c }}h{{ else }}i{{ end }}";
        assert_eq!(
            ways(text, "h"),
            set(["bg@h", "d@h", "e@h"]),
            "the same condition takes the same branch"
        );
        assert_eq!(ways(text, "i"), set(["bg@i", "d@i", "e@i"]));
        let text = "a{{ if b }}c{{ else if d }}e{{ end }}f";
        assert_eq!(ways(text, "f"), set(["ac@f", "ae@f", "a@f"]));
        let text = "{{ if a }}b{{ if c }}d{{ end }}{{ end }}e";
        assert_eq!(ways(text, "e"), set(["@e", "bd@e"]));
        let text = "{% if a %}b{% elif c %}d{% endif %}{% if c %}f{% endif %}";
        assert_eq!(ways(text, "f{"), set(["b@f", "d@f", "@f"]));
    }

    #[test]
    fn blanks_are_removed_as_the_programs_do_it() {
        for (text, expected) in [
            ("a:\n  {{- if b }}\n  c: 1\n  {{- end }}\n  d: 2", "a:\n  c: 1\n  @d: 2"),
            ("a: {{ if b -}}\n  c\n  {{- end }}\n  d: 2", "a: c\n  @d: 2"),
            ("a: {{ .b }}/\n  {{- .c }}\nd: 2", "a: {{ .b }}/{{- .c }}\n@d: 2"),
            (
                "a:\n  {{- .b | nindent 2 }}\nd: 2",
                "a:\n  {{- .b | nindent 2 }}\n@d: 2",
            ),
            ("a:\n{{ .b | indent 4 }}\nd: 2", "a:\n    {{ .b | indent 4 }}\n@d: 2"),
            ("a: {{ .b\n  | c }}\nd: 2", "a: {{ .b   | c }}\n@d: 2"),
            ("a{{/* b */ -}}\n  d: 2", "a@d: 2"),
        ] {
            assert_eq!(ways(text, "d: 2").last().unwrap(), expected, "{text}");
        }
        let jinja = "a:\n  {% if b %}\n  c: 1\n  {% endif %}\n  {#- x #}\n  d: 2";
        let expected = set([
            "a:\n    c: 1\n    @d: 2",
            "a:\n  c: 1\n  @d: 2",
            "a:\n  \n  c: 1\n  \n  @d: 2",
        ]);
        let found = ways(jinja, "d: 2");
        assert!(expected.is_subset(&found), "{found:?}");
    }

    #[test]
    fn some_places_are_not_written_or_have_too_many_ways() {
        let none = |text: &str, to: &str| ways_to(text, text.find(to).unwrap()).is_none();
        assert!(none("{{ define \"a\" }}b{{ end }}", "b{"));
        assert!(none("{% macro a() %}b{% endmacro %}", "b{"));
        assert!(none("a: {{ .b\n .c }}", ".c"));
        assert!(none(
            &format!("{{{{ if a }}}}{}{{{{ end }}}}b", "{{ else if c }}".repeat(9)),
            "b"
        ));
        assert!(!none("{{ if a }}b", "b"));
    }
}
