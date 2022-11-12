#![no_main]
//! No crash while a repair is looked for, and every repair can be read and has its places in the old text.
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = ymlio_core::text::decode(data) else { return };
    let repairs = ymlio_core::parse(text).repairs();
    assert!(repairs.len() <= 3);
    for repair in repairs {
        assert!(ymlio_core::parse(&repair.text).problems().is_empty(), "the repaired text is still broken");
        for cause in &repair.causes {
            let place = cause.place.expect("a cause needs its place");
            assert!(text.is_char_boundary(place.offset), "{cause} cuts a character");
            assert!(!cause.message.ends_with('.') && !cause.hint.is_empty());
        }
    }
});
