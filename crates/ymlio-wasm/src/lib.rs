//! The library of ymlio for the page in `playground/`. All answers are JSON.

mod answers;
mod broken;
mod colours;
#[cfg(target_family = "wasm")]
mod exchange;
mod json;
mod lines;
mod names;
mod units;

pub use answers::{Given, look, part, put_back};
pub use broken::repairs;
