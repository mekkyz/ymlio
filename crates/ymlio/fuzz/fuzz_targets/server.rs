#![cfg_attr(fuzzing, no_main)]
//! Any texts that an editor sends: every finding lies in its text, and every offer can be applied and helps.

#[cfg(fuzzing)]
libfuzzer_sys::fuzz_target!(|input: &[u8]| ymlio::server::play(input));

/// The server can only be played in a build for `cargo fuzz`, a usual build only shows that everything fits.
#[cfg(not(fuzzing))]
fn main() {}
