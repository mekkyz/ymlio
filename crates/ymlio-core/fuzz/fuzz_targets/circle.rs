#![no_main]
//! A split and the way back give the same bytes, and a changed part changes only its place.
use libfuzzer_sys::fuzz_target;
use ymlio_core_fuzz::{JUDGES, held};

fuzz_target!(|input: &[u8]| held::circle::circle(JUDGES, input));
