mod common;

use common::{Blob, assert_checksums, assert_close, drums_render, num};
use nomad_core::clock::Clock;
use nomad_core::drum_song::{DrumSong, parse_chain};
use nomad_core::drum_synth::render_one_shot;
use nomad_core::drums::{DrumMachine, ValueEffect};
use nomad_core::params::{DRUM_PARAMS, INSTRUMENTS, find};

const SR: f64 = 48000.0;
const ID: u64 = 1;

fn pid(name: &str) -> usize {
    DRUM_PARAMS.iter().position(|s| s.name == name).unwrap()
}

fn track(name: &str) -> usize {
    INSTRUMENTS.iter().position(|t| *t == name).unwrap()
}

/// Apply a value like the exporter: bpm goes to the clock, tone changes regenerate.
fn set(dm: &mut DrumMachine, clock: &mut Clock, name: &str, v: f64) -> ValueEffect {
    let effect = dm.set_value(pid(name), v);
    if let ValueEffect::Bpm(b) = effect {
        clock.bpm = b.clamp(20.0, 300.0);
    }
    effect
}

fn run(m: &serde_json::Value) -> Vec<f64> {
    let mut dm = DrumMachine::new(SR);
    let mut clock = Clock::new(SR);
    clock.bpm = dm.values[pid("bpm")];
    let block = m["block"].as_u64().unwrap() as usize;
    let mut out = Vec::new();
    for c in m["commands"].as_array().unwrap() {
        let c = c.as_array().unwrap();
        let s = |k: usize| c[k].as_str().unwrap();
        match s(0) {
            "set" => {
                set(&mut dm, &mut clock, s(1), num(&c[2]));
            }
            "bank" => {
                let t = c[1].as_u64().unwrap() as usize;
                let (tune, decay) = (dm.values[3 * t], dm.values[3 * t + 1]);
                drop(dm.set_bank(t, render_one_shot(t, SR, tune, decay)));
            }
            "start" => clock.start(),
            "trigger" => dm.trigger(track(s(1)), num(&c[2])),
            "step" => dm.set_step(
                0,
                track(s(1)),
                c[2].as_u64().unwrap() as usize,
                c[3].as_u64().unwrap() as u8,
            ),
            "clear" => dm.clear_pattern(0),
            "stop_all" => dm.stop_all(&mut clock),
            "render" => {
                let mut left = c[1].as_u64().unwrap() as usize;
                while left > 0 {
                    let mut b = vec![0.0; block.min(left)];
                    drums_render(&mut dm, &mut clock, ID, &mut b);
                    left -= b.len();
                    out.extend(b);
                }
            }
            other => panic!("unknown command {other}"),
        }
    }
    out
}

#[test]
fn scenarios_match_python() {
    let mut count = 0;
    for name in ["drums", "drums_more"] {
        let blob = Blob::open(name);
        for label in blob.labels() {
            let m = blob.meta(&label);
            let full = run(m);
            assert_eq!(full.len() as u64, m["len"].as_u64().unwrap(), "{label}");
            let decim = m["decim"].as_u64().unwrap() as usize;
            let got: Vec<f64> = full.iter().copied().step_by(decim).collect();
            assert_close(&got, blob.get(&label), &label);
            assert_checksums(&full, m, &label);
            count += 1;
        }
    }
    assert_eq!(count, 7);
}

#[test]
fn default_pattern_matches_python() {
    let blob = Blob::open("drums");
    let want: Vec<Vec<u8>> =
        serde_json::from_value(blob.meta("drums/default_2bars")["default_pattern"].clone())
            .unwrap();
    let dm = DrumMachine::new(SR);
    assert_eq!(
        dm.song.patterns[0]
            .steps
            .iter()
            .map(|r| &r[..16])
            .map(|r| r.to_vec())
            .collect::<Vec<_>>(),
        want
    );
}

#[test]
fn stop_all_fades_to_silence() {
    let mut dm = DrumMachine::new(SR);
    let mut clock = Clock::new(SR);
    clock.start();
    let mut b = vec![0.0; 2048];
    drums_render(&mut dm, &mut clock, ID, &mut b);
    dm.stop_all(&mut clock);
    assert!(!clock.running && clock.pos == 0.0);
    let mut fade = vec![0.0; 600];
    drums_render(&mut dm, &mut clock, ID, &mut fade);
    // 5 ms = 240 frames: a ramp down, then exact silence.
    assert!(
        fade[..240]
            .windows(2)
            .all(|w| w[1].abs() <= w[0].abs() + 0.2)
    );
    assert!(fade[240..].iter().all(|&x| x == 0.0));
    let mut after = vec![0.0; 4096];
    drums_render(&mut dm, &mut clock, ID, &mut after);
    assert!(after.iter().all(|&x| x == 0.0));
}

#[test]
fn set_value_effects() {
    let mut dm = DrumMachine::new(SR);
    assert_eq!(
        dm.set_value(pid("kick_tune"), 0.4),
        ValueEffect::Regenerate(0)
    );
    assert_eq!(
        dm.set_value(pid("ohat_decay"), 0.4),
        ValueEffect::Regenerate(5)
    );
    assert_eq!(dm.set_value(pid("bpm"), 999.0), ValueEffect::Bpm(180.0));
    assert_eq!(dm.set_value(pid("swing"), 0.3), ValueEffect::None);
    assert_eq!(dm.grid.swing, 0.3);
    assert_eq!(
        dm.set_value(pid("snare_level"), f64::NAN),
        ValueEffect::None
    );
    assert_eq!(
        dm.values[pid("snare_level")],
        find(&DRUM_PARAMS, "snare_level").unwrap().default
    );
    assert_eq!(dm.set_value(99, 1.0), ValueEffect::None);
}

#[test]
fn step_levels_clamped() {
    let mut dm = DrumMachine::new(SR);
    dm.set_step(0, 2, 3, 9);
    assert_eq!(dm.song.patterns[0].steps[2][3], 2);
    dm.set_step(0, 2, 3, 0);
    assert_eq!(dm.song.patterns[0].steps[2][3], 0);
    dm.set_step(0, 9, 3, 1); // bad track: ignored
    dm.set_step(0, 2, 99, 1); // bad step: ignored
    dm.set_step(8, 2, 3, 1); // bad slot: ignored
    dm.clear_pattern(0);
    assert!(dm.song.patterns[0].steps.iter().flatten().all(|&s| s == 0));
}

/// A 16th at 120 bpm and 48 kHz.
const STEP: usize = 6000;

/// A silent machine (all patterns empty, no swing) with a running 120 bpm clock.
fn rig() -> (DrumMachine, Clock) {
    let mut dm = DrumMachine::new(SR);
    dm.clear_pattern(0);
    dm.set_value(pid("swing"), 0.0);
    let mut clock = Clock::new(SR);
    clock.bpm = 120.0;
    clock.start();
    (dm, clock)
}

/// Render until the middle of absolute step `k`.
fn to_step(dm: &mut DrumMachine, clock: &mut Clock, k: usize) -> Vec<f64> {
    let done = (clock.pos * 4.0 * STEP as f64).round() as usize;
    let mut out = vec![0.0; k * STEP + STEP / 2 - done];
    drums_render(dm, clock, ID, &mut out);
    out
}

fn at(dm: &DrumMachine, clock: &Clock) -> (u8, usize) {
    (dm.playing_slot(clock), dm.position(clock))
}

#[test]
fn queued_pattern_enters_at_the_end() {
    let (mut dm, mut clock) = rig();
    dm.set_step(1, 0, 0, 1);
    to_step(&mut dm, &mut clock, 5);
    dm.select(1);
    to_step(&mut dm, &mut clock, 15);
    assert_eq!((at(&dm, &clock), dm.queued_slot()), ((0, 15), Some(1)));
    to_step(&mut dm, &mut clock, 16);
    assert_eq!((at(&dm, &clock), dm.queued_slot()), ((1, 0), None));
}

#[test]
fn selecting_the_playing_pattern_cancels_the_queue() {
    let (mut dm, mut clock) = rig();
    dm.set_step(0, 0, 0, 1);
    to_step(&mut dm, &mut clock, 5);
    dm.select(1);
    dm.select(0);
    assert_eq!(dm.queued_slot(), None);
}

#[test]
fn chain_restarts_from_first_entry_after_stop() {
    let (mut dm, mut clock) = rig();
    dm.set_step(0, 0, 0, 1);
    dm.set_chain(parse_chain("A B").unwrap());
    dm.set_chain_on(true);
    to_step(&mut dm, &mut clock, 20);
    assert_eq!(at(&dm, &clock), (1, 4));
    dm.stop_all(&mut clock);
    dm.poll(&clock, ID); // sees the stopped clock
    clock.start();
    to_step(&mut dm, &mut clock, 0);
    assert_eq!(at(&dm, &clock), (0, 0));
}

#[test]
fn shrinking_the_playing_pattern_keeps_going() {
    let (mut dm, mut clock) = rig();
    dm.set_step(0, 0, 0, 1);
    to_step(&mut dm, &mut clock, 10);
    dm.set_shape(0, 4, [0; 6], 4);
    for k in 11..51 {
        to_step(&mut dm, &mut clock, k);
        assert!(dm.position(&clock) < 4, "step {k}");
    }
}

#[test]
fn loading_a_song_while_playing_stays_in_range() {
    let (mut dm, mut clock) = rig();
    to_step(&mut dm, &mut clock, 10);
    let mut song = DrumSong::default();
    song.patterns[0].set_shape(3, [0; 6], 3);
    dm.load_song(&song);
    for k in 11..20 {
        to_step(&mut dm, &mut clock, k);
        assert!(dm.position(&clock) < 3, "step {k}");
    }
}

#[test]
fn chain_on_waits_for_the_pattern_end() {
    let (mut dm, mut clock) = rig();
    dm.set_step(1, 0, 0, 1);
    dm.set_chain(parse_chain("B").unwrap());
    to_step(&mut dm, &mut clock, 5);
    dm.set_chain_on(true);
    to_step(&mut dm, &mut clock, 15);
    assert_eq!(at(&dm, &clock), (0, 15));
    to_step(&mut dm, &mut clock, 16);
    assert_eq!(at(&dm, &clock), (1, 0));
}

#[test]
fn follower_joins_in_place() {
    let (mut dm, mut clock) = rig();
    dm.set_chain(parse_chain("A B").unwrap());
    dm.set_chain_on(true);
    clock.pos = 5.0; // step 20
    dm.poll(&clock, ID);
    assert_eq!(at(&dm, &clock), (1, 4));
}

#[test]
fn no_double_hits_across_a_switch() {
    let (mut dm, mut clock) = rig();
    dm.set_step(0, 0, 15, 1);
    dm.set_step(1, 0, 0, 1);
    let mut got = to_step(&mut dm, &mut clock, 1);
    dm.select(1);
    got.extend(to_step(&mut dm, &mut clock, 20));
    let (mut plain, mut c2) = rig();
    plain.set_shape(0, 32, [0; 6], 4);
    plain.set_step(0, 0, 15, 1);
    plain.set_step(0, 0, 16, 1);
    assert_eq!(got, to_step(&mut plain, &mut c2, 20));
}

fn chained(text: &str) -> (DrumMachine, Clock) {
    let (mut dm, clock) = rig();
    dm.set_step(0, 0, 0, 1);
    dm.set_chain(parse_chain(text).unwrap());
    dm.set_chain_on(true);
    (dm, clock)
}

#[test]
fn shortening_a_chained_pattern_keeps_the_place() {
    let (mut dm, mut clock) = chained("A*3 B");
    to_step(&mut dm, &mut clock, 20); // A, second time, step 4
    dm.set_shape(0, 12, [0; 6], 4);
    to_step(&mut dm, &mut clock, 21);
    assert_eq!(at(&dm, &clock), (0, 5));
    to_step(&mut dm, &mut clock, 28); // rest of that 12, then the third A
    assert_eq!(at(&dm, &clock), (0, 0));
    to_step(&mut dm, &mut clock, 40);
    assert_eq!(at(&dm, &clock), (1, 0));
}

#[test]
fn editing_another_pattern_or_the_chain_keeps_the_place() {
    let (mut dm, mut clock) = chained("A B*4");
    to_step(&mut dm, &mut clock, 36); // B, second time, step 4
    dm.set_shape(0, 32, [0; 6], 4);
    to_step(&mut dm, &mut clock, 37);
    assert_eq!(at(&dm, &clock), (1, 5));
    dm.set_chain(parse_chain("A*2 B*4").unwrap());
    to_step(&mut dm, &mut clock, 38);
    assert_eq!(at(&dm, &clock), (1, 6));
}
