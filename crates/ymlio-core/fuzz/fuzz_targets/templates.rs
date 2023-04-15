#![no_main]
//! The checks of `places` for templates.
use libfuzzer_sys::fuzz_target;
use ymlio_core::{Options, Templates};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = ymlio_core::text::decode(data) else { return };
    for templates in [Templates::Always, Templates::IfNeeded] {
        ymlio_core_fuzz::held::places::check(text, Options { templates, ..Options::default() });
    }
});
