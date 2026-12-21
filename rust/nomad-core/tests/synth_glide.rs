use nomad_core::clock::Clock;
use nomad_core::params::pid;
use nomad_core::synth::Synth;

const SR: f64 = 48000.0;

fn block(s: &mut Synth, n: usize) -> Vec<f64> {
    let mut out = vec![0.0; n];
    for ch in out.chunks_mut(64) {
        s.render_block(ch);
    }
    out
}

/// Rising zero crossings in the first 50 ms of the second note.
fn crossings(poly: f64, glide: f64) -> usize {
    let (mut s, c) = (Synth::new(SR, 8), Clock::new(SR));
    s.set_param(pid::POLYPHONY, poly);
    s.set_param(pid::GLIDE, glide);
    s.set_param(pid::AMP_RELEASE, 5.0);
    s.note_on(60, 0.8, &c);
    block(&mut s, 24000);
    s.note_off(60, &c);
    block(&mut s, 24000);
    s.note_on(72, 0.8, &c);
    let x = block(&mut s, 2400);
    x.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count()
}

#[test]
fn glide_works_with_several_voices() {
    let jump = crossings(8.0, 0.0);
    let slid = crossings(8.0, 800.0);
    assert!(slid * 10 < jump * 8, "poly 8: glide {slid} vs none {jump}");
}

#[test]
fn glide_works_in_mono_too() {
    let jump = crossings(1.0, 0.0);
    let slid = crossings(1.0, 800.0);
    assert!(slid * 10 < jump * 8, "poly 1: glide {slid} vs none {jump}");
}
