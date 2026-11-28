use nomad_core::arp::{ArpMode, Arpeggiator, EXPANDED_MAX, expand, pick};
use nomad_core::clock::{Clock, FAR};
use nomad_core::sequencer::NoteSink;

fn ex(base: &[u8], mode: ArpMode, oct: u8) -> Vec<u8> {
    let mut out = [0u8; EXPANDED_MAX];
    let n = expand(base, mode, oct, &mut out);
    out[..n].to_vec()
}

#[test]
fn up_stacks_octaves_ascending() {
    assert_eq!(
        ex(&[67, 60, 64], ArpMode::Up, 2),
        vec![60, 64, 67, 72, 76, 79]
    );
}
#[test]
fn sorted_modes_dedup_overlapping_octaves() {
    assert_eq!(ex(&[60, 72], ArpMode::Up, 2), vec![60, 72, 84]);
}
#[test]
fn as_played_keeps_press_order_and_stacks_octaves() {
    assert_eq!(
        ex(&[67, 60, 64], ArpMode::AsPlayed, 2),
        vec![67, 60, 64, 79, 72, 76]
    );
}
#[test]
fn notes_above_127_are_dropped_and_can_empty_the_list() {
    assert_eq!(ex(&[120, 127], ArpMode::Up, 2), vec![120, 127]);
    assert!(ex(&[], ArpMode::Up, 4).is_empty());
}
#[test]
fn octaves_are_clamped_to_1_through_4() {
    assert_eq!(ex(&[60], ArpMode::Up, 0), vec![60]);
    assert_eq!(ex(&[60], ArpMode::Up, 9), vec![60, 72, 84, 96]);
}
#[test]
fn pick_up_down_and_as_played() {
    let seq = |m, len| (0..6).map(|i| pick(m, len, i, 0)).collect::<Vec<_>>();
    assert_eq!(seq(ArpMode::Up, 3), [0, 1, 2, 0, 1, 2]);
    assert_eq!(seq(ArpMode::AsPlayed, 3), [0, 1, 2, 0, 1, 2]);
    assert_eq!(seq(ArpMode::Down, 3), [2, 1, 0, 2, 1, 0]);
}
#[test]
fn pick_up_down_bounces_without_repeating_ends() {
    let seq = |len| {
        (0..8)
            .map(|i| pick(ArpMode::UpDown, len, i, 0))
            .collect::<Vec<_>>()
    };
    assert_eq!(seq(3), [0, 1, 2, 1, 0, 1, 2, 1]);
    assert_eq!(seq(2), [0, 1, 0, 1, 0, 1, 0, 1]);
    assert_eq!(seq(1), [0; 8]);
}
#[test]
fn pick_random_uses_the_given_number() {
    assert_eq!(pick(ArpMode::Random, 5, 99, 12), 2);
}
#[test]
fn mode_index_round_trips_and_saturates() {
    for m in ArpMode::ALL {
        assert_eq!(ArpMode::from_index(m.index()), m);
    }
    assert_eq!(ArpMode::from_index(200), ArpMode::AsPlayed);
}

// ---- Arpeggiator -------------------------------------------------------------

#[derive(Default)]
struct Rec(Vec<(bool, i64, f64)>); // (on, note, vel)
impl NoteSink for Rec {
    fn note_on(&mut self, n: i64, v: f64) {
        self.0.push((true, n, v));
    }
    fn note_off(&mut self, n: i64) {
        self.0.push((false, n, 0.0));
    }
}
const SR: f64 = 48000.0;
fn arp() -> Arpeggiator {
    let mut a = Arpeggiator::new(SR);
    a.enabled = true;
    a
}
fn running(bpm: f64) -> Clock {
    let mut c = Clock::new(SR);
    c.bpm = bpm;
    c.start();
    c
}
/// 120 bpm, 1/16: one step = 6000 frames, gate 0.5 = 3000 frames.
fn tick(a: &mut Arpeggiator, c: &mut Clock, s: &mut Rec, frames: i64) {
    a.advance(frames, s);
    c.advance(frames);
    a.poll(c, 1, s);
}
fn ev(s: &Rec) -> Vec<(bool, i64)> {
    s.0.iter().map(|e| (e.0, e.1)).collect()
}
fn hold(a: &mut Arpeggiator, notes: &[i64]) {
    for &n in notes {
        a.key_down(n, 100);
    }
}

#[test]
fn up_walks_held_keys_in_step() {
    let (mut a, mut c, mut s) = (arp(), running(120.0), Rec::default());
    hold(&mut a, &[60, 64, 67]);
    a.poll(&c, 1, &mut s);
    assert_eq!(s.0, vec![(true, 60, 100.0 / 127.0)]);
    assert_eq!(a.frames_to_event(&c), 3000);
    for _ in 0..4 {
        tick(&mut a, &mut c, &mut s, 3000);
    }
    assert_eq!(
        ev(&s),
        [(true, 60), (false, 60), (true, 64), (false, 64), (true, 67)]
    );
}

#[test]
fn velocity_comes_from_the_key() {
    let (mut a, c, mut s) = (arp(), running(120.0), Rec::default());
    a.key_down(61, 0);
    a.poll(&c, 1, &mut s);
    assert_eq!(s.0, vec![(true, 61, 1.0 / 127.0)]);
    let (mut a, c, mut s) = (arp(), running(120.0), Rec::default());
    a.key_down(60, 90);
    a.poll(&c, 1, &mut s);
    assert_eq!(s.0, vec![(true, 60, 90.0 / 127.0)]);
}

#[test]
fn releasing_every_key_silences_immediately_without_latch() {
    let (mut a, c, mut s) = (arp(), running(120.0), Rec::default());
    hold(&mut a, &[60, 64]);
    a.poll(&c, 1, &mut s);
    a.key_up(64, &mut s);
    assert_eq!(ev(&s), [(true, 60)]);
    a.key_up(60, &mut s);
    assert_eq!(ev(&s), [(true, 60), (false, 60)]);
    assert_eq!(a.frames_to_event(&c), FAR);
}

#[test]
fn latch_keeps_arpeggiating_and_new_chord_replaces_old() {
    let (mut a, mut c, mut s) = (arp(), running(120.0), Rec::default());
    a.set_latch_on(true, &mut s);
    a.key_down(60, 100);
    a.poll(&c, 1, &mut s);
    a.key_up(60, &mut s);
    for _ in 0..2 {
        tick(&mut a, &mut c, &mut s, 3000);
    }
    assert_eq!(ev(&s), [(true, 60), (false, 60), (true, 60)]);
    a.key_down(64, 100);
    s.0.clear();
    for _ in 0..8 {
        tick(&mut a, &mut c, &mut s, 3000);
    }
    let ons: Vec<i64> = s.0.iter().filter(|e| e.0).map(|e| e.1).collect();
    assert!(!ons.is_empty() && ons.iter().all(|&n| n == 64), "{ons:?}");
}

#[test]
fn turning_latch_off_with_no_keys_down_stops_it() {
    let (mut a, mut c, mut s) = (arp(), running(120.0), Rec::default());
    a.set_latch_on(true, &mut s);
    a.key_down(60, 100);
    a.poll(&c, 1, &mut s);
    a.key_up(60, &mut s);
    a.set_latch_on(false, &mut s);
    assert_eq!(ev(&s), [(true, 60), (false, 60)]);
    for _ in 0..6 {
        tick(&mut a, &mut c, &mut s, 3000);
    }
    assert_eq!(s.0.len(), 2, "no further events");
}

#[test]
fn keys_beyond_limits_are_ignored() {
    let play = |hostile: bool| {
        let (mut a, mut c, mut s) = (arp(), running(120.0), Rec::default());
        for n in 40..=55 {
            a.key_down(n, 100);
        }
        if hostile {
            a.key_down(56, 100); // the 17th distinct key
            a.key_down(128, 100);
            a.key_down(-1, 100);
        }
        a.poll(&c, 1, &mut s);
        for _ in 0..40 {
            tick(&mut a, &mut c, &mut s, 3000);
        }
        ev(&s)
    };
    let base = play(false);
    assert_eq!(base, play(true));
    assert!(base.iter().all(|&(_, n)| (40..=55).contains(&n)));
}

#[test]
fn settings_are_clamped() {
    let mut a = Arpeggiator::new(SR);
    a.set_gate(f64::NAN);
    assert_eq!(a.gate(), 0.5);
    a.set_gate(2.0);
    assert_eq!(a.gate(), 1.0);
    a.set_gate(0.0);
    assert_eq!(a.gate(), 0.05);
    a.set_octaves(0);
    assert_eq!(a.octaves(), 1);
    a.set_octaves(9);
    assert_eq!(a.octaves(), 4);
    a.set_division(0.3);
    assert_eq!(a.division(), 0.25);
    a.set_division(2.0);
    a.set_division(f64::NAN);
    assert_eq!(a.division(), 2.0);
}

#[test]
fn changing_settings_while_running_never_repeats_or_panics() {
    let (mut a, mut c, mut s) = (arp(), running(120.0), Rec::default());
    hold(&mut a, &[60, 64, 67]);
    a.poll(&c, 1, &mut s);
    for mode in ArpMode::ALL {
        for oct in 1..=4 {
            for div in [0.25, 0.5, 1.0, 2.0, 4.0] {
                for gate in [0.05, 0.5, 1.0] {
                    a.mode = mode;
                    a.set_octaves(oct);
                    a.set_division(div);
                    a.set_gate(gate);
                    tick(&mut a, &mut c, &mut s, 1000);
                }
            }
        }
    }
    let mut sounding: Option<i64> = None;
    for &(on, n) in &ev(&s) {
        if on {
            assert_eq!(sounding, None, "note_on while {sounding:?} still sounds");
            sounding = Some(n);
        } else {
            assert_eq!(sounding, Some(n));
            sounding = None;
        }
    }
    assert!(s.0.iter().any(|e| e.0));
}

#[test]
fn disabled_arp_plays_nothing_and_release_clears_everything() {
    let (mut a, mut c, mut s) = (Arpeggiator::new(SR), running(120.0), Rec::default());
    hold(&mut a, &[60]);
    a.poll(&c, 1, &mut s);
    assert!(s.0.is_empty());
    a.enabled = true;
    a.poll(&c, 1, &mut s);
    assert!(s.0.is_empty(), "keys pressed while disabled are forgotten");
    a.key_down(60, 100);
    tick(&mut a, &mut c, &mut s, 6000);
    assert_eq!(ev(&s), [(true, 60)]);
    a.release(&mut s);
    assert_eq!(ev(&s), [(true, 60), (false, 60)]);
    s.0.clear();
    a.key_down(64, 100);
    for _ in 0..4 {
        tick(&mut a, &mut c, &mut s, 6000);
    }
    let ons: Vec<i64> = s.0.iter().filter(|e| e.0).map(|e| e.1).collect();
    assert!(!ons.is_empty() && ons.iter().all(|&n| n == 64), "{ons:?}");
}

#[test]
fn random_mode_is_deterministic_per_instance() {
    let run = || {
        let (mut a, mut c, mut s) = (arp(), running(120.0), Rec::default());
        a.mode = ArpMode::Random;
        hold(&mut a, &[60, 64, 67, 71]);
        a.poll(&c, 1, &mut s);
        for _ in 0..40 {
            tick(&mut a, &mut c, &mut s, 3000);
        }
        ev(&s)
    };
    assert_eq!(run(), run());
}

// ---- fallback clock (transport stopped) ---------------------------------------

fn stopped(bpm: f64) -> Clock {
    let mut c = Clock::new(SR);
    c.bpm = bpm;
    c
}

/// Never two `note_on` in a row, every `note_off` matches the sounding note.
fn assert_alternates(s: &Rec) {
    let mut sounding: Option<i64> = None;
    for &(on, n) in &ev(s) {
        if on {
            assert_eq!(sounding, None, "note_on while {sounding:?} still sounds");
            sounding = Some(n);
        } else {
            assert_eq!(sounding, Some(n));
            sounding = None;
        }
    }
}

#[test]
fn stopped_transport_still_plays() {
    let (mut a, c, mut s) = (arp(), stopped(120.0), Rec::default());
    a.key_down(60, 100);
    a.poll(&c, 1, &mut s);
    assert_eq!(ev(&s), [(true, 60)]);
    assert_eq!(a.frames_to_event(&c), 3000);
    a.advance(3000, &mut s);
    assert_eq!(ev(&s), [(true, 60), (false, 60)]);
    assert_eq!(a.frames_to_event(&c), 3000);
    a.advance(3000, &mut s);
    a.poll(&c, 1, &mut s);
    assert_eq!(ev(&s), [(true, 60), (false, 60), (true, 60)]);
}

#[test]
fn fallback_clock_follows_the_synth_tempo() {
    let (mut a, c, mut s) = (arp(), stopped(60.0), Rec::default());
    a.key_down(60, 100);
    a.poll(&c, 1, &mut s);
    assert_eq!(a.frames_to_event(&c), 6000);
}

#[test]
fn fallback_stops_when_no_keys() {
    let (mut a, c, mut s) = (arp(), stopped(120.0), Rec::default());
    a.key_down(60, 100);
    a.poll(&c, 1, &mut s);
    a.key_up(60, &mut s);
    assert_eq!(ev(&s), [(true, 60), (false, 60)]);
    assert_eq!(a.frames_to_event(&c), FAR);
    for _ in 0..100 {
        a.advance(1000, &mut s);
        a.poll(&c, 1, &mut s);
    }
    assert_eq!(s.0.len(), 2, "no further events");
    assert_eq!(a.frames_to_event(&c), FAR);
}

#[test]
fn idle_stopped_arp_emits_nothing() {
    let (mut a, c, mut s) = (arp(), stopped(120.0), Rec::default());
    a.poll(&c, 1, &mut s);
    a.advance(48000, &mut s);
    a.poll(&c, 1, &mut s);
    assert!(s.0.is_empty());
    assert_eq!(a.frames_to_event(&c), FAR);
}

#[test]
fn hitting_play_with_a_note_sounding_does_not_double_fire_or_hang() {
    let (mut a, st, mut s) = (arp(), stopped(120.0), Rec::default());
    a.key_down(60, 100);
    a.poll(&st, 1, &mut s);
    a.advance(1000, &mut s); // gate has 2000 frames left
    let mut c = running(120.0);
    a.poll(&c, 1, &mut s);
    assert_eq!(
        ev(&s),
        [(true, 60)],
        "joining mid-step waits for the next boundary"
    );
    tick(&mut a, &mut c, &mut s, 2000);
    assert_eq!(ev(&s), [(true, 60), (false, 60)]);
    tick(&mut a, &mut c, &mut s, 4000);
    assert_eq!(ev(&s), [(true, 60), (false, 60), (true, 60)]);
    assert_alternates(&s);
}

#[test]
fn stopping_play_hands_back_to_the_fallback() {
    let (mut a, c, mut s) = (arp(), running(120.0), Rec::default());
    hold(&mut a, &[60, 64]);
    a.poll(&c, 1, &mut s);
    let ons_before = s.0.iter().filter(|e| e.0).count();
    let st = stopped(120.0);
    for _ in 0..12 {
        a.advance(3000, &mut s);
        a.poll(&st, 1, &mut s);
    }
    assert!(
        s.0.iter().filter(|e| e.0).count() > ons_before,
        "fallback plays on"
    );
    assert_alternates(&s);
}

// ---- final-review fixes ---------------------------------------------------------

#[test]
fn raising_the_division_live_does_not_silence_the_arp() {
    let (mut a, mut c, mut s) = (arp(), running(120.0), Rec::default());
    hold(&mut a, &[60, 64]);
    a.poll(&c, 1, &mut s);
    for _ in 0..960 {
        tick(&mut a, &mut c, &mut s, 3000); // 60 s at 1/16
    }
    a.set_division(1.0);
    s.0.clear();
    for _ in 0..320 {
        tick(&mut a, &mut c, &mut s, 3000); // 20 s = 40 beats
    }
    let ons = s.0.iter().filter(|e| e.0).count();
    assert!(ons >= 30, "only {ons} notes in 20 s after raising DIV");
}

#[test]
fn octave_copies_keep_the_velocity_of_the_pressed_key() {
    let (mut a, mut c, mut s) = (arp(), running(120.0), Rec::default());
    a.set_octaves(2);
    a.key_down(60, 20);
    a.poll(&c, 1, &mut s);
    for _ in 0..3 {
        tick(&mut a, &mut c, &mut s, 3000);
    }
    let ons: Vec<(i64, f64)> = s.0.iter().filter(|e| e.0).map(|e| (e.1, e.2)).collect();
    assert_eq!(ons, [(60, 20.0 / 127.0), (72, 20.0 / 127.0)]);
}

#[test]
fn stopping_play_silences_a_latched_arp_with_no_keys_down() {
    let (mut a, mut c, mut s) = (arp(), running(120.0), Rec::default());
    a.set_latch_on(true, &mut s);
    a.key_down(60, 100);
    a.poll(&c, 1, &mut s);
    a.key_up(60, &mut s);
    tick(&mut a, &mut c, &mut s, 3000);
    let st = stopped(120.0);
    a.poll(&st, 1, &mut s);
    s.0.clear();
    for _ in 0..40 {
        a.advance(3000, &mut s);
        a.poll(&st, 1, &mut s);
    }
    assert!(
        s.0.iter().all(|e| !e.0),
        "no note_on after STOP: {:?}",
        ev(&s)
    );
    assert_eq!(a.frames_to_event(&st), FAR);
    assert_alternates(&s);
}

#[test]
fn stopping_play_with_keys_still_down_keeps_the_fallback() {
    let (mut a, c, mut s) = (arp(), running(120.0), Rec::default());
    a.key_down(60, 100);
    a.poll(&c, 1, &mut s);
    let st = stopped(120.0);
    a.poll(&st, 1, &mut s);
    s.0.clear();
    for _ in 0..12 {
        a.advance(3000, &mut s);
        a.poll(&st, 1, &mut s);
    }
    assert!(
        s.0.iter().any(|e| e.0),
        "held key keeps arpeggiating on the fallback"
    );
}
