use super::OutputError;

// miniquad supplies the "env" object before instantiation.
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    fn kestrel_audio_open(rate: u32) -> i32;
    fn kestrel_audio_ready(id: i32) -> i32;
    fn kestrel_audio_write(id: i32, pcm: *const f32, frames: usize) -> i32;
    fn kestrel_audio_close(id: i32);
}

// SAFETY: version handshake uses the plugin's unique export name.
#[unsafe(no_mangle)]
pub extern "C" fn kestrel_audio_crate_version() -> u32 {
    1
}

pub(super) struct Backend(i32);

impl Backend {
    pub(super) fn open(rate: u32, _: usize) -> Result<Self, OutputError> {
        // SAFETY: only primitive integer arguments cross the plugin boundary.
        let id = unsafe { kestrel_audio_open(rate) };
        if id > 0 {
            Ok(Self(id))
        } else {
            Err(OutputError::WebUnavailable)
        }
    }

    pub(super) fn ready(&mut self) -> Result<bool, OutputError> {
        // SAFETY: this backend owns the context ID until drop.
        match unsafe { kestrel_audio_ready(self.0) } {
            1 => Ok(true),
            0 => Ok(false),
            _ => Err(OutputError::WebUnavailable),
        }
    }

    pub(super) fn write(&mut self, stereo: &[f32]) -> Result<(), OutputError> {
        // SAFETY: the plugin copies 2 * frames samples synchronously and
        // retains no reference to the slice or view of wasm memory.
        let result = unsafe { kestrel_audio_write(self.0, stereo.as_ptr(), stereo.len() / 2) };
        if result == 1 {
            Ok(())
        } else {
            Err(OutputError::WebUnavailable)
        }
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        // SAFETY: this is the sole owner and final use of this context ID.
        unsafe { kestrel_audio_close(self.0) };
    }
}
