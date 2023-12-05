//! The protocol: the page asks for memory, writes its texts into it, sends a request and reads the answer.

use crate::{Given, look, part, put_back, repairs};
use std::cell::RefCell;
use ymlio_core::text::decode;

#[derive(Default)]
struct Desk {
    texts: Vec<Vec<u8>>,
    answer: String,
}

thread_local! {
    static DESK: RefCell<Desk> = RefCell::default();
}

/// Allocates memory for the next text of a request.
#[unsafe(no_mangle)]
pub(crate) extern "C" fn room(length: usize) -> *mut u8 {
    DESK.with_borrow_mut(|desk| {
        let mut room = vec![0; length];
        let place = room.as_mut_ptr();
        desk.texts.push(room);
        place
    })
}

/// Runs request 0 [`look`], 1 [`part`], 2 [`put_back`] or 3 [`repairs`], and returns the length of the answer.
#[unsafe(no_mangle)]
pub(crate) extern "C" fn ask(question: u32) -> usize {
    DESK.with_borrow_mut(|desk| {
        let texts = std::mem::take(&mut desk.texts);
        // JavaScript only writes UTF-8
        let texts: Vec<&str> = texts.iter().map(|text| decode(text).unwrap_or_default()).collect();
        desk.answer = match (question, texts.as_slice()) {
            (0, [text, name, before, at @ ..]) => look(text, name, before, at.first().copied()),
            (1, [text, before]) => part(text, before),
            (2, [text, before, at, parts @ ..]) => {
                let parts = parts.as_chunks::<3>().0;
                let parts: Vec<Given> = parts
                    .iter()
                    .map(|[kind, name, text]| Given { kind, name, text })
                    .collect();
                put_back(text, before, at, &parts)
            }
            (3, [text]) => repairs(text),
            _ => "null".into(),
        };
        desk.answer.len()
    })
}

/// The address of the answer.
#[unsafe(no_mangle)]
pub(crate) extern "C" fn answer() -> *const u8 {
    DESK.with_borrow(|desk| desk.answer.as_ptr())
}
