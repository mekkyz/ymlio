//! Characters that YAML does not allow, or that not all programs read in the same way.

use super::{Finding, MOST_REMARKS};
use crate::reader::is_old_break;
use crate::tree::{Token, TokenKind};

/// Adds a problem for each character that is not allowed, and sorts all problems by their place.
pub(super) fn check(text: &str, tokens: &[Token], problems: &mut Vec<Finding>, remarks: &mut Vec<Finding>) {
    const MOST_PROBLEMS: usize = 20;
    for (at, character) in text.char_indices() {
        let is_never_allowed = match character {
            '\t' | '\n' | '\r' | ' '..='~' => continue,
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
