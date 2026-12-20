//! The number by which GitHub code scanning knows a line again after other lines have changed. It has to be the same one
//! that its own upload action works out (`primaryLocationLineHash`), otherwise old findings would come back as new ones.

use std::collections::HashMap;

/// So many characters from the start of a line count, without spaces and tabs.
const COUNTED: usize = 100;
const BASE: u64 = 37;
const END: u64 = 65_535;

/// The hash of every line, the first one for line 1.
pub(super) fn line_hashes(text: &str) -> Vec<String> {
    let mut characters = Vec::with_capacity(text.len() + 1);
    let mut starts = Vec::new();
    let mut is_start = true;
    let mut was_return = false;
    let units = text.encode_utf16().map(u64::from);
    for unit in units.chain([END]) {
        let is_second_half = was_return && unit == 0x0A;
        was_return = unit == 0x0D;
        if matches!(unit, 0x20 | 0x09) || is_second_half {
            continue;
        }
        if is_start {
            starts.push(characters.len());
        }
        let unit = if was_return { 0x0A } else { unit };
        is_start = unit == 0x0A;
        characters.push(unit);
    }
    let mut seen: HashMap<u64, usize> = HashMap::new();
    let hash = |start: usize| {
        let window = characters.iter().skip(start).copied();
        let window = window.chain(std::iter::repeat(0)).take(COUNTED);
        let hash = window.fold(0_u64, |hash, unit| hash.wrapping_mul(BASE).wrapping_add(unit));
        let count = seen.entry(hash).or_default();
        *count += 1;
        format!("{hash:x}:{count}")
    };
    starts.into_iter().map(hash).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The values come from the tests of the upload action.
    #[test]
    fn lines_have_the_hash_that_the_upload_action_gives_them() {
        let greeting = [
            "e9496ae3ebfced30:1",
            "fb7c023a8b9ccb3f:1",
            "ce8ba1a563dcdaca:1",
            "e20e36e16fcb0cc8:1",
            "b3edc88f2938467e:1",
            "c8e28b0b4002a3a0:1",
            "c129715d7a2bc9a3:1",
        ];
        for (text, expected) in [
            ("", &["c129715d7a2bc9a3:1"][..]),
            (
                " a\nb\n  \t\tc\n d",
                &[
                    "271789c17abda88f:1",
                    "54703d4cd895b18:1",
                    "180aee12dab6264:1",
                    "a23a3dc5e078b07b:1",
                ],
            ),
            (" hello; \t\nworld!!!\n\n\n  \t\tGreetings\n End\n", &greeting),
            (" hello; \t\nworld!!!\r\r\r  \t\tGreetings\r End\r", &greeting),
            (" hello; \t\nworld!!!\r\n\n\r  \t\tGreetings\r End\r\n", &greeting),
            (
                &"Lorem ipsum dolor sit amet.\n".repeat(10),
                &[
                    "a7f2ff13bc495cf2:1",
                    "a7f2ff13bc495cf2:2",
                    "a7f2ff13bc495cf2:3",
                    "a7f2ff13bc495cf2:4",
                    "a7f2ff13bc495cf2:5",
                    "a7f2ff13bc495cf2:6",
                    "a7f2ff1481e87703:1",
                    "a9cf91f7bbf1862b:1",
                    "55ec222b86bcae53:1",
                    "cc97dc7b1d7d8f7b:1",
                    "c129715d7a2bc9a3:1",
                ],
            ),
        ] {
            assert_eq!(line_hashes(text), expected, "{text:?}");
        }
    }
}
