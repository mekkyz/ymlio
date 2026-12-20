#![no_main]
//! The code of a template stays as it is, whatever is changed around it.
use libfuzzer_sys::fuzz_target;
use ymlio_core_fuzz::held;

fuzz_target!(|input: &[u8]| held::templates::templates(input));
