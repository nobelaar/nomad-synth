//! Messages to the audio thread and the objects it hands back for freeing.

use nomad_core::arp::ArpSetting;
use nomad_core::drum_song::{Chain, DrumSong};
use nomad_core::engine::{Instance, InstrumentId};
pub use nomad_core::sequencer::SeqPattern;
use nomad_core::synth::Control;

/// One engine operation, applied by the audio thread at the start of a callback.
/// Values are sanitised like the direct `Engine` calls; unknown ids are ignored.
/// Heap payloads (`Box`) are built by the sender and come back as [`Garbage`].
// The hidden `TestPanic` is a test hook, not a non-exhaustive marker.
#[allow(clippy::manual_non_exhaustive)]
pub enum Command {
    NoteOn {
        note: u8,
        velocity: f32,
    },
    NoteOff {
        note: u8,
    },
    Panic,
    /// Synth parameter by `pid` index on synth `id`.
    SetParam {
        id: InstrumentId,
        param: u16,
        value: f64,
    },
    /// Bend or mod wheel on the target synth.
    SetControl {
        ctl: Control,
        value: f64,
    },
    SetMaster(f64),
    SetTargetSynth(InstrumentId),
    /// Instance the spiral view listens to (`None` = stop copying).
    SetTap(Option<InstrumentId>),
    Start(InstrumentId),
    Stop(InstrumentId),
    SetBpm {
        id: InstrumentId,
        bpm: f64,
    },
    SetMute {
        id: InstrumentId,
        muted: bool,
    },
    SetLevel {
        id: InstrumentId,
        level: f64,
    },
    SetSource {
        id: InstrumentId,
        src: Option<InstrumentId>,
    },
    SeqSetStep {
        id: InstrumentId,
        step: u8,
        on: bool,
        note: Option<u8>,
        vel: Option<u8>,
    },
    SeqAddNote {
        id: InstrumentId,
        step: u8,
        note: u8,
    },
    SeqRemoveNote {
        id: InstrumentId,
        step: u8,
        note: u8,
    },
    SeqTranspose {
        id: InstrumentId,
        step: u8,
        delta: i16,
    },
    SeqClear(InstrumentId),
    SeqGate {
        id: InstrumentId,
        gate: f64,
    },
    SeqDivision {
        id: InstrumentId,
        division: f64,
    },
    SeqLength {
        id: InstrumentId,
        length: u8,
    },
    SeqSwing {
        id: InstrumentId,
        swing: f64,
    },
    SeqEnabled {
        id: InstrumentId,
        enabled: bool,
    },
    /// One arpeggiator setting on synth `id`.
    Arp {
        id: InstrumentId,
        setting: ArpSetting,
    },
    SeqArm {
        id: InstrumentId,
        on: bool,
    },
    SeqRest(InstrumentId),
    /// A whole pattern at once (presets); the box comes back as garbage.
    SeqLoadPattern {
        id: InstrumentId,
        pattern: Box<SeqPattern>,
    },
    DrumSetStep {
        id: InstrumentId,
        slot: u8,
        track: u8,
        step: u8,
        level: u8,
    },
    DrumClear {
        id: InstrumentId,
        slot: u8,
    },
    DrumCopy {
        id: InstrumentId,
        from: u8,
        to: u8,
    },
    /// A pattern's length, per-track loops (0 = the pattern's) and grouping;
    /// `None` leaves that one as it is.
    DrumShape {
        id: InstrumentId,
        slot: u8,
        length: Option<u8>,
        track_len: Option<[u8; 6]>,
        group: Option<u8>,
    },
    DrumChain {
        id: InstrumentId,
        chain: Chain,
    },
    DrumChainOn {
        id: InstrumentId,
        on: bool,
    },
    /// Play that pattern: at once when stopped, else when the current one ends.
    DrumSelect {
        id: InstrumentId,
        slot: u8,
    },
    /// A whole song at once (presets); the box comes back as garbage.
    DrumLoadSong {
        id: InstrumentId,
        song: Box<DrumSong>,
    },
    DrumTrigger {
        id: InstrumentId,
        track: u8,
        velocity: f64,
    },
    /// Drum parameter by `DRUM_PARAMS` index. Tempo reaches the clock; a tune or
    /// decay change only stores the value: the sender renders the new one-shot
    /// off the audio thread and sends `DrumSetBank`.
    DrumValue {
        id: InstrumentId,
        param: u16,
        value: f64,
    },
    DrumSetBank {
        id: InstrumentId,
        track: u8,
        shot: Box<Vec<f32>>,
    },
    AddInstrument(Box<nomad_core::engine::Instance>),
    RemoveInstrument(InstrumentId),
    DropClosed,
    /// Test hook: panics inside the callback to check containment.
    #[doc(hidden)]
    TestPanic,
}

/// Objects the audio thread no longer needs; freed by `ControlHandle::reap`.
pub enum Garbage {
    Instance(Box<Instance>),
    Shot(Box<Vec<f32>>),
    Pattern(Box<SeqPattern>),
    Song(Box<DrumSong>),
}
