#![no_main]
//! Repairs are readable, add no words and have valid positions.
use libfuzzer_sys::fuzz_target;
use ymlio_core_fuzz::held;

fuzz_target!(|input: &[u8]| held::repairs::repairs(input));
