//! The protocol: the page asks for memory, writes its texts into it, sends a request and reads the answer.

use crate::{Given, editor, look, part, put_back, repairs};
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

/// Runs a request and returns the length of the answer: 0 [`look`], 1 [`part`], 2 [`put_back`] and 3 [`repairs`] for the page, 10 to 16 for
/// an [`editor`].
#[unsafe(no_mangle)]
pub(crate) extern "C" fn ask(question: u32) -> usize {
    DESK.with_borrow_mut(|desk| {
        let texts = std::mem::take(&mut desk.texts);
        // JavaScript only writes UTF-8
        let texts: Vec<&str> = texts.iter().map(|text| decode(text).unwrap_or_default()).collect();
        desk.answer = match (question, texts.as_slice()) {
            (0, [text, name, before, at @ ..]) => look(text, name, before, at.first().copied()),
            (1, [text, before]) => part(text, before),
            (2, [text, before, at, parts @ ..]) => put_back(text, before, at, &given(parts)),
            (3, [text]) => repairs(text),
            (10, [text, ignored]) => editor::check(text, ignored),
            (11, [text, rule, start]) => editor::fixes(text, rule, start),
            (12, [text]) => editor::repairs(text),
            (13, [text]) => editor::places(text),
            (14, [text, at]) => editor::split(text, at),
            (15, [text, at, missing, parts @ ..]) => editor::put_back(text, at, *missing == "delete", &given(parts)),
            (16, [text]) => editor::object_name(text),
            _ => "null".into(),
        };
        desk.answer.len()
    })
}

fn given<'g>(texts: &[&'g str]) -> Vec<Given<'g>> {
    let parts = texts.as_chunks::<3>().0.iter();
    parts.map(|[kind, name, text]| Given { kind, name, text }).collect()
}

/// The address of the answer.
#[unsafe(no_mangle)]
pub(crate) extern "C" fn answer() -> *const u8 {
    DESK.with_borrow(|desk| desk.answer.as_ptr())
}
