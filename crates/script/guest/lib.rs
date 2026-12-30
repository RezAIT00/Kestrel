//! Rust guest entry points. Included by the standalone script compiler.
//! The VM owns the linear memory. No host pointers cross this boundary.
#![allow(dead_code)]
extern crate self as kestrel;
pub mod script;
#[forbid(unsafe_code)]
#[path="behavior.rs"]
mod behavior;

use core::cell::Cell;
use script::{Context, WORDS};
thread_local! {
    static FRAME: Cell<[u32;WORDS]> = const { Cell::new([0; WORDS]) };
}

#[unsafe(no_mangle)]
pub extern "C" fn kestrel_frame_v1() -> *mut [u32;WORDS] {
    FRAME.with(Cell::as_ptr)
}

#[unsafe(no_mangle)]
pub extern "C" fn kestrel_tick_v1() {
    FRAME.with(|words| {
        let mut ctx=Context::from_words(words.get());
        let ()=behavior::update(&mut ctx);
        words.set(ctx.to_words());
    });
}
