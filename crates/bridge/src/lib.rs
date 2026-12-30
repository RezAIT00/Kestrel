//! Narrow host boundary. The page queues bounded UTF-8 JSON messages. No
//! pointers escape the synchronous imports, including when Wasm memory grows.
//!
//! A game can poll [receive] once per frame, handle each message, and use
//! [respond] to resolve a matching `Kestrel.request` promise. [send] emits
//! unsolicited events to `Kestrel.listen`. Native builds have no browser.
#![deny(unsafe_op_in_unsafe_fn)]
use serde_json::{Value, json};

#[cfg(target_arch = "wasm32")]
mod web {
    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        pub fn kestrel_next() -> u32;
        pub fn kestrel_read(ptr: *mut u8, len: u32) -> u32;
        pub fn kestrel_emit(ptr: *const u8, len: u32);
        pub fn kestrel_is_editor() -> u32;
    }
}

/// Whether the current HTML host has an editor attached.
pub fn editor() -> bool {
    #[cfg(target_arch = "wasm32")]
    // SAFETY: no pointer arguments. Host returns a boolean flag.
    unsafe {
        web::kestrel_is_editor() != 0
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        false
    }
}

/// Consume at most one queued JSON command. The browser caps messages at 16 MiB.
pub fn receive() -> Option<Result<Value, String>> {
    #[cfg(target_arch = "wasm32")]
    {
        // SAFETY: host is synchronous. It checks buffer length before writing
        // one message, and never stores a reference to the destination.
        let n = unsafe { web::kestrel_next() };
        if n == 0 || n > 16 * 1024 * 1024 {
            return None;
        }
        let mut bytes = vec![0u8; n as usize];
        if unsafe { web::kestrel_read(bytes.as_mut_ptr(), n) } != n {
            return None;
        }
        Some(serde_json::from_slice(&bytes).map_err(|e| e.to_string()))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        None
    }
}

/// Publish an event to browser listeners.
pub fn send(_value: Value) {
    #[cfg(target_arch = "wasm32")]
    if let Ok(data) = serde_json::to_vec(&_value) {
        // SAFETY: the page copies the UTF-8 bytes before returning.
        unsafe {
            web::kestrel_emit(data.as_ptr(), data.len() as u32);
        }
    }
}

/// Ask the web host for text input with a native mobile keyboard. The next
/// matching `text_result` message contains `id` and `value` (null if cancelled).
/// Only one such dialog can be active. This function is a no-op on native.
pub fn request_text(id: &str, label: &str, initial: &str, submit: &str) {
    send(json!({"type":"text_request","id":id,"label":label,"initial":initial,"submit":submit}));
}

/// Resolve a browser request. Fire-and-forget messages have no request token.
pub fn respond(message: &Value, result: Result<Value, &str>) {
    let Some(request) = message.get("request").and_then(Value::as_str) else {
        return;
    };
    if request.len() > 256 {
        return;
    }
    match result {
        Ok(value) => send(json!({"type":"result","request":request,"value":value})),
        Err(message) => send(json!({"type":"rejected","request":request,"message":message})),
    }
}
