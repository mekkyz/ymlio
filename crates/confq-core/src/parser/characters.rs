//! Finds characters that YAML forbids or that programs read differently.

use super::{Finding, MOST_REMARKS};
use crate::reader::is_old_break;
use crate::tree::{Token, TokenKind};

/// Sorts all problems by position afterwards.
pub(super) fn check(text: &str, tokens: &[Token], problems: &mut Vec<Finding>, remarks: &mut Vec<Finding>) {
    const MOST_PROBLEMS: usize = 20;
    for at in unusual_bytes(text) {
        // nothing starts inside of a character
        let Some(character) = text.get(at..).and_then(|rest| rest.chars().next()) else {
            continue;
        };
        let is_never_allowed = match character {
            old if is_old_break(old) => {
                if remarks.len() < MOST_REMARKS {
                    remarks.push(old_break(at, old));
                }
                continue;
            }
            '\u{FEFF}' => false,
            '\0'..='\x1F' => true,
            '\x7F'..='\u{9F}' | '\u{FFFE}' | '\u{FFFF}' => false,
            _ => continue,
        };
        let token = tokens.get(tokens.partition_point(|token| token.span.end as usize <= at));
        let is_quoted = token.is_some_and(|token| matches!(token.kind, TokenKind::Single | TokenKind::Double));
        if is_quoted && !is_never_allowed {
            continue;
        }
        if character == '\u{FEFF}' {
            let is_harmless = |kind| {
                matches!(
                    kind,
                    TokenKind::ByteOrderMark | TokenKind::Comment | TokenKind::Template
                )
            };
            if token.is_none_or(|token| !is_harmless(token.kind)) {
                let message = "the mark U+FEFF is allowed only at the start of a document";
                let hint = "remove it, it often stays when files are joined";
                problems.push(Finding::new(at, "byte-order-mark", message, hint));
            }
            continue;
        }
        problems.push(Finding::new(
            at,
            "control-character",
            format!("the character U+{:04X} is not allowed in YAML", u32::from(character)),
            "remove it, or write it as an escape in double quotes",
        ));
        if problems.len() > MOST_PROBLEMS {
            break;
        }
    }
    problems.sort_by_key(|problem| problem.at);
    remarks.sort_by_key(|remark| remark.at);
}

/// The places of all bytes that are not ordinary ASCII text.
fn unusual_bytes(text: &str) -> impl Iterator<Item = usize> {
    // a processor compares many bytes at once if the loop does not stop at the first one
    const AT_ONCE: usize = 64;
    let is_unusual = |byte: u8| !matches!(byte, b' '..=b'~' | b'\n' | b'\t' | b'\r');
    let pieces = text.as_bytes().chunks(AT_ONCE).enumerate();
    let has_one = move |piece: &[u8]| piece.iter().fold(false, |found, byte| found | is_unusual(*byte));
    pieces
        .filter(move |(_, piece)| has_one(piece))
        .flat_map(move |(number, piece)| {
            let bytes = piece.iter().enumerate().filter(move |(_, byte)| is_unusual(**byte));
            bytes.map(move |(at, _)| number * AT_ONCE + at)
        })
}

fn old_break(at: usize, character: char) -> Finding {
    let escape = match character {
        '\u{85}' => "\\N",
        '\u{2028}' => "\\L",
        _ => "\\P",
    };
    let message = format!(
        "programs with YAML 1.1 start a new line at the character U+{:04X}, others do not",
        u32::from(character)
    );
    let hint = format!("remove it, or write it as {escape} in double quotes");
    Finding::new(at, "old-line-break", message, hint)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unusual_characters_are_found_at_every_place() {
        for character in [
            '\0', '\x1B', '\x7F', '\u{85}', '\u{2028}', '\u{FEFF}', '\u{FFFE}', 'é', '🎉',
        ] {
            for before in 0..200 {
                let text = format!("{}\t\r\n{character}~ {character}", "a".repeat(before));
                let expected: Vec<_> = text.match_indices(character).map(|(at, _)| at).collect();
                let starts = unusual_bytes(&text).filter(|at| text.is_char_boundary(*at));
                assert_eq!(starts.collect::<Vec<_>>(), expected, "{character:?} after {before}");
                let (mut problems, mut remarks) = (Vec::new(), Vec::new());
                check(&text, &[], &mut problems, &mut remarks);
                let found: Vec<_> = problems.iter().chain(&remarks).map(|finding| finding.at).collect();
                let is_allowed = ['é', '🎉'].contains(&character);
                assert_eq!(found, if is_allowed { Vec::new() } else { expected });
            }
        }
    }
}
