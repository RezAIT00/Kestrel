//! Device smoke test. The mixer has no voices, so every submitted sample is zero.
use kestrel_audio::{Mixer, Output, OutputError};

fn main() -> Result<(), OutputError> {
    let mut mixer = Mixer::default();
    let mut output = Output::open(mixer.sample_rate())?;
    let mut other_rate = Mixer::new(44100).unwrap();
    assert_eq!(output.pump(&mut other_rate), Err(OutputError::RateMismatch));
    output.pump(&mut mixer)?;
    // Exercise the already-queued path, then release all submitted blocks.
    output.pump(&mut mixer)?;
    Ok(())
}
