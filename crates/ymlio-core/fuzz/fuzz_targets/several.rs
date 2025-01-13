#![no_main]
//! `[*]` and `[**]` lead to the right places and to no others.
use libfuzzer_sys::fuzz_target;
use ymlio_core_fuzz::held;

fuzz_target!(|input: &[u8]| held::several::several(input));
