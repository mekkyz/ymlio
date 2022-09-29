//! Takes YAML apart and puts it together again without changing anything that was not touched.
//!
//! The text is never decoded and encoded again. [`parse`] gives a place to every byte, changes are cut out of the text
//! and put into it, and a [`Proof`] compares the result with what it should be before anybody may write it.
//!
//! The library touches no file and prints nothing.
#![forbid(unsafe_code)]

mod anchors;
mod change;
mod combine;
mod cut;
mod delete;
mod documents;
mod double_keys;
mod edit_text;
mod editor;
mod entries;
mod expected;
mod find;
mod fold;
mod lines;
mod merge;
mod names;
mod parser;
mod patch;
mod path;
mod plan;
mod problem;
mod proof;
mod put;
mod put_back;
pub mod reader;
pub mod second_opinion;
mod split;
mod template;
pub mod text;
mod tree;
mod value;
mod write;

pub use anchors::{Anchors, Size};
pub use change::{Action, Change, Changed, Edit, apply};
pub use combine::{File, combine, combine_documents, extend};
pub use cut::Shown;
pub use delete::delete_order;
pub use documents::DocumentTitle;
pub use double_keys::DoubleKey;
pub use editor::{Editor, ReadAs, SetOptions};
pub use find::Found;
pub use names::{compare_names, file_name, is_yaml_name, key_for, short_key};
pub use parser::{Options, Templates, parse, parse_with};
pub use path::{Path, Position, Step};
pub use plan::{Mark, Part, Plan, PlannedFile};
pub use problem::{Advice, Note, Problem, Result};
pub use proof::{Proof, same_value};
pub use put_back::{PartAction, PartChange, PutBack, PutBackOptions};
pub use split::{IMPORT_MARK, Import, RAW_MARK, SplitBy, SplitOptions};
pub use text::{Place, Span};
pub use tree::{Comment, Document, Kind, Node, NodeId, Style, TagPrefix, Token, TokenKind, Tree, Visit, Walk};
