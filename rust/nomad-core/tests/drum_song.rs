use nomad_core::drum_song::{Chain, PATTERNS, Pattern, format_chain, locate, parse_chain};

#[test]
fn chain_text_round_trips() {
    let c = parse_chain("  a*3 f  B*4 ").unwrap();
    assert_eq!(format_chain(&c), "A*3 F B*4");
    assert_eq!(parse_chain("").unwrap().len, 0);
}

#[test]
fn bad_chain_text_is_an_error() {
    let long = "A ".repeat(65);
    for bad in ["I", "A*0", "A*100", "A**2", "AB", "*2", "A*", &long] {
        assert!(parse_chain(bad).is_err(), "{bad}");
    }
}

#[test]
fn locate_walks_lengths_and_repeats() {
    let mut p = [Pattern::default(); PATTERNS];
    p[1].set_shape(6, [0; 6], 3);
    let c = parse_chain("A*2 B").unwrap(); // 16 + 16 + 6 = 38
    assert_eq!(locate(&c, &p, 0), Some((0, 0)));
    assert_eq!(locate(&c, &p, 17), Some((0, 1)));
    assert_eq!(locate(&c, &p, 32), Some((1, 0)));
    assert_eq!(locate(&c, &p, 37), Some((1, 5)));
    assert_eq!(locate(&c, &p, 38), Some((0, 0)));
    assert_eq!(locate(&Chain::default(), &p, 3), None);
}

#[test]
fn short_track_repeats_inside_the_pattern() {
    let mut p = Pattern::default();
    p.steps[4][0] = 1;
    p.set_shape(16, [0, 0, 0, 0, 12, 0], 4);
    assert_eq!((p.level(4, 0), p.level(4, 12), p.level(0, 12)), (1, 1, 0));
}

#[test]
fn shape_is_clamped() {
    let mut p = Pattern::default();
    p.set_shape(0, [40, 0, 0, 0, 0, 0], 7);
    assert_eq!((p.length, p.track_len[0], p.group), (1, 32, 4));
    assert_eq!(p.level(0, 5), 0);
}
