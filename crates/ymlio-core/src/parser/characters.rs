//! Characters that YAML does not allow.

use super::Finding;
use crate::tree::{Token, TokenKind};

/// Adds a problem for each character that is not allowed, and sorts all problems by their place.
pub(super) fn check(text: &str, tokens: &[Token], problems: &mut Vec<Finding>) {
    const MOST_PROBLEMS: usize = 20;
    for (at, character) in text.char_indices() {
        let is_never_allowed = match character {
            '\t' | '\n' | '\r' | ' '..='~' | '\u{85}' => continue,
            '\0'..='\x1F' => true,
            '\x7F'..='\u{9F}' | '\u{FFFE}' | '\u{FFFF}' => false,
            _ => continue,
        };
        let token = tokens.get(tokens.partition_point(|token| token.span.end as usize <= at));
        let is_quoted = token.is_some_and(|token| matches!(token.kind, TokenKind::Single | TokenKind::Double));
        if is_quoted && !is_never_allowed {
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
}
