//! Reads and changes YAML, JSON and TOML and keeps every other byte of the text.
//!
//! ```
//! use confq_core::{Editor, File, PutBackOptions, SetOptions, SplitOptions, parse};
//!
//! let tree = parse("name: demo\nweb: # the page\n  port:   80\n").valid()?;
//! let plan = tree.plan_split(&SplitOptions::default())?;
//! assert_eq!(plan.files()[1].part.text, "# the page\nport:   80\n");
//!
//! let files = [File::yaml("name.yml", "demo\n"), File::yaml("web.yml", "# the page\nport:   443\n")];
//! let back = tree.put_back(&files, &PutBackOptions::default())?;
//! assert_eq!(back.changed.text, "name: demo\nweb: # the page\n  port:   443\n");
//!
//! let mut editor = Editor::new(&tree)?;
//! editor.set(0, &"web.port".parse()?, "8080", SetOptions::default())?;
//! assert_eq!(editor.finish()?.text, "name: demo\nweb: # the page\n  port:   8080\n");
//! # Ok::<(), confq_core::Problem>(())
//! ```
#![forbid(unsafe_code)]

mod address;
mod anchors;
mod change;
mod combine;
mod comment_words;
pub mod compare;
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
pub mod gitlab;
mod invisible;
pub mod json;
mod json_comments;
mod language;
mod layout;
mod lines;
pub mod lint;
pub mod markdown;
mod mentions;
mod merge;
mod move_entry;
mod names;
mod own_comments;
mod parser;
mod patch;
mod path;
mod plan;
pub mod preview;
mod problem;
pub mod program;
mod proof;
mod put;
mod put_back;
pub mod reader;
mod rename;
mod repair;
pub mod schema;
pub mod second_opinion;
mod sequence;
mod settings;
mod several;
mod sort;
mod split;
pub mod suggest;
mod tabs;
mod template;
pub mod text;
#[cfg(feature = "second-opinion")]
pub mod three_way;
mod to_json;
mod toml;
mod tree;
mod value;
pub mod why;
#[cfg(feature = "second-opinion")]
mod witness;
mod write;

pub use address::Address;
pub use anchors::{Anchors, Size};
pub use change::{Action, Change, Changed, Edit, apply};
pub use combine::{File, combine, combine_documents, extend};
pub use cut::Shown;
pub use delete::{delete_order, still_named};
pub use documents::DocumentTitle;
pub use double_keys::DoubleKey;
pub use editor::{Editor, ReadAs, SetOptions, is_text_with_lines};
pub use find::Found;
pub use language::{Language, other_languages};
pub use layout::shown_comment;
pub use names::{PartFormat, file_name, is_markdown_name, is_yaml_name, short_key};
pub use own_comments::OwnComment;
pub use parser::{Json, Options, Templates, parse, parse_as, parse_named, parse_only_json, parse_with};
pub use path::{Path, Position, Step};
pub use plan::{Mark, Part, Plan, PlannedFile};
pub use problem::{Advice, Note, Problem, Result};
pub use proof::{Proof, same_value};
pub use put_back::{PartAction, PartChange, PutBack, PutBackOptions};
pub use repair::{LARGEST_FOR_REPAIRS, Repair};
pub use settings::{Settings, is_env_example, parse_settings, with_list_names};
pub use several::Match;
pub use sort::SortOptions;
pub use split::{IMPORT_MARK, Import, RAW_MARK, SplitBy, SplitOptions};
pub use template::{first_ruby_action, is_go_action, is_helm_action, shown_action};
pub use text::{Place, Span};
pub use to_json::JsonWriter;
pub use toml::{
    Hcl, LostPackage, SamePackage, is_bare_toml_key, is_hcl_value, is_package_in_toml, is_toml_name, is_toml_value,
    with_double_quotes, with_same_sign,
};
pub use tree::{Comment, Document, Kind, Node, NodeId, Style, TagPrefix, Token, TokenKind, Tree, Visit, Walk};
