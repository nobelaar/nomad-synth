use nomad_core::arp::{ArpMode, EXPANDED_MAX, expand, pick};

fn ex(base: &[u8], mode: ArpMode, oct: u8) -> Vec<u8> {
    let mut out = [0u8; EXPANDED_MAX];
    let n = expand(base, mode, oct, &mut out);
    out[..n].to_vec()
}

#[test]
fn up_stacks_octaves_ascending() {
    assert_eq!(ex(&[67, 60, 64], ArpMode::Up, 2), vec![60, 64, 67, 72, 76, 79]);
}
#[test]
fn sorted_modes_dedup_overlapping_octaves() {
    assert_eq!(ex(&[60, 72], ArpMode::Up, 2), vec![60, 72, 84]);
}
#[test]
fn as_played_keeps_press_order_and_stacks_octaves() {
    assert_eq!(ex(&[67, 60, 64], ArpMode::AsPlayed, 2), vec![67, 60, 64, 79, 72, 76]);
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
    let seq = |len| (0..8).map(|i| pick(ArpMode::UpDown, len, i, 0)).collect::<Vec<_>>();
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
