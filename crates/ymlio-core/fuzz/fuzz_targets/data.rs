#![no_main]
//! Combining, splitting, showing and comparing keeps data and comments.
use libfuzzer_sys::fuzz_target;
use ymlio_core_fuzz::{JUDGES, held};

fuzz_target!(|input: &[u8]| held::data::data(JUDGES, input));
