#![no_main]
//! No crash while a repair is looked for, and every repair can be read, adds no words and has its places in the old text.
use libfuzzer_sys::fuzz_target;
use ymlio_core_fuzz::held;

fuzz_target!(|input: &[u8]| held::repairs::repairs(input));
