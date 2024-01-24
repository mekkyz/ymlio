//! The library of ymlio for the page in `playground/` and the extension in `editors/vscode/`. All answers are JSON.

mod answers;
mod broken;
mod colours;
pub mod editor;
mod edits;
#[cfg(target_family = "wasm")]
mod exchange;
mod json;
mod lines;
mod names;
mod units;

pub use answers::{Given, look, part, put_back};
pub use broken::repairs;
