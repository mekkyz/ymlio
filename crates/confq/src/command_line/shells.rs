//! Puts completed words in quotes for bash and PowerShell, which would run a name such as `$(x)`. Other shells do it themselves.

use super::call::is_simple;
use clap_complete::engine::{CompletionCandidate, complete};
use clap_complete::env::{Elvish, EnvCompleter, Fish, Powershell, Shells, Zsh};
use confq_core::program::PROGRAM;
use std::ffi::OsString;
use std::io::{Result, Write};
use std::path::Path;

pub(super) const ALL: Shells = Shells(&[&Bash, &Elvish, &Fish, &QuotedPowershell, &Zsh]);

/// The command line up to the cursor.
fn line() -> &'static str {
    if PROGRAM.is_old() { "_YMLIO_LINE" } else { "_CONFQ_LINE" }
}

/// The last piece of it, which bash replaces.
fn piece() -> &'static str {
    if PROGRAM.is_old() {
        "_YMLIO_PIECE"
    } else {
        "_CONFQ_PIECE"
    }
}

struct Bash;

impl EnvCompleter for Bash {
    fn name(&self) -> &'static str {
        "bash"
    }

    fn is(&self, name: &str) -> bool {
        name == "bash"
    }

    fn write_registration(
        &self,
        variable: &str,
        name: &str,
        program: &str,
        completer: &str,
        script: &mut dyn Write,
    ) -> Result<()> {
        let (line, piece) = (line(), piece());
        writeln!(
            script,
            r#"_{name}() {{
    local candidate
    COMPREPLY=()
    while IFS= read -r candidate; do
        COMPREPLY+=("$candidate")
    done < <({line}="${{COMP_LINE:0:COMP_POINT}}" {piece}="$2" {variable}=bash {completer} -- "${{COMP_WORDS[@]}}")
    if [[ ${{#COMPREPLY[@]}} -eq 1 && ${{COMPREPLY[0]}} != */ ]]; then
        compopt +o nospace 2> /dev/null
    fi
}}
if [[ ${{BASH_VERSINFO[0]}} -gt 4 || ${{BASH_VERSINFO[0]}} -eq 4 && ${{BASH_VERSINFO[1]}} -ge 4 ]]; then
    complete -o nospace -o bashdefault -o nosort -F _{name} {program}
else
    complete -o nospace -o bashdefault -F _{name} {program}
fi"#
        )
    }

    fn write_complete(
        &self,
        command: &mut clap::Command,
        words: Vec<OsString>,
        folder: Option<&Path>,
        answer: &mut dyn Write,
    ) -> Result<()> {
        let last = words.len().saturating_sub(1);
        let typed = Typed::from_environment();
        for candidate in complete(command, words, last, folder)? {
            if let Some(piece) = value_of(&candidate).and_then(|value| typed.piece_for(&value)) {
                writeln!(answer, "{piece}")?;
            }
        }
        Ok(())
    }
}

/// The typed words. Those from bash are useless, because it also splits them at `:`, `=` and quotes.
pub(super) fn words_of_bash() -> Option<Vec<String>> {
    let line = std::env::var(line()).ok()?;
    Some(split(&line).into_iter().map(|word| word.value).collect())
}

struct QuotedPowershell;

impl EnvCompleter for QuotedPowershell {
    fn name(&self) -> &'static str {
        Powershell.name()
    }

    fn is(&self, name: &str) -> bool {
        Powershell.is(name)
    }

    fn write_registration(
        &self,
        variable: &str,
        _name: &str,
        program: &str,
        completer: &str,
        script: &mut dyn Write,
    ) -> Result<()> {
        // the typed words are only read, because running them would run a > or $( ) in the line
        writeln!(
            script,
            r#"Register-ArgumentCompleter -Native -CommandName {program} -ScriptBlock {{
    param($wordToComplete, $commandAst, $cursorPosition)
    $words = @(foreach ($element in $commandAst.CommandElements) {{
        $length = $cursorPosition - $element.Extent.StartOffset
        if ($length -le 0) {{
            break
        }} elseif ($length -lt $element.Extent.Text.Length) {{
            $element.Extent.Text.Substring(0, $length)
        }} elseif ($element -is [System.Management.Automation.Language.StringConstantExpressionAst]) {{
            $element.Value
        }} else {{
            $element.Extent.Text
        }}
    }})
    if ($wordToComplete -eq '') {{
        $words += ''
    }}
    $before = $env:{variable}
    $env:{variable} = 'powershell'
    try {{
        $answer = & {completer} -- $words
    }} finally {{
        $env:{variable} = $before
    }}
    foreach ($line in $answer) {{
        $value, $help = $line -split "`t", 2
        if (-not $help) {{
            $help = $value
        }}
        [System.Management.Automation.CompletionResult]::new($value, $value, 'ParameterValue', $help)
    }}
}}"#
        )
    }

    fn write_complete(
        &self,
        command: &mut clap::Command,
        words: Vec<OsString>,
        folder: Option<&Path>,
        answer: &mut dyn Write,
    ) -> Result<()> {
        let last = words.len().saturating_sub(1);
        for candidate in complete(command, words, last, folder)? {
            let help = candidate.get_help().map(ToString::to_string).unwrap_or_default();
            if let Some(value) = value_of(&candidate) {
                let help = help.lines().next().unwrap_or_default();
                let end = if help.is_empty() {
                    String::new()
                } else {
                    format!("\t{help}")
                };
                writeln!(answer, "{}{end}", for_powershell(&value))?;
            }
        }
        Ok(())
    }
}

/// `None` for a name with a control character, which nobody can type.
fn value_of(candidate: &CompletionCandidate) -> Option<String> {
    let value = candidate.get_value().to_str()?;
    (!value.contains(char::is_control)).then(|| value.to_string())
}

fn for_powershell(value: &str) -> String {
    let is_simple = |letter: char| letter.is_alphanumeric() || "._-/:\\".contains(letter);
    if value.chars().all(is_simple) {
        return value.into();
    }
    // PowerShell also reads the typographic quotes as quotes
    let double = |letter: char| {
        let is_quote = "'\u{2018}\u{2019}\u{201a}\u{201b}".contains(letter);
        std::iter::repeat_n(letter, if is_quote { 2 } else { 1 })
    };
    format!("'{}'", value.chars().flat_map(double).collect::<String>())
}

/// The quote that is still open at the end of a word.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Quote {
    #[default]
    None,
    Single,
    Double,
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
struct Word {
    raw: String,
    value: String,
    quote: Quote,
}

/// Divides a line into words as a shell does. The last one is at the cursor and can be empty.
fn split(line: &str) -> Vec<Word> {
    let mut words = vec![Word::default()];
    let mut is_escaped = false;
    for letter in line.chars() {
        if is_blank(letter) && !is_escaped && words.last().is_some_and(|word| word.quote == Quote::None) {
            if words.last().is_some_and(|word| !word.raw.is_empty()) {
                words.push(Word::default());
            }
            continue;
        }
        let Some(word) = words.last_mut() else { continue };
        word.raw.push(letter);
        if is_escaped {
            if word.quote == Quote::Double && !"\"\\$`".contains(letter) {
                word.value.push('\\');
            }
            word.value.push(letter);
            is_escaped = false;
            continue;
        }
        match (word.quote, letter) {
            (Quote::None | Quote::Double, '\\') => is_escaped = true,
            (Quote::None, '\'') => word.quote = Quote::Single,
            (Quote::None, '"') => word.quote = Quote::Double,
            (Quote::Single, '\'') | (Quote::Double, '"') => word.quote = Quote::None,
            _ => word.value.push(letter),
        }
    }
    words
}

fn is_blank(letter: char) -> bool {
    matches!(letter, ' ' | '\t' | '\n')
}

/// What is in front of the piece that bash replaces.
struct Typed {
    before: Word,
}

impl Typed {
    fn from_environment() -> Typed {
        let read = |name| std::env::var(name).unwrap_or_default();
        Typed::new(&read(line()), &read(piece()))
    }

    fn new(line: &str, piece: &str) -> Typed {
        let last = split(line).pop().unwrap_or_default();
        let before = last.raw.strip_suffix(piece).unwrap_or_default();
        Typed {
            before: split(before).pop().unwrap_or_default(),
        }
    }

    /// The text that bash has to insert so that the word becomes this value.
    fn piece_for(&self, value: &str) -> Option<String> {
        let rest = value.strip_prefix(self.before.value.as_str())?;
        let mut piece = String::new();
        for letter in rest.chars() {
            match self.before.quote {
                Quote::None if is_simple(letter) => piece.push(letter),
                Quote::None => piece.extend(['\\', letter]),
                Quote::Single if letter == '\'' => piece.push_str(r"'\''"),
                // ! calls the history, also in double quotes
                Quote::Double if letter == '!' => piece.push_str(r#""\!""#),
                Quote::Double if "\"\\$`".contains(letter) => piece.extend(['\\', letter]),
                Quote::Single | Quote::Double => piece.push(letter),
            }
        }
        // bash closes an open quote, but not if the text ends with one
        let quote = match self.before.quote {
            Quote::None => None,
            Quote::Single => Some('\''),
            Quote::Double => Some('"'),
        };
        piece.extend(quote.filter(|quote| piece.ends_with(*quote)));
        Some(piece)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bash_reads_a_completed_word_as_the_value() {
        for (line, piece, value, expected) in [
            ("confq lint a", "a", "a$(touch x).yml", r"a\$\(touch\ x\).yml"),
            ("confq lint ", "", "my file.yml", r"my\ file.yml"),
            (r"confq lint my\ f", r"my\ f", "my file.yml", r"my\ file.yml"),
            ("confq lint 'my f", "my f", "my file's.yml", r"my file'\''s.yml"),
            ("confq lint \"my f", "my f", "my file`.yml", r"my file\`.yml"),
            (
                "confq get a.yml hosts.\"ex",
                "ex",
                "hosts.\"example.com\"",
                r#"\"example.com\"""#,
            ),
            (
                "confq get a.yml 'hosts.\"ex",
                "ex",
                "hosts.\"example.com\"",
                "example.com\"",
            ),
            ("confq split a.yml --at=se", "se", "--at=services", "services"),
            ("confq get k:", "", "k:a", "a"),
            ("confq get \"a", "a", "a!b", r#"a"\!"b"#),
        ] {
            assert_eq!(
                Typed::new(line, piece).piece_for(value).as_deref(),
                Some(expected),
                "{line}"
            );
        }
        assert_eq!(Typed::new("confq get k:", "").piece_for("other"), None);
    }

    #[test]
    fn a_line_is_divided_like_in_a_shell() {
        for (line, expected) in [
            ("confq get  a", vec!["confq", "get", "a"]),
            ("confq get ", vec!["confq", "get", ""]),
            (
                r#"confq 'a b' c\ d "e \$ \x" f"#,
                vec!["confq", "a b", "c d", r"e $ \x", "f"],
            ),
            ("confq a.yml:14:3 --at=x", vec!["confq", "a.yml:14:3", "--at=x"]),
            ("confq \"open word", vec!["confq", "open word"]),
        ] {
            let values: Vec<String> = split(line).into_iter().map(|word| word.value).collect();
            assert_eq!(values, expected, "{line}");
        }
    }

    #[test]
    fn powershell_gets_quotes() {
        for (value, expected) in [
            ("services.web", "services.web"),
            ("$(x)", "'$(x)'"),
            ("it's", "'it''s'"),
            ("a\u{2019};x", "'a\u{2019}\u{2019};x'"),
            ("my file.yml", "'my file.yml'"),
        ] {
            assert_eq!(for_powershell(value), expected);
        }
    }
}
