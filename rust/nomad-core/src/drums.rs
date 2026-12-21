//! Drum machine runtime: six synthesized one-shots, a 16-step pattern and an
//! allocation-free mix. Ported from `DrumMachine` in `nomad/engine/drums.py`
//! (the specification). The clock is passed in, like the synth's.
//!
//! The regeneration throttle (`REGEN_COOLDOWN_S`, `dirty`, `flush`) is GUI-side
//! (M3): `set_value` only reports that a track needs a new shot, and the caller
//! renders it off the audio thread and hands it over with `set_bank`.

use crate::clock::{Clock, STEPS, StepGrid, StepTracker};
use crate::drum_song::{Chain, DRUM_STEPS, DrumSong, PATTERNS, locate, place, step_of};
use crate::drum_synth::render_one_shot;
use crate::params::DRUM_PARAMS;

pub const ACCENT_GAIN: f64 = 1.0;
pub const NORMAL_GAIN: f64 = 0.6;
pub const FADE_MS: f64 = 5.0;
const TRACKS: usize = crate::drum_song::DRUM_TRACKS;
const CAP: usize = 2048;
const BPM: usize = 18;
const SWING: usize = 19;

/// What a `set_value` asks of the caller.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ValueEffect {
    None,
    /// Re-synthesize this track's one-shot (off the audio thread) and `set_bank` it.
    Regenerate(usize),
    /// Send this tempo to the machine's clock.
    Bpm(f64),
}

/// Which buffer a track's playing voice reads.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Src {
    None,
    Bank,
    /// The shot that was playing when `set_bank` replaced it (Python keeps the old array).
    Old,
}

#[derive(Clone, Copy, Debug)]
struct Active {
    src: Src,
    off: usize,
    gain: f64,
}

pub struct DrumMachine {
    pub song: DrumSong,
    pub grid: StepGrid,
    /// The pattern that plays (or loops, without a chain).
    current: u8,
    /// Grid step the chain, or the looping pattern, counts from.
    origin: i64,
    queued: Option<u8>,
    /// The chain was switched on mid-run: it starts when this pattern ends.
    chain_pending: bool,
    /// Last grid step seen on the running clock; `None` while stopped.
    last: Option<i64>,
    /// Drum parameter values, indexed like `DRUM_PARAMS`.
    pub values: [f64; 20],
    bank: [Vec<f32>; TRACKS],
    old: [Vec<f32>; TRACKS],
    active: [Active; TRACKS],
    tracker: StepTracker,
    fade_len: i64,
    fade_left: i64,
    mix: Vec<f64>,
}

impl DrumMachine {
    /// Synthesizes the six default shots (allocates: not for the audio thread).
    pub fn new(sample_rate: f64) -> DrumMachine {
        let values: [f64; 20] = std::array::from_fn(|i| DRUM_PARAMS[i].default);
        let bank = std::array::from_fn(|t| {
            render_one_shot(t, sample_rate, values[3 * t], values[3 * t + 1])
        });
        let mut dm = DrumMachine {
            song: DrumSong::default(),
            current: 0,
            origin: 0,
            queued: None,
            chain_pending: false,
            last: None,
            grid: StepGrid::new(0.25, STEPS, values[SWING]),
            values,
            bank,
            old: std::array::from_fn(|_| Vec::new()),
            active: [Active {
                src: Src::None,
                off: 0,
                gain: 0.0,
            }; TRACKS],
            tracker: StepTracker::new(),
            fade_len: ((FADE_MS / 1000.0 * sample_rate) as i64).max(1),
            fade_left: 0,
            mix: vec![0.0; CAP],
        };
        dm.default_pattern();
        dm
    }

    fn default_pattern(&mut self) {
        let p = &mut self.song.patterns[0];
        for step in [0, 4, 8, 12] {
            p.steps[0][step] = 1;
        }
        p.steps[0][0] = 2;
        for step in [4, 12] {
            p.steps[1][step] = 1;
        }
        for step in (0..STEPS).step_by(2) {
            p.steps[4][step] = 1;
        }
    }

    pub fn clear_pattern(&mut self, slot: usize) {
        if let Some(p) = self.song.patterns.get_mut(slot) {
            p.steps = [[0; DRUM_STEPS]; TRACKS];
        }
    }

    /// Level clamped to 0..=2 (off, normal, accent); bad indices are ignored.
    pub fn set_step(&mut self, slot: usize, track: usize, step: usize, level: u8) {
        if let Some(p) = self.song.patterns.get_mut(slot)
            && track < TRACKS
            && step < DRUM_STEPS
        {
            p.steps[track][step] = level.min(2);
        }
    }

    pub fn copy_pattern(&mut self, from: usize, to: usize) {
        if from < PATTERNS && to < PATTERNS {
            self.song.patterns[to] = self.song.patterns[from];
        }
    }

    pub fn set_shape(&mut self, slot: usize, length: u8, track_len: [u8; TRACKS], group: u8) {
        self.edit_shape(slot, Some(length), Some(track_len), Some(group));
    }

    /// `set_shape`, changing only what is given: two edits of the same pattern that
    /// were both made against an older state do not undo each other.
    pub fn edit_shape(
        &mut self,
        slot: usize,
        length: Option<u8>,
        track_len: Option<[u8; TRACKS]>,
        group: Option<u8>,
    ) {
        let place = self.chain_place();
        if let Some(p) = self.song.patterns.get_mut(slot) {
            p.set_shape(
                length.unwrap_or(p.length),
                track_len.unwrap_or(p.track_len),
                group.unwrap_or(p.group),
            );
        }
        self.keep_place(place);
    }

    pub fn set_chain(&mut self, chain: Chain) {
        let place = self.chain_place();
        self.song.chain = chain;
        self.keep_place(place);
    }

    /// Where the running chain is, before an edit.
    fn chain_place(&self) -> Option<(usize, i64, usize)> {
        let k = self.last?;
        if !self.song.chain_on || self.chain_pending {
            return None;
        }
        place(&self.song.chain, &self.song.patterns, k - self.origin)
    }

    /// Move the chain's start so the edit does not move the playhead: same entry,
    /// repeat and step of the bar.
    fn keep_place(&mut self, at: Option<(usize, i64, usize)>) {
        if let (Some(at), Some(k)) = (at, self.last)
            && let Some(rel) = step_of(&self.song.chain, &self.song.patterns, at)
        {
            self.origin = k - rel;
        }
    }

    /// Running: switching on waits for the pattern's end, switching off loops what plays.
    pub fn set_chain_on(&mut self, on: bool) {
        if on == self.song.chain_on {
            return;
        }
        match self.last {
            Some(_) if on => self.chain_pending = true,
            Some(k) => self.rebase(k),
            None => {}
        }
        self.song.chain_on = on;
    }

    /// Stopped: that pattern is the one. Running: it enters when the playing one
    /// ends, and the chain goes off; picking the playing one cancels the wait.
    pub fn select(&mut self, slot: u8) {
        if usize::from(slot) >= PATTERNS {
            return;
        }
        let Some(k) = self.last else {
            self.current = slot;
            return;
        };
        self.rebase(k);
        self.song.chain_on = false;
        self.chain_pending = false;
        self.queued = (slot != self.current).then_some(slot);
    }

    /// Count from the start of the pattern that plays at step `k`, without the chain.
    fn rebase(&mut self, k: i64) {
        let (slot, local) = self.locate(k);
        self.current = slot;
        self.origin = k - local as i64;
        self.chain_pending = false;
    }

    /// A preset's song. The playing position carries on, on pattern A.
    pub fn load_song(&mut self, song: &DrumSong) {
        self.song.clone_from(song);
        self.current = 0;
        self.queued = None;
        self.chain_pending = false;
    }

    /// Grid step -> (slot, step inside the pattern).
    fn locate(&self, k: i64) -> (u8, usize) {
        let rel = k - self.origin;
        if self.song.chain_on
            && !self.chain_pending
            && let Some(at) = locate(&self.song.chain, &self.song.patterns, rel)
        {
            return at;
        }
        let len = i64::from(self.song.patterns[usize::from(self.current)].length.max(1));
        (self.current, rel.rem_euclid(len) as usize)
    }

    /// The step under the playhead, or where PLAY will start.
    fn here(&self, clock: &Clock) -> (u8, usize) {
        if clock.running {
            self.locate(self.grid.step_at(clock.pos))
        } else if self.song.chain_on && self.song.chain.len > 0 {
            (self.song.chain.entries[0].slot, 0)
        } else {
            (self.current, 0)
        }
    }

    pub fn playing_slot(&self, clock: &Clock) -> u8 {
        self.here(clock).0
    }

    pub fn queued_slot(&self) -> Option<u8> {
        self.queued
    }

    /// Step inside the playing pattern, 0 when stopped.
    pub fn position(&self, clock: &Clock) -> usize {
        self.here(clock).1
    }

    /// Clamp through the drum registry and store; unknown ids are ignored.
    pub fn set_value(&mut self, id: usize, value: f64) -> ValueEffect {
        let Some(spec) = DRUM_PARAMS.get(id) else {
            return ValueEffect::None;
        };
        let v = spec.clamp(value);
        self.values[id] = v;
        match id {
            BPM => ValueEffect::Bpm(v),
            SWING => {
                self.grid.swing = v;
                ValueEffect::None
            }
            _ if id % 3 < 2 => ValueEffect::Regenerate(id / 3), // tune or decay
            _ => ValueEffect::None,
        }
    }

    /// Swap in a new one-shot for `track`. A voice still playing the old one keeps
    /// it; the buffer nobody needs any more is returned for the caller to free
    /// (no deallocation here). A bad track hands `shot` straight back.
    pub fn set_bank(&mut self, track: usize, shot: Vec<f32>) -> Vec<f32> {
        if track >= TRACKS {
            return shot;
        }
        let previous = std::mem::replace(&mut self.bank[track], shot);
        if self.active[track].src == Src::Bank {
            self.active[track].src = Src::Old;
            std::mem::replace(&mut self.old[track], previous)
        } else {
            previous
        }
    }

    /// Start `track`'s shot from the top; non-finite velocity counts as 1.
    pub fn trigger(&mut self, track: usize, velocity: f64) {
        if track >= TRACKS {
            return;
        }
        let v = if velocity.is_finite() { velocity } else { 1.0 };
        self.active[track] = Active {
            src: Src::Bank,
            off: 0,
            gain: v.clamp(0.0, 1.0) * self.values[3 * track + 2],
        };
    }

    /// Stop the clock and fade everything out over 5 ms.
    pub fn stop_all(&mut self, clock: &mut Clock) {
        clock.stop();
        self.fade_left = self.fade_len;
    }

    pub fn playing(&self, clock: &Clock) -> bool {
        clock.running
    }

    /// Nothing to render: clock stopped, no fade, no shot still sounding.
    pub fn is_idle(&self, clock: &Clock) -> bool {
        !clock.running
            && self.fade_left == 0
            && self
                .active
                .iter()
                .enumerate()
                .all(|(i, a)| a.src == Src::None || a.off >= self.buf(i, a.src).len())
    }

    fn buf(&self, track: usize, src: Src) -> &[f32] {
        match src {
            Src::Bank => &self.bank[track],
            Src::Old => &self.old[track],
            Src::None => &[],
        }
    }

    fn fire(&mut self, k: i64) {
        self.last = Some(k);
        // Whatever waits (a queued pattern, the chain) enters on a pattern's first step.
        if (self.queued.is_some() || self.chain_pending) && self.locate(k).1 == 0 {
            if let Some(slot) = self.queued.take() {
                self.current = slot;
            }
            self.chain_pending = false;
            self.origin = k;
        }
        let (slot, local) = self.locate(k);
        self.current = slot;
        let pattern = self.song.patterns[usize::from(slot)];
        for i in 0..TRACKS {
            let level = pattern.level(i, local);
            if level != 0 {
                self.trigger(i, if level == 2 { ACCENT_GAIN } else { NORMAL_GAIN });
            }
        }
    }

    pub fn poll(&mut self, clock: &Clock, clock_id: u64) {
        let step = self.tracker.poll_abs(&self.grid, clock, clock_id);
        // Stopped, or back at the start: the song starts over.
        let restarted = self
            .last
            .is_some_and(|last| !clock.running || step.is_some_and(|k| k < last));
        if restarted {
            self.last = None;
            self.origin = 0;
            self.chain_pending = false;
            if let Some(slot) = self.queued.take() {
                self.current = slot;
            }
        }
        if let Some(k) = step {
            self.fire(k);
        }
    }

    pub fn frames_to_event(&self, clock: &Clock) -> i64 {
        let n = self.tracker.frames_to_event(&self.grid, clock);
        if self.fade_left > 0 {
            n.min(self.fade_left)
        } else {
            n
        }
    }

    /// ADD one chunk of the mix into `out`. The gain multiply runs in `f32`, like
    /// numpy's `float32 * Python float` (NEP 50), then accumulates in `f64`.
    pub fn render_chunk(&mut self, out: &mut [f64]) {
        let chunk = out.len();
        if chunk > self.mix.len() {
            // shortcut: chunks above 2048 grow the scratch once (allocates); the engine uses <= 256.
            self.mix.resize(chunk, 0.0);
        }
        let mix = &mut self.mix[..chunk];
        mix.fill(0.0);
        for i in 0..TRACKS {
            let Active { src, off, gain } = self.active[i];
            let arr: &[f32] = match src {
                Src::Bank => &self.bank[i],
                Src::Old => &self.old[i],
                Src::None => continue,
            };
            if off >= arr.len() || gain == 0.0 {
                continue;
            }
            let seg = chunk.min(arr.len() - off);
            let g = gain as f32;
            for (m, &s) in mix[..seg].iter_mut().zip(&arr[off..off + seg]) {
                *m += f64::from(s * g);
            }
            self.active[i].off = off + seg;
        }
        if self.fade_left > 0 {
            let g0 = (self.fade_left as f64 / self.fade_len as f64).min(1.0);
            let left = (self.fade_left - chunk as i64).max(0);
            let g1 = left as f64 / self.fade_len as f64;
            let step = (g1 - g0) / chunk as f64;
            for (j, m) in mix.iter_mut().enumerate() {
                *m *= j as f64 * step + g0;
            }
            self.fade_left = left;
            if left == 0 {
                self.active.fill(Active {
                    src: Src::None,
                    off: 0,
                    gain: 0.0,
                });
            }
        }
        for (o, m) in out.iter_mut().zip(mix.iter()) {
            *o += m;
        }
    }
}
