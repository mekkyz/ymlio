#![no_main]
//! A changed word in a text over several lines changes only its line.
use confq_core_fuzz::{JUDGES, held};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| held::long_texts::long_texts(JUDGES, input));
