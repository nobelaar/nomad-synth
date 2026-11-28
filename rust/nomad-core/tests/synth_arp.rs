use nomad_core::arp::ArpSetting;
use nomad_core::clock::{Clock, FAR};
use nomad_core::synth::Synth;

const SR: f64 = 48000.0;

fn synth() -> Synth {
    Synth::new(SR, 8)
}
fn running() -> Clock {
    let mut c = Clock::new(SR);
    c.bpm = 120.0;
    c.start();
    c
}
fn bit(s: &Synth, n: u32) -> bool {
    s.held_mask() >> n & 1 == 1
}

#[test]
fn arp_off_keys_sound_directly() {
    let (mut s, c) = (synth(), running());
    s.note_on(60, 0.8, &c);
    assert!(bit(&s, 60));
}

#[test]
fn arp_on_keys_wait_for_the_arp() {
    let (mut s, c) = (synth(), running());
    s.set_arp_enabled(true);
    s.note_on(60, 0.8, &c);
    assert_eq!(s.active_voices(), 0);
    s.poll_sequencer(&c, 1);
    assert!(bit(&s, 60));
}

#[test]
fn arp_and_seq_exclude_each_other() {
    let mut s = synth();
    s.set_seq_enabled(true);
    assert!(s.sequencer.enabled && !s.arp.enabled);
    s.set_arp_enabled(true);
    assert!(s.arp.enabled && !s.sequencer.enabled);
    s.set_seq_enabled(true);
    assert!(s.sequencer.enabled && !s.arp.enabled);
    s.set_seq_enabled(false);
    assert!(!s.sequencer.enabled && !s.arp.enabled);
}

#[test]
fn enabling_with_a_held_key_hands_it_to_the_arp() {
    let (mut s, c) = (synth(), running());
    s.note_on(60, 0.8, &c);
    assert!(bit(&s, 60));
    s.set_arp_enabled(true);
    assert!(!bit(&s, 60), "the key must not stay fixed on");
    s.poll_sequencer(&c, 1);
    assert!(bit(&s, 60), "now it sounds through the arp");
}

#[test]
fn disabling_releases_what_the_arp_sounds() {
    let (mut s, c) = (synth(), running());
    s.set_arp_enabled(true);
    s.note_on(60, 0.8, &c);
    s.poll_sequencer(&c, 1);
    assert!(bit(&s, 60));
    s.set_arp_enabled(false);
    assert_eq!(s.held_mask(), 0);
}

#[test]
fn panic_clears_a_latched_arp() {
    let (mut s, mut c) = (synth(), running());
    s.set_arp_enabled(true);
    s.apply_arp(ArpSetting::Latch(true));
    s.note_on(60, 0.8, &c);
    s.note_off(60, &c);
    s.poll_sequencer(&c, 1);
    assert!(bit(&s, 60), "latched key keeps sounding");
    s.panic();
    assert_eq!(s.held_mask(), 0);
    for _ in 0..6 {
        s.advance_sequencer(6000);
        c.advance(6000);
        s.poll_sequencer(&c, 1);
        assert_eq!(s.held_mask(), 0, "the latch must not survive a panic");
    }
}

#[test]
fn frames_to_event_includes_the_arp() {
    let (mut s, c) = (synth(), running());
    s.set_arp_enabled(true);
    s.note_on(60, 0.8, &c);
    assert!(s.frames_to_event(&c) < FAR);
    let mut idle = synth();
    idle.set_arp_enabled(true);
    assert_eq!(idle.frames_to_event(&Clock::new(SR)), FAR);
}

#[test]
fn apply_arp_routes_every_setting() {
    use nomad_core::arp::ArpMode;
    let mut s = synth();
    s.apply_arp(ArpSetting::Mode(ArpMode::Down));
    s.apply_arp(ArpSetting::Octaves(3));
    s.apply_arp(ArpSetting::Division(0.5));
    s.apply_arp(ArpSetting::Gate(0.8));
    s.apply_arp(ArpSetting::Latch(true));
    s.apply_arp(ArpSetting::Enabled(true));
    let a = &s.arp;
    assert_eq!(a.mode, ArpMode::Down);
    assert_eq!((a.octaves(), a.division(), a.gate()), (3, 0.5, 0.8));
    assert!(a.latch && a.enabled);
}
