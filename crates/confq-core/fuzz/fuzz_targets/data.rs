#![no_main]
//! Combining, splitting, showing and comparing keeps data and comments.
use confq_core_fuzz::{JUDGES, held};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| held::data::data(JUDGES, input));
