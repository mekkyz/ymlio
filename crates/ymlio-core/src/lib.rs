//! Takes YAML apart and puts it together again without changing anything that was not touched.
//!
//! The text is never decoded and encoded again. [`parse`] gives a place to every byte, changes are cut out of the text
//! and put into it, and a [`Proof`] compares the result with what it should be before anybody may write it.
//!
//! The library touches no file and prints nothing.
#![forbid(unsafe_code)]

mod anchors;
mod change;
pub mod compare;
mod find;
mod invisible;
pub mod json;
pub mod lines;
pub mod lint;
mod parser;
mod path;
mod plan;
mod problem;
mod proof;
pub mod reader;
pub mod second_opinion;
mod sequence;
pub mod suggest;
pub mod text;
mod tree;
mod value;
pub mod why;

pub use anchors::Anchors;
pub use change::{Action, Change, Changed, Edit, apply};
pub use find::Found;
pub use parser::{Options, Templates, parse, parse_with};
pub use path::{Path, Position, Step};
pub use plan::{Part, Plan, PlannedFile};
pub use problem::{Advice, Note, Problem, Result};
pub use proof::{Proof, same_value};
pub use text::{Place, Span};
pub use tree::{Comment, Document, Kind, Node, NodeId, Style, TagPrefix, Token, TokenKind, Tree, Visit, Walk};
