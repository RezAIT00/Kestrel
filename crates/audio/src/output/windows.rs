use super::{BLOCKS, OutputError};
use std::ptr;
use winapi::{
    shared::mmreg::{WAVE_FORMAT_PCM, WAVEFORMATEX},
    um::{
        mmeapi::{
            waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader,
            waveOutWrite,
        },
        mmsystem::{CALLBACK_NULL, HWAVEOUT, WAVE_MAPPER, WAVEHDR, WAVERR_STILLPLAYING},
    },
};

const HEADER_SIZE: u32 = size_of::<WAVEHDR>() as u32;

fn check(operation: &'static str, result: u32) -> Result<(), OutputError> {
    match result {
        0 => Ok(()),
        code => Err(OutputError::Windows(operation, code)),
    }
}

struct Block {
    header: WAVEHDR,
    samples: Box<[i16]>,
}

// WinMM retains and updates the header asynchronously. Keep its allocation at
// a stable address and form no Rust references to the block while prepared.
struct Slot {
    block: *mut Block,
    prepared: bool,
}

impl Slot {
    fn new(samples: usize) -> Self {
        let block = Box::new(Block {
            // SAFETY: WAVEHDR contains only integers and nullable raw pointers.
            header: unsafe { std::mem::zeroed() },
            samples: vec![0; samples].into_boxed_slice(),
        });
        Self {
            block: Box::into_raw(block),
            prepared: false,
        }
    }

    fn header(&self) -> *mut WAVEHDR {
        // SAFETY: the block is owned by this slot until drop. No aliasing reference.
        unsafe { &raw mut (*self.block).header }
    }

    fn reclaim(&mut self, device: HWAVEOUT) -> Result<bool, OutputError> {
        if self.prepared {
            // SAFETY: this header was prepared on this device. Unprepare is
            // also the completion check, avoiding a data race on dwFlags.
            let result = unsafe { waveOutUnprepareHeader(device, self.header(), HEADER_SIZE) };
            if result == WAVERR_STILLPLAYING {
                return Ok(false);
            }
            check("waveOutUnprepareHeader", result)?;
            self.prepared = false;
        }
        Ok(true)
    }

    fn submit(&mut self, device: HWAVEOUT, stereo: &[f32]) -> Result<(), OutputError> {
        assert!(!self.prepared);
        // SAFETY: successful reclaim or first use grants exclusive access.
        let block = unsafe { &mut *self.block };
        assert_eq!(block.samples.len(), stereo.len());
        for (sample, &input) in block.samples.iter_mut().zip(stereo) {
            *sample = (input * 32768.0).round() as i16;
        }
        block.header.lpData = block.samples.as_mut_ptr().cast();
        block.header.dwBufferLength = std::mem::size_of_val(&*block.samples) as u32;
        block.header.dwFlags = 0;
        block.header.dwLoops = 0;
        // SAFETY: header and PCM are valid through the next successful
        // unprepare, and no application callback is registered.
        unsafe {
            check(
                "waveOutPrepareHeader",
                waveOutPrepareHeader(device, self.header(), HEADER_SIZE),
            )?;
            self.prepared = true;
            check(
                "waveOutWrite",
                waveOutWrite(device, self.header(), HEADER_SIZE),
            )
        }
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        // If reset and unprepare both failed, prefer leaking this tiny block
        // to freeing memory a malfunctioning driver could still be using.
        if !self.prepared {
            // SAFETY: reclaim released all driver access. This is the sole
            // conversion back from Box::into_raw.
            unsafe { drop(Box::from_raw(self.block)) };
        }
    }
}

pub(super) struct Backend {
    device: HWAVEOUT,
    slots: [Slot; BLOCKS],
    next: usize,
}

impl Backend {
    pub(super) fn open(rate: u32, samples: usize) -> Result<Self, OutputError> {
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM,
            nChannels: 2,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * 4,
            nBlockAlign: 4,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let mut device = ptr::null_mut();
        // SAFETY: parameters live throughout the call. CALLBACK_NULL requires
        // no function or user pointer. On success this backend owns the handle.
        unsafe {
            check(
                "waveOutOpen",
                waveOutOpen(&mut device, WAVE_MAPPER, &format, 0, 0, CALLBACK_NULL),
            )?;
        }
        Ok(Self {
            device,
            slots: std::array::from_fn(|_| Slot::new(samples)),
            next: 0,
        })
    }

    pub(super) fn ready(&mut self) -> Result<bool, OutputError> {
        self.slots[self.next].reclaim(self.device)
    }

    pub(super) fn write(&mut self, stereo: &[f32]) -> Result<(), OutputError> {
        self.slots[self.next].submit(self.device, stereo)?;
        self.next = (self.next + 1) % BLOCKS;
        Ok(())
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        // SAFETY: final owner of the open handle. Reset returns queued blocks,
        // then unprepare releases driver access before the allocations drop.
        unsafe { waveOutReset(self.device) };
        for slot in &mut self.slots {
            let _ = slot.reclaim(self.device);
        }
        unsafe { waveOutClose(self.device) };
    }
}
