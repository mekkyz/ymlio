#![no_main]
//! Setting, adding and editing changes only one place.
use libfuzzer_sys::fuzz_target;
use ymlio_core_fuzz::{JUDGES, held};

fuzz_target!(|input: &[u8]| held::changes::set(JUDGES, input));
