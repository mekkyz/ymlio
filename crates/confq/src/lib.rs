//! The parts of the program. The library for others is `confq-core`.
#![forbid(unsafe_code)]
#![allow(missing_docs, reason = "only the program and its tests use these parts")]

mod broken;
mod command_line;
mod commands;
mod conditions;
mod editor;
mod failure;
mod fence;
pub mod files;
pub mod history;
mod input;
mod language;
mod mcp;
mod merging;
mod output;
mod places;
mod preview;
mod search;
pub mod server;
mod spelling;
pub mod view;
mod writing;

pub use command_line::run;
