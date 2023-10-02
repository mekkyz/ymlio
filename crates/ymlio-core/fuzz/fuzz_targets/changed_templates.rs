#![no_main]
//! The actions of a template never change, whatever is changed around them.
use libfuzzer_sys::fuzz_target;
use ymlio_core_fuzz::held;

fuzz_target!(|input: &[u8]| held::templates::templates(input));
