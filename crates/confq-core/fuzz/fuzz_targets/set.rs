#![no_main]
//! Setting, adding and editing changes only one place.
use confq_core_fuzz::{JUDGES, held};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| held::changes::set(JUDGES, input));
