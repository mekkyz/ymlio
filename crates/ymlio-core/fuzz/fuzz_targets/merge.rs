#![no_main]
//! A merge has exactly the changes of both sides, or there is none.
use libfuzzer_sys::fuzz_target;
use ymlio_core_fuzz::JUDGES;
use ymlio_core_fuzz::merging::{known_changes, merging};

fuzz_target!(|input: &[u8]| {
    merging(JUDGES, input);
    known_changes(JUDGES, input);
});
