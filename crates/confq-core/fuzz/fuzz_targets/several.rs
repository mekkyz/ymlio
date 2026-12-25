#![no_main]
//! `[*]` and `[**]` lead to the right places and to no others.
use confq_core_fuzz::held;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| held::several::several(input));
