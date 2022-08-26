#![no_main]
//! No crash, no hang, every byte in exactly one token, and every place fits.
use libfuzzer_sys::fuzz_target;
use ymlio_core::{Options, Templates};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = ymlio_core::text::decode(data) else { return };
    for is_strict in [false, true] {
        let templates = Templates::Never;
        ymlio_core_fuzz::check(text, Options { is_strict, templates, ..Options::default() });
    }
});
