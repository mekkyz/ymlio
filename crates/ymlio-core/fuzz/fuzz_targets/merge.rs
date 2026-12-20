#![no_main]
//! A merge is the base with the changes of both sides, or a conflict.
use libfuzzer_sys::fuzz_target;
use ymlio_core_fuzz::{JUDGES, held};

fuzz_target!(|input: &[u8]| held::merging::merging(JUDGES, input));
