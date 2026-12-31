//! The WebAssembly build's exports, for OpenMTM2 `src/worker/script-host.js`. One script to a module instance: an instance
//! that traps is thrown away with its script and nothing else.

use crate::{Script, Stage};
use std::cell::RefCell;

thread_local! {
    static SCRIPT: RefCell<Option<Script>> = const { RefCell::new(None) };
    static ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

/// 0 when done; 1 with the message at `script_error`.
fn answer(done: Result<(), String>) -> i32 {
    match done {
        Ok(()) => 0,
        Err(message) => {
            ERROR.with(|e| *e.borrow_mut() = message);
            1
        }
    }
}

fn with_script(f: impl FnOnce(&mut Script) -> Result<(), String>) -> i32 {
    answer(SCRIPT.with(|s| s.borrow_mut().as_mut().map_or(Err("no script".into()), f)))
}

/// The text the caller wrote at `ptr`, from `script_alloc(len)`; its memory is given back.
unsafe fn take(ptr: *mut u8, len: usize) -> Result<String, String> {
    String::from_utf8(Vec::from_raw_parts(ptr, len, len)).map_err(|_| "the text is not UTF-8".into())
}

/// Room for `len` bytes of UTF-8, which `script_load`, `script_settings` or `script_vehicle` takes back.
#[no_mangle]
pub extern "C" fn script_alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

/// # Safety
/// `ptr` is from `script_alloc(len)` and is not used again.
#[no_mangle]
pub unsafe extern "C" fn script_load(ptr: *mut u8, len: usize, seed: u32) -> i32 {
    answer(take(ptr, len).and_then(|source| Script::new(&source, seed)).map(|made| SCRIPT.with(|s| *s.borrow_mut() = Some(made))))
}

/// # Safety
/// `ptr` is from `script_alloc(len)` and is not used again.
#[no_mangle]
pub unsafe extern "C" fn script_settings(ptr: *mut u8, len: usize) -> i32 {
    let text = take(ptr, len);
    with_script(|s| s.set_settings(&text?))
}

/// # Safety
/// `ptr` is from `script_alloc(len)` and is not used again.
#[no_mangle]
pub unsafe extern "C" fn script_vehicle(index: usize, ptr: *mut u8, len: usize) -> i32 {
    let text = take(ptr, len);
    with_script(|s| s.set_vehicle(index, &text?))
}

/// Where the block of numbers is (`crate::slot`), or null.
#[no_mangle]
pub extern "C" fn script_block() -> *mut f64 {
    SCRIPT.with(|s| s.borrow_mut().as_mut().map_or(std::ptr::null_mut(), |s| s.block().as_mut_ptr()))
}

/// Which functions it has: bit n for the stage numbered n (`crate::Stage`).
#[no_mangle]
pub extern "C" fn script_hooks() -> i32 {
    SCRIPT.with(|s| s.borrow().as_ref().map_or(0, |s| i32::from(s.hooks)))
}

#[no_mangle]
pub extern "C" fn script_call(stage: i32) -> i32 {
    with_script(|s| s.call(Stage::from_number(stage).ok_or("no such stage")?))
}

#[no_mangle]
pub extern "C" fn script_error() -> *const u8 {
    ERROR.with(|e| e.borrow().as_ptr())
}

#[no_mangle]
pub extern "C" fn script_error_len() -> usize {
    ERROR.with(|e| e.borrow().len())
}
