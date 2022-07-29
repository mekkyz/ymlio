//! Takes YAML apart and puts it together again without changing anything that was not touched.
//!
//! The text is never decoded and encoded again. [`parse`] gives a place to every byte, changes are cut out of the text
//! and put into it, and a proof compares the result with what it should be before anybody may write it.
//!
//! The library touches no file and prints nothing.
#![forbid(unsafe_code)]

mod anchors;
mod parser;
mod problem;
pub mod reader;
pub mod text;
mod tree;
mod value;

pub use anchors::Anchors;
pub use parser::{Options, Templates, parse, parse_with};
pub use problem::{Advice, Note, Problem, Result};
pub use text::{Place, Span};
pub use tree::{Comment, Document, Kind, Node, NodeId, Style, TagPrefix, Token, TokenKind, Tree, Visit, Walk};
