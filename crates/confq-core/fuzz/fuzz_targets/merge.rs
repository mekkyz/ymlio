#![no_main]
//! A merge has exactly the changes of both sides, or there is none.
use confq_core_fuzz::JUDGES;
use confq_core_fuzz::merging::{known_changes, merging};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| {
    merging(JUDGES, input);
    known_changes(JUDGES, input);
});
