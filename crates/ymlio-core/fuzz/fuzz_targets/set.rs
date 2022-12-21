#![no_main]
//! A new value, a new entry and an edited part change only their place.
use libfuzzer_sys::fuzz_target;
use ymlio_core_fuzz::{JUDGES, held};

fuzz_target!(|input: &[u8]| held::changes::set(JUDGES, input));
