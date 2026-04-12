#![no_main]
//! Deleting an entry removes its comments and nothing else.
use confq_core_fuzz::{JUDGES, held};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| held::changes::delete(JUDGES, input));
