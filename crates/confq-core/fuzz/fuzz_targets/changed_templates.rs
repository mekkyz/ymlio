#![no_main]
//! The actions of a template never change, whatever is changed around them.
use confq_core_fuzz::held;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|input: &[u8]| held::templates::templates(input));
