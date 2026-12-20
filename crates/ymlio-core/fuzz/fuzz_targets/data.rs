#![no_main]
//! Combined, split, shown and compared texts keep their data and their comments.
use libfuzzer_sys::fuzz_target;
use ymlio_core_fuzz::{JUDGES, held};

fuzz_target!(|input: &[u8]| held::data::data(JUDGES, input));
