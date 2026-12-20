//! The library of ymlio for the page in `playground/`.
//!
//! Every answer is a text in JSON, and every place in it counts the units of a text in JavaScript. On wasm32 three
//! functions without any unsafe block exchange the texts, see the module `exchange`.

mod answers;
mod broken;
mod colours;
#[cfg(target_family = "wasm")]
mod exchange;
mod json;
mod units;

pub use answers::{Given, colours, look, put_back};
pub use broken::repairs;
