#![no_main]
//! A deleted entry goes with its comments, and everything else stays.
use libfuzzer_sys::fuzz_target;
use ymlio_core_fuzz::{JUDGES, held};

fuzz_target!(|input: &[u8]| held::changes::delete(JUDGES, input));
