//! How the page and the library exchange texts: the page asks for room, writes into it, asks its question and reads the
//! answer. The memory belongs to this side all the time.

use crate::{Given, colours, look, put_back, repairs};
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

/// Makes room for the next text of a question and says where it is.
#[unsafe(no_mangle)]
pub(crate) extern "C" fn room(length: usize) -> *mut u8 {
    DESK.with_borrow_mut(|desk| {
        let mut room = vec![0; length];
        let place = room.as_mut_ptr();
        desk.texts.push(room);
        place
    })
}

/// Answers a question about the texts and says how long the answer is. The question is 0 for [`look`], 1 for [`colours`],
/// 2 for [`put_back`] and 3 for [`repairs`].
#[unsafe(no_mangle)]
pub(crate) extern "C" fn ask(question: u32) -> usize {
    DESK.with_borrow_mut(|desk| {
        let texts = std::mem::take(&mut desk.texts);
        // JavaScript writes nothing but UTF-8
        let texts: Vec<&str> = texts.iter().map(|text| decode(text).unwrap_or_default()).collect();
        desk.answer = match (question, texts.as_slice()) {
            (0, [text, name, at]) => look(text, name, at),
            (1, [text]) => colours(text),
            (2, [text, at, parts @ ..]) => {
                let parts = parts.as_chunks::<3>().0;
                let parts: Vec<Given> = parts
                    .iter()
                    .map(|[kind, name, text]| Given { kind, name, text })
                    .collect();
                put_back(text, at, &parts)
            }
            (3, [text]) => repairs(text),
            _ => "null".into(),
        };
        desk.answer.len()
    })
}

/// Where the answer is.
#[unsafe(no_mangle)]
pub(crate) extern "C" fn answer() -> *const u8 {
    DESK.with_borrow(|desk| desk.answer.as_ptr())
}
