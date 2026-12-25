#![no_main]
//! Split and put back gives the same bytes, and a changed part changes only its place.
use confq_core_fuzz::{JUDGES, held};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| held::circle::circle(JUDGES, input));
