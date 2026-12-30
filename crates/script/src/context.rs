//! Stable Rust interface available to both native games and isolated scripts.
//! This file is also compiled directly by rustc. Keep it dependency-free.

/// Data for one fixed update of one node. Writes take effect together after
/// the script returns. Every node starts with its own zeroed state slots.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Context {
    /// Fixed step index, starting at one.
    pub tick: u32,
    /// Fixed step duration in seconds.
    pub dt: f32,
    /// Elapsed simulation time in seconds.
    pub time: f32,
    pub score: u32,
    pub hits: u32,
    pub collected: u32,
    pub total: u32,
    pub complete: bool,
    pub failed: bool,
    /// Horizontal and vertical world input.
    pub axis: [f32; 2],
    pub action: bool,
    pub jump: bool,
    /// Camera deltas in degrees.
    pub look: [f32; 2],
    pub grounded: bool,
    pub forward: [f32; 3],
    pub has_player: bool,
    /// World position, or zero when there is no player.
    pub player: [f32; 3],
    /// Planar distance to the player at the start of the tick.
    pub distance: f32,
    pub inside: bool,
    pub entered: bool,
    pub exited: bool,
    /// Signals visible at the beginning of the tick.
    pub channels: u32,
    /// Authored local position.
    pub origin: [f32; 3],
    /// Current local position. Write this field or call a movement method.
    pub position: [f32; 3],
    /// Linear color multiplier. Values are clamped to zero through one.
    pub tint: [f32; 3],
    /// Local XYZ Euler angles in radians to apply this tick.
    pub rotation_delta: [f32; 3],
    pub enable: u32,
    pub disable: u32,
    /// Set to request the node’s audio cue.
    pub ping: bool,
    /// Author-controlled numeric parameters. Read afresh each tick.
    pub params: [f32; 8],
    /// True on the first update of this instance. Hot reload preserves initialization.
    pub first: bool,
    /// Persistent per-node values. Slot indices carry across script-only reloads.
    pub state: [f32; 32],
}

impl Context {
    /// Set position relative to the authored pose.
    pub fn offset(&mut self, x: f32, y: f32, z: f32) {
        self.position = [self.origin[0] + x, self.origin[1] + y, self.origin[2] + z];
    }
    /// Add a local displacement to the current pose.
    pub fn move_by(&mut self, x: f32, y: f32, z: f32) {
        self.position[0] += x;
        self.position[1] += y;
        self.position[2] += z;
    }
    /// Queue an XYZ rotation in radians.
    pub fn turn(&mut self, x: f32, y: f32, z: f32) {
        self.rotation_delta[0] += x;
        self.rotation_delta[1] += y;
        self.rotation_delta[2] += z;
    }
    /// Test planar distance from this object to the player.
    pub fn near(&self, radius: f32) -> bool {
        self.has_player && self.distance <= radius
    }
    /// Read the signal snapshot. Channels are numbered 1 through 32.
    pub fn signal(&self, channel: u8) -> bool {
        self.channels & bit(channel) != 0
    }
    /// Queue a signal change. Scripts in this tick see the original snapshot.
    pub fn set_signal(&mut self, channel: u8, active: bool) {
        let mask = bit(channel);
        if active {
            self.enable |= mask;
        } else {
            self.disable |= mask;
        }
    }
    /// Request one ping from this node, even if called multiple times.
    pub fn ping(&mut self) {
        self.ping = true;
    }

    // Explicit little-endian words keep the ABI independent of Rust struct
    // layout, padding, host pointer width and validity of Rust bool values.
    #[doc(hidden)]
    pub fn to_words(self) -> [u32; WORDS] {
        let mut w = [0; WORDS];
        w[0] = self.tick;
        w[1] = self.dt.to_bits();
        w[2] = self.time.to_bits();
        w[3] = self.score;
        w[4] = self.hits;
        w[5] = self.collected;
        w[6] = self.total;
        w[7] = u32::from(self.complete);
        w[8] = u32::from(self.failed);
        w[9..11].copy_from_slice(&self.axis.map(f32::to_bits));
        w[11] = u32::from(self.action);
        w[12] = u32::from(self.jump);
        w[13..15].copy_from_slice(&self.look.map(f32::to_bits));
        w[15] = u32::from(self.grounded);
        w[16..19].copy_from_slice(&self.forward.map(f32::to_bits));
        w[19] = u32::from(self.has_player);
        w[20..23].copy_from_slice(&self.player.map(f32::to_bits));
        w[23] = self.distance.to_bits();
        w[24] = u32::from(self.inside);
        w[25] = u32::from(self.entered);
        w[26] = u32::from(self.exited);
        w[27] = self.channels;
        w[28..31].copy_from_slice(&self.origin.map(f32::to_bits));
        w[31..34].copy_from_slice(&self.position.map(f32::to_bits));
        w[34..37].copy_from_slice(&self.tint.map(f32::to_bits));
        w[37..40].copy_from_slice(&self.rotation_delta.map(f32::to_bits));
        w[40] = self.enable;
        w[41] = self.disable;
        w[42] = u32::from(self.ping);
        w[43..51].copy_from_slice(&self.params.map(f32::to_bits));
        w[51] = u32::from(self.first);
        w[52..84].copy_from_slice(&self.state.map(f32::to_bits));
        w
    }
    #[doc(hidden)]
    pub fn from_words(w: [u32; WORDS]) -> Self {
        Self {
            tick: w[0],
            dt: f32::from_bits(w[1]),
            time: f32::from_bits(w[2]),
            score: w[3],
            hits: w[4],
            collected: w[5],
            total: w[6],
            complete: w[7] != 0,
            failed: w[8] != 0,
            axis: core::array::from_fn(|i| f32::from_bits(w[9 + i])),
            action: w[11] != 0,
            jump: w[12] != 0,
            look: core::array::from_fn(|i| f32::from_bits(w[13 + i])),
            grounded: w[15] != 0,
            forward: core::array::from_fn(|i| f32::from_bits(w[16 + i])),
            has_player: w[19] != 0,
            player: core::array::from_fn(|i| f32::from_bits(w[20 + i])),
            distance: f32::from_bits(w[23]),
            inside: w[24] != 0,
            entered: w[25] != 0,
            exited: w[26] != 0,
            channels: w[27],
            origin: core::array::from_fn(|i| f32::from_bits(w[28 + i])),
            position: core::array::from_fn(|i| f32::from_bits(w[31 + i])),
            tint: core::array::from_fn(|i| f32::from_bits(w[34 + i])),
            rotation_delta: core::array::from_fn(|i| f32::from_bits(w[37 + i])),
            enable: w[40],
            disable: w[41],
            ping: w[42] != 0,
            params: core::array::from_fn(|i| f32::from_bits(w[43 + i])),
            first: w[51] != 0,
            state: core::array::from_fn(|i| f32::from_bits(w[52 + i])),
        }
    }
}

fn bit(channel: u8) -> u32 {
    assert!((1..=32).contains(&channel), "signal must be 1..=32");
    1u32 << (channel - 1)
}
#[doc(hidden)]
pub const WORDS: usize = 84;
