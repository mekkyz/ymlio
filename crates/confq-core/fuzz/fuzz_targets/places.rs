#![no_main]
//! No crash, no hang, and valid positions for every text.
use confq_core::{Options, Templates};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = confq_core::text::decode(data) else {
        return;
    };
    for is_strict in [false, true] {
        let templates = Templates::Never;
        confq_core_fuzz::held::places::check(
            text,
            Options {
                is_strict,
                templates,
                ..Options::default()
            },
        );
    }
});
