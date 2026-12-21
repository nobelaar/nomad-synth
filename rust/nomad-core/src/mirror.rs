//! Audio-to-UI state mirrors: the audio thread publishes what the interface
//! reads with relaxed atomic stores only (no locks, no allocation). Words are
//! not coherent with each other (a torn read is acceptable, like the scope).
//!
//! Lives in `nomad-core` because every `Instance` carries its mirror; the
//! runtime re-exports it as `nomad_runtime::mirror`.

use std::sync::atomic::Ordering::Relaxed;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU32, AtomicU64};

use crate::clock::STEPS;
use crate::drum_song::{CHAIN_MAX, DRUM_STEPS, DrumSong, PATTERNS};
use crate::engine::{InstrumentId, Kind};
use crate::params::pid;
use crate::sequencer::EXTRA;

const TRACKS: usize = 6;
/// Voice slots in the mirror (the polyphony maximum).
pub const VOICE_SLOTS: usize = 8;

/// `queued_slot` when nothing waits.
pub const NO_SLOT: u8 = u8::MAX;

/// What one voice played in the last block; `amp == 0` = silent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VoiceView {
    pub hz: [f64; 2],
    pub cutoff: f64,
    pub amp: f64,
}

/// `f64` stored as its bits.
#[derive(Default)]
pub struct AtomicF64(AtomicU64);

impl AtomicF64 {
    pub fn new(v: f64) -> AtomicF64 {
        AtomicF64(AtomicU64::new(v.to_bits()))
    }
    pub fn get(&self) -> f64 {
        f64::from_bits(self.0.load(Relaxed))
    }
    pub fn set(&self, v: f64) {
        self.0.store(v.to_bits(), Relaxed);
    }
}

fn u8s<const N: usize>() -> [AtomicU8; N] {
    std::array::from_fn(|_| AtomicU8::new(0))
}

fn f64s<const N: usize>() -> [AtomicF64; N] {
    std::array::from_fn(|_| AtomicF64::new(0.0))
}

/// Everything the UI reads about one instance (always inside an `Arc`).
pub struct InstrumentShared {
    pub id: InstrumentId,
    pub kind: Kind,
    /// Source instance id, 0 = Internal.
    pub source: AtomicU32,
    pub clock_running: AtomicBool,
    pub clock_bpm: AtomicF64,
    pub clock_pos: AtomicF64,
    pub eff_running: AtomicBool,
    pub eff_bpm: AtomicF64,
    pub eff_pos: AtomicF64,
    pub level: AtomicF64,
    pub muted: AtomicBool,
    pub closing: AtomicBool,
    /// Pattern step under the effective clock's playhead, -1 when stopped.
    pub step: AtomicI32,
    // Synth
    pub params: [AtomicF64; pid::COUNT],
    pub seq_on: [AtomicU8; STEPS],
    pub seq_note: [AtomicU8; STEPS],
    pub seq_vel: [AtomicU8; STEPS],
    pub seq_extra: [[AtomicU8; EXTRA]; STEPS],
    pub seq_gate: AtomicF64,
    pub seq_division: AtomicF64,
    pub seq_swing: AtomicF64,
    pub seq_length: AtomicU8,
    pub seq_enabled: AtomicBool,
    pub seq_rec: AtomicBool,
    pub seq_rec_step: AtomicU8,
    pub arp_enabled: AtomicBool,
    pub arp_mode: AtomicU8,
    pub arp_octaves: AtomicU8,
    pub arp_division: AtomicF64,
    pub arp_gate: AtomicF64,
    pub arp_latch: AtomicBool,
    /// Held keys, a 128-bit mask in two words.
    pub active_notes: [AtomicU64; 2],
    pub voices: AtomicU8,
    /// Per voice: osc1 Hz, osc2 Hz, cutoff Hz, amp (see `VoiceView`).
    pub voice_state: [[AtomicF64; 4]; VOICE_SLOTS],
    // Drums
    pub values: [AtomicF64; 20],
    pub drum_steps: [[[AtomicU8; DRUM_STEPS]; TRACKS]; PATTERNS],
    pub drum_length: [AtomicU8; PATTERNS],
    pub drum_track_len: [[AtomicU8; TRACKS]; PATTERNS],
    pub drum_group: [AtomicU8; PATTERNS],
    /// Slot and repeats of each chain entry.
    pub chain: [[AtomicU8; 2]; CHAIN_MAX],
    pub chain_len: AtomicU8,
    pub chain_on: AtomicBool,
    pub play_slot: AtomicU8,
    /// Slot waiting to enter, `NO_SLOT` if none.
    pub queued_slot: AtomicU8,
    pub playing: AtomicBool,
}

/// A copy of a synth's sequencer as the mirror holds it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SeqSnapshot {
    pub on: [u8; STEPS],
    pub note: [u8; STEPS],
    pub vel: [u8; STEPS],
    pub extra: [[u8; EXTRA]; STEPS],
    pub gate: f64,
    pub division: f64,
    pub swing: f64,
    pub length: u8,
    pub enabled: bool,
    pub rec: bool,
    pub rec_step: u8,
}

/// A copy of a synth's arpeggiator settings as the mirror holds them (`mode` is `ArpMode::index`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArpSnapshot {
    pub enabled: bool,
    pub mode: u8,
    pub octaves: u8,
    pub division: f64,
    pub gate: f64,
    pub latch: bool,
}

/// A copy of a drum machine as the mirror holds it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrumSnapshot {
    pub values: [f64; 20],
    pub song: DrumSong,
    pub play_slot: u8,
    pub queued: Option<u8>,
    pub playing: bool,
}

impl InstrumentShared {
    pub fn new(id: InstrumentId, kind: Kind) -> InstrumentShared {
        InstrumentShared {
            id,
            kind,
            source: AtomicU32::new(0),
            clock_running: AtomicBool::new(false),
            clock_bpm: AtomicF64::new(110.0),
            clock_pos: AtomicF64::new(0.0),
            eff_running: AtomicBool::new(false),
            eff_bpm: AtomicF64::new(110.0),
            eff_pos: AtomicF64::new(0.0),
            level: AtomicF64::new(1.0),
            muted: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            step: AtomicI32::new(-1),
            params: f64s(),
            seq_on: u8s(),
            seq_note: u8s(),
            seq_vel: u8s(),
            seq_extra: std::array::from_fn(|_| u8s()),
            seq_gate: AtomicF64::new(0.5),
            seq_division: AtomicF64::new(0.25),
            seq_swing: AtomicF64::new(0.0),
            seq_length: AtomicU8::new(STEPS as u8),
            seq_enabled: AtomicBool::new(false),
            seq_rec: AtomicBool::new(false),
            seq_rec_step: AtomicU8::new(0),
            arp_enabled: AtomicBool::new(false),
            arp_mode: AtomicU8::new(0),
            arp_octaves: AtomicU8::new(1),
            arp_division: AtomicF64::new(0.25),
            arp_gate: AtomicF64::new(0.5),
            arp_latch: AtomicBool::new(false),
            active_notes: [AtomicU64::new(0), AtomicU64::new(0)],
            voices: AtomicU8::new(0),
            voice_state: std::array::from_fn(|_| f64s()),
            values: f64s(),
            drum_steps: std::array::from_fn(|_| std::array::from_fn(|_| u8s())),
            drum_length: std::array::from_fn(|_| AtomicU8::new(16)),
            drum_track_len: std::array::from_fn(|_| u8s()),
            drum_group: std::array::from_fn(|_| AtomicU8::new(4)),
            chain: std::array::from_fn(|_| u8s()),
            chain_len: AtomicU8::new(0),
            chain_on: AtomicBool::new(false),
            play_slot: AtomicU8::new(0),
            queued_slot: AtomicU8::new(NO_SLOT),
            playing: AtomicBool::new(false),
        }
    }

    pub fn param(&self, id: usize) -> f64 {
        self.params.get(id).map_or(f64::NAN, AtomicF64::get)
    }

    pub fn active_note(&self, n: u8) -> bool {
        n < 128 && (self.active_notes[usize::from(n / 64)].load(Relaxed) >> (n % 64)) & 1 == 1
    }

    pub fn voice_views(&self) -> [VoiceView; VOICE_SLOTS] {
        std::array::from_fn(|i| {
            let v = &self.voice_state[i];
            VoiceView {
                hz: [v[0].get(), v[1].get()],
                cutoff: v[2].get(),
                amp: v[3].get(),
            }
        })
    }

    pub fn seq_snapshot(&self, out: &mut SeqSnapshot) {
        for k in 0..STEPS {
            out.on[k] = self.seq_on[k].load(Relaxed);
            out.note[k] = self.seq_note[k].load(Relaxed);
            out.vel[k] = self.seq_vel[k].load(Relaxed);
            for j in 0..EXTRA {
                out.extra[k][j] = self.seq_extra[k][j].load(Relaxed);
            }
        }
        out.gate = self.seq_gate.get();
        out.division = self.seq_division.get();
        out.swing = self.seq_swing.get();
        out.length = self.seq_length.load(Relaxed);
        out.enabled = self.seq_enabled.load(Relaxed);
        out.rec = self.seq_rec.load(Relaxed);
        out.rec_step = self.seq_rec_step.load(Relaxed);
    }

    pub fn arp_snapshot(&self, out: &mut ArpSnapshot) {
        out.enabled = self.arp_enabled.load(Relaxed);
        out.mode = self.arp_mode.load(Relaxed);
        out.octaves = self.arp_octaves.load(Relaxed);
        out.division = self.arp_division.get();
        out.gate = self.arp_gate.get();
        out.latch = self.arp_latch.load(Relaxed);
    }

    pub fn drum_snapshot(&self, out: &mut DrumSnapshot) {
        for (o, v) in out.values.iter_mut().zip(&self.values) {
            *o = v.get();
        }
        for (s, p) in out.song.patterns.iter_mut().enumerate() {
            for (row, src) in p.steps.iter_mut().zip(&self.drum_steps[s]) {
                for (x, a) in row.iter_mut().zip(src) {
                    *x = a.load(Relaxed);
                }
            }
            p.length = self.drum_length[s].load(Relaxed);
            for (x, a) in p.track_len.iter_mut().zip(&self.drum_track_len[s]) {
                *x = a.load(Relaxed);
            }
            p.group = self.drum_group[s].load(Relaxed);
        }
        for (e, [slot, reps]) in out.song.chain.entries.iter_mut().zip(&self.chain) {
            e.slot = slot.load(Relaxed);
            e.reps = reps.load(Relaxed);
        }
        out.song.chain.len = self.chain_len.load(Relaxed);
        out.song.chain_on = self.chain_on.load(Relaxed);
        out.play_slot = self.play_slot.load(Relaxed);
        let queued = self.queued_slot.load(Relaxed);
        out.queued = (queued != NO_SLOT).then_some(queued);
        out.playing = self.playing.load(Relaxed);
    }
}
