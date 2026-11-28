//! Arpeggiator: walks the held keys in step with the clock. Pure note-sequence
//! functions first; the stateful `Arpeggiator` builds on them.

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
