#![no_main]
//! Repairs are readable, add no words and have valid positions.
use confq_core_fuzz::held;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| held::repairs::repairs(input));
