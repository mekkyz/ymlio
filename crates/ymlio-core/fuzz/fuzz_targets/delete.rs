#![no_main]
//! Deleting an entry removes its comments and nothing else.
use libfuzzer_sys::fuzz_target;
use ymlio_core_fuzz::{JUDGES, held};

fuzz_target!(|input: &[u8]| held::changes::delete(JUDGES, input));
