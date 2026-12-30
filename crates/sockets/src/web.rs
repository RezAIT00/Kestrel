//! The host functions are provided by web.js in the Kestrel HTML packer.
use super::{Error, MAX_MESSAGE, State};

#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn kestrel_ws_open(ptr: *const u8, len: usize) -> u32;
    fn kestrel_ws_state(id: u32) -> u32;
    fn kestrel_ws_send(id: u32, ptr: *const u8, len: usize) -> i32;
    fn kestrel_ws_len(id: u32) -> i32;
    fn kestrel_ws_take(id: u32, ptr: *mut u8, len: usize) -> i32;
    fn kestrel_ws_close(id: u32);
}

/// Version expected by the miniquad platform bridge.
#[unsafe(no_mangle)]
pub extern "C" fn kestrel_sockets_crate_version() -> u32 {
    1
}

/// A binary WebSocket connection in the browser's current event loop.
#[derive(Debug)]
pub struct Socket {
    id: u32,
}
impl Socket {
    /// Connect to a ws:// or wss:// endpoint using the browser's networking stack.
    pub fn connect(endpoint: &str) -> Result<Self, Error> {
        super::validate(endpoint)?;
        // SAFETY: JavaScript copies this slice synchronously and never retains it.
        let id = unsafe { kestrel_ws_open(endpoint.as_ptr(), endpoint.len()) };
        if id == 0 {
            Err(Error::Unavailable)
        } else {
            Ok(Self { id })
        }
    }
    /// Read the connection state without blocking.
    pub fn state(&self) -> State {
        // SAFETY: the bridge accepts closed or missing numeric handles.
        match unsafe { kestrel_ws_state(self.id) } {
            0 => State::Connecting,
            1 => State::Open,
            2 => State::Closed,
            _ => State::Failed,
        }
    }
    /// Enqueue a complete binary message.
    pub fn try_send(&self, bytes: &[u8]) -> Result<(), Error> {
        if bytes.len() > MAX_MESSAGE {
            return Err(Error::TooLarge);
        }
        // SAFETY: WebSocket.send copies the complete slice before returning.
        match unsafe { kestrel_ws_send(self.id, bytes.as_ptr(), bytes.len()) } {
            1 => Ok(()),
            0 => Err(Error::Busy),
            _ => Err(Error::NotOpen),
        }
    }
    /// Receive one buffered message.
    pub fn try_recv(&mut self) -> Option<Vec<u8>> {
        // SAFETY: only an integer handle crosses the boundary.
        let n = unsafe { kestrel_ws_len(self.id) };
        if !(0..=MAX_MESSAGE as i32).contains(&n) {
            return None;
        }
        let mut bytes = vec![0; n as usize];
        // SAFETY: the bridge checks the exact length and writes to this
        // uniquely borrowed initialized allocation during this call.
        (unsafe { kestrel_ws_take(self.id, bytes.as_mut_ptr(), bytes.len()) } == 1).then_some(bytes)
    }
    /// Close and release the browser socket, clearing queued messages.
    pub fn close(&mut self) {
        if self.id != 0 {
            // SAFETY: the bridge removes the handle before dispatching close.
            unsafe {
                kestrel_ws_close(self.id);
            }
            self.id = 0;
        }
    }
}
impl Drop for Socket {
    fn drop(&mut self) {
        self.close();
    }
}
