//! Arpeggiator: walks the held keys in step with the clock. Pure note-sequence
//! functions first; the stateful `Arpeggiator` builds on them.

use crate::clock::{Clock, FAR, StepGrid, StepTracker};
use crate::rng::NumpyRng;
use crate::sequencer::{NONE, NoteSink, snap_division};

/// Most distinct keys the arpeggiator tracks; extra keys are ignored.
pub const MAX_KEYS: usize = 16;
/// Keys x 4 octaves.
pub const EXPANDED_MAX: usize = MAX_KEYS * 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArpMode {
    Up,
    Down,
    UpDown,
    Random,
    AsPlayed,
}

impl ArpMode {
    pub const ALL: [ArpMode; 5] = [
        ArpMode::Up,
        ArpMode::Down,
        ArpMode::UpDown,
        ArpMode::Random,
        ArpMode::AsPlayed,
    ];

    pub fn index(self) -> u8 {
        self as u8
    }

    /// Out of range saturates to the last mode.
    pub fn from_index(i: u8) -> ArpMode {
        Self::ALL[usize::from(i).min(Self::ALL.len() - 1)]
    }
}

/// Notes the arpeggio walks: `base` stacked over `octaves` (clamped 1..=4), notes above
/// 127 dropped. Every mode but `AsPlayed` is sorted ascending without duplicates.
/// Returns the length written to `out`.
pub fn expand(base: &[u8], mode: ArpMode, octaves: u8, out: &mut [u8; EXPANDED_MAX]) -> usize {
    let mut n = 0;
    for oct in 0..octaves.clamp(1, 4) {
        for &b in base.iter().take(MAX_KEYS) {
            let note = u16::from(b) + 12 * u16::from(oct);
            if note <= 127 {
                out[n] = note as u8;
                n += 1;
            }
        }
    }
    if mode != ArpMode::AsPlayed {
        out[..n].sort_unstable();
        let mut w = 0;
        for r in 0..n {
            if w == 0 || out[r] != out[w - 1] {
                out[w] = out[r];
                w += 1;
            }
        }
        n = w;
    }
    n
}

/// Index into the expanded list for arpeggio step `i`; `rnd` feeds `Random`.
pub fn pick(mode: ArpMode, len: usize, i: u64, rnd: u64) -> usize {
    if len == 0 {
        return 0;
    }
    let l = len as u64;
    (match mode {
        ArpMode::Up | ArpMode::AsPlayed => i % l,
        ArpMode::Down => l - 1 - i % l,
        ArpMode::UpDown if len == 1 => 0,
        ArpMode::UpDown => {
            let p = i % (2 * l - 2);
            if p < l { p } else { 2 * l - 2 - p }
        }
        ArpMode::Random => rnd % l,
    }) as usize
}

/// `clock_id` of the fallback clock, so the tracker sees a source switch.
const FREE_ID: u64 = u64::MAX;

/// One arpeggiator setting, as `Command::Arp` carries it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ArpSetting {
    Enabled(bool),
    Mode(ArpMode),
    Octaves(u8),
    Division(f64),
    Gate(f64),
    Latch(bool),
}

/// Plays the held keys one note per clock step. It never owns the clock: both the
/// clock and the sink are passed on every call, like `StepSequencer`.
pub struct Arpeggiator {
    pub enabled: bool,
    pub mode: ArpMode,
    pub latch: bool,
    octaves: u8,
    gate: f64,
    grid: StepGrid,
    tracker: StepTracker,
    /// Keys physically down.
    down: u128,
    /// Keys being arpeggiated (with latch, may include released ones).
    set: u128,
    /// Press order of the notes in `set`.
    order: [u8; MAX_KEYS],
    n_order: usize,
    vel: [u8; 128],
    idx: u64,
    /// Note sounding now (`NONE` = none).
    cur: u8,
    /// Frames until `cur` is released (`FAR` when nothing sounds).
    left: i64,
    sr: f64,
    rng: NumpyRng,
    /// The transport was running at the last poll (a STOP edge silences a latched arp).
    was_running: bool,
    /// Own clock for when the transport is stopped: runs while keys are held.
    free: Clock,
}

impl Arpeggiator {
    pub fn new(sample_rate: f64) -> Arpeggiator {
        Arpeggiator {
            enabled: false,
            mode: ArpMode::Up,
            latch: false,
            octaves: 1,
            gate: 0.5,
            grid: StepGrid::new(0.25, 1, 0.0),
            tracker: StepTracker::new(),
            down: 0,
            set: 0,
            order: [0; MAX_KEYS],
            n_order: 0,
            vel: [100; 128],
            idx: 0,
            cur: NONE,
            left: FAR,
            sr: sample_rate,
            rng: NumpyRng::new(0xA4B),
            was_running: false,
            free: Clock::new(sample_rate),
        }
    }

    pub fn octaves(&self) -> u8 {
        self.octaves
    }

    pub fn set_octaves(&mut self, n: u8) {
        self.octaves = n.clamp(1, 4);
    }

    pub fn gate(&self) -> f64 {
        self.gate
    }

    /// Clamp to [0.05, 1.0]; non-finite -> 0.5 (as the sequencer).
    pub fn set_gate(&mut self, v: f64) {
        self.gate = if v.is_finite() {
            v.clamp(0.05, 1.0)
        } else {
            0.5
        };
    }

    pub fn division(&self) -> f64 {
        self.grid.division
    }

    /// Snapped to the allowed divisions; non-finite is ignored.
    pub fn set_division(&mut self, d: f64) {
        if d.is_finite() {
            let snapped = snap_division(d);
            if snapped != self.grid.division {
                // Step numbers count in the old grid: a coarser one would sit below
                // `last` and stay silent for minutes. Wait for the next new boundary.
                self.tracker = StepTracker::new();
            }
            self.grid.division = snapped;
        }
    }

    pub fn key_down(&mut self, note: i64, vel: i64) {
        if !(0..128).contains(&note) {
            return;
        }
        let n = note as usize;
        let bit = 1u128 << n;
        if self.latch && self.down == 0 {
            // A new chord replaces the latched one.
            self.set = 0;
            self.n_order = 0;
        }
        if self.set & bit == 0 && self.n_order >= MAX_KEYS {
            return;
        }
        self.vel[n] = vel.clamp(1, 127) as u8;
        self.down |= bit;
        if self.set & bit == 0 {
            if self.set == 0 {
                self.idx = 0;
            }
            self.set |= bit;
            self.order[self.n_order] = n as u8;
            self.n_order += 1;
        }
    }

    pub fn key_up(&mut self, note: i64, sink: &mut impl NoteSink) {
        if !(0..128).contains(&note) {
            return;
        }
        let bit = 1u128 << note;
        self.down &= !bit;
        if !self.latch {
            self.keep_only(self.down);
            if self.set == 0 {
                self.stop(sink);
            }
        }
    }

    /// Turning latch off collapses the set to the keys still physically down.
    pub fn set_latch_on(&mut self, on: bool, sink: &mut impl NoteSink) {
        self.latch = on;
        if !on {
            self.keep_only(self.down);
            if self.set == 0 {
                self.stop(sink);
            }
        }
    }

    fn keep_only(&mut self, mask: u128) {
        self.set &= mask;
        let mut w = 0;
        for r in 0..self.n_order {
            if mask >> self.order[r] & 1 == 1 {
                self.order[w] = self.order[r];
                w += 1;
            }
        }
        self.n_order = w;
    }

    fn stop(&mut self, sink: &mut impl NoteSink) {
        if self.cur != NONE {
            sink.note_off(i64::from(self.cur));
            self.cur = NONE;
        }
        self.left = FAR;
    }

    /// Silence the sounding note and forget every key (panic, disable, close).
    pub fn release(&mut self, sink: &mut impl NoteSink) {
        self.stop(sink);
        self.down = 0;
        self.set = 0;
        self.n_order = 0;
        self.idx = 0;
    }

    pub fn poll(&mut self, clock: &Clock, clock_id: u64, sink: &mut impl NoteSink) {
        if !self.enabled {
            self.release(sink);
            return;
        }
        let stopped_now = self.was_running && !clock.running;
        self.was_running = clock.running;
        if stopped_now && self.down == 0 {
            // STOP with nothing physically held (latched chord): silence, as the sequencer.
            self.release(sink);
            return;
        }
        if clock.running {
            self.free.stop();
            if self.tracker.poll(&self.grid, clock, clock_id).is_some() {
                self.on_step(clock, sink);
            }
            return;
        }
        // Transport stopped: arpeggiate on the fallback clock, at the synth's tempo.
        self.free.bpm = clock.bpm;
        if self.set != 0 {
            self.free.start();
        } else {
            self.free.stop();
        }
        if self.tracker.poll(&self.grid, &self.free, FREE_ID).is_some() {
            let free = self.free.clone();
            self.on_step(&free, sink);
        }
    }

    fn on_step(&mut self, clock: &Clock, sink: &mut impl NoteSink) {
        self.stop(sink);
        let mut base = [0u8; MAX_KEYS];
        let n = if self.mode == ArpMode::AsPlayed {
            base[..self.n_order].copy_from_slice(&self.order[..self.n_order]);
            self.n_order
        } else {
            let (mut m, mut bits) = (0, self.set);
            while bits != 0 {
                base[m] = bits.trailing_zeros() as u8;
                bits &= bits - 1;
                m += 1;
            }
            m
        };
        let mut notes = [0u8; EXPANDED_MAX];
        let len = expand(&base[..n], self.mode, self.octaves, &mut notes);
        if len == 0 {
            return;
        }
        let note = notes[pick(self.mode, len, self.idx, self.rng.next_u64())];
        self.idx += 1;
        // The octave copies keep the velocity of the key that was pressed.
        let key = (0..self.octaves)
            .find_map(|k| {
                base[..n]
                    .iter()
                    .find(|&&b| u16::from(b) + 12 * u16::from(k) == u16::from(note))
            })
            .map_or(note, |&b| b);
        sink.note_on(
            i64::from(note),
            f64::from(self.vel[usize::from(key % 128)]) / 127.0,
        );
        self.cur = note;
        let frames = self.gate * self.grid.step_beats(0) * 60.0 * self.sr / clock.bpm;
        self.left = (frames as i64).max(1);
    }

    pub fn frames_to_event(&self, clock: &Clock) -> i64 {
        if !(self.enabled && self.set != 0) {
            return self.left;
        }
        let grid = if clock.running {
            self.tracker.frames_to_event(&self.grid, clock)
        } else {
            let mut free = self.free.clone();
            free.bpm = clock.bpm;
            self.tracker.frames_to_event(&self.grid, &free)
        };
        self.left.min(grid)
    }

    pub fn advance(&mut self, n: i64, sink: &mut impl NoteSink) {
        self.free.advance(n); // no-op unless the fallback clock runs
        if self.cur != NONE {
            self.left -= n;
            if self.left <= 0 {
                self.stop(sink);
            }
        }
    }
}
