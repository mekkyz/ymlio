//! What the program is made of. This is no library for others, use `ymlio-core` for that.
#![forbid(unsafe_code)]

pub mod broken;
mod command_line;
mod commands;
mod editor;
mod failure;
pub mod files;
pub mod history;
mod input;
mod output;
mod places;
mod preview;
mod search;
pub mod view;
mod writing;

pub use command_line::run;
