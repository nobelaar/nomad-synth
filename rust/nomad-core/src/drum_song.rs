//! A drum machine's song: eight patterns, the chain that orders them and the
//! pure "chain step -> (pattern, step)" function. Plain fixed-size data, so it
//! travels to the audio thread and back without allocating there.

pub const PATTERNS: usize = 8;
pub const DRUM_STEPS: usize = 32;
pub const CHAIN_MAX: usize = 64;
pub const DRUM_TRACKS: usize = 6;
const MAX_REPS: u8 = 99;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pattern {
    /// Levels per track: 0 off, 1 normal, 2 accent.
    pub steps: [[u8; DRUM_STEPS]; DRUM_TRACKS],
    pub length: u8,
    /// A track's own shorter loop; 0 = the pattern's length.
    pub track_len: [u8; DRUM_TRACKS],
    /// Visual grouping only: 3 or 4 steps.
    pub group: u8,
}

impl Default for Pattern {
    fn default() -> Self {
        Pattern {
            steps: [[0; DRUM_STEPS]; DRUM_TRACKS],
            length: 16,
            track_len: [0; DRUM_TRACKS],
            group: 4,
        }
    }
}

impl Pattern {
    pub fn set_shape(&mut self, length: u8, track_len: [u8; DRUM_TRACKS], group: u8) {
        self.length = length.clamp(1, DRUM_STEPS as u8);
        self.track_len = track_len.map(|n| n.min(DRUM_STEPS as u8));
        self.group = if group == 3 { 3 } else { 4 };
    }

    /// How many steps `track` loops over.
    pub fn len_of(&self, track: usize) -> usize {
        let own = self.track_len[track];
        usize::from(if own == 0 {
            self.length
        } else {
            own.min(self.length)
        })
        .max(1)
    }

    pub fn level(&self, track: usize, local: usize) -> u8 {
        self.steps[track][local % self.len_of(track)]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChainEntry {
    pub slot: u8,
    pub reps: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chain {
    pub entries: [ChainEntry; CHAIN_MAX],
    pub len: u8,
}

impl Default for Chain {
    fn default() -> Self {
        Chain {
            entries: [ChainEntry::default(); CHAIN_MAX],
            len: 0,
        }
    }
}

impl Chain {
    pub fn entries(&self) -> &[ChainEntry] {
        &self.entries[..usize::from(self.len).min(CHAIN_MAX)]
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrumSong {
    pub patterns: [Pattern; PATTERNS],
    pub chain: Chain,
    pub chain_on: bool,
}

/// `A`..`H` of a slot index.
pub fn slot_letter(slot: u8) -> char {
    char::from(b'A' + slot.min(PATTERNS as u8 - 1))
}

/// Slot index of a single letter `A`..`H` (either case).
pub fn slot_index(text: &str) -> Option<u8> {
    match text.as_bytes() {
        [c] => {
            let i = c.to_ascii_uppercase().checked_sub(b'A')?;
            (usize::from(i) < PATTERNS).then_some(i)
        }
        _ => None,
    }
}

/// `A*3 F B*4`: letters with an optional repeat count, separated by spaces.
pub fn parse_chain(text: &str) -> Result<Chain, String> {
    let mut chain = Chain::default();
    for word in text.split_whitespace() {
        let (letter, reps) = match word.split_once('*') {
            Some((l, n)) => (l, n.parse::<u8>().ok()),
            None => (word, Some(1)),
        };
        let (Some(slot), Some(reps @ 1..=MAX_REPS)) = (slot_index(letter), reps) else {
            return Err(format!("no se entiende \"{word}\": usá A-H y *1 a *99"));
        };
        let n = usize::from(chain.len);
        if n == CHAIN_MAX {
            return Err(format!("la cadena admite hasta {CHAIN_MAX} entradas"));
        }
        chain.entries[n] = ChainEntry { slot, reps };
        chain.len += 1;
    }
    Ok(chain)
}

pub fn format_chain(chain: &Chain) -> String {
    let words: Vec<String> = chain
        .entries()
        .iter()
        .map(|e| match e.reps {
            1 => slot_letter(e.slot).to_string(),
            n => format!("{}*{n}", slot_letter(e.slot)),
        })
        .collect();
    words.join(" ")
}

/// Where step `k`, counted from the chain's start, falls: (entry, repeat, step
/// inside the pattern). `None` for an empty chain.
pub fn place(chain: &Chain, patterns: &[Pattern; PATTERNS], k: i64) -> Option<(usize, i64, usize)> {
    let total: i64 = chain.entries().iter().map(|e| span(patterns, e).1).sum();
    if total == 0 {
        return None;
    }
    let mut r = k.rem_euclid(total);
    for (i, e) in chain.entries().iter().enumerate() {
        let (len, all) = span(patterns, e);
        if r < all {
            return Some((i, r / len, (r % len) as usize));
        }
        r -= all;
    }
    None
}

/// The step of `place`'s position in a chain that may have changed since: a missing
/// entry or repeat falls on the last one, a step past a shorter pattern wraps.
pub fn step_of(
    chain: &Chain,
    patterns: &[Pattern; PATTERNS],
    (entry, rep, local): (usize, i64, usize),
) -> Option<i64> {
    let entries = chain.entries();
    let i = entry.min(entries.len().checked_sub(1)?);
    let before: i64 = entries[..i].iter().map(|e| span(patterns, e).1).sum();
    let (len, _) = span(patterns, &entries[i]);
    let rep = rep.min(i64::from(entries[i].reps) - 1).max(0);
    Some(before + rep * len + local as i64 % len)
}

/// (steps of the entry's pattern, steps of all its repeats).
fn span(patterns: &[Pattern; PATTERNS], e: &ChainEntry) -> (i64, i64) {
    let len = i64::from(patterns[usize::from(e.slot) % PATTERNS].length.max(1));
    (len, len * i64::from(e.reps))
}

/// Step `k`, counted from the chain's start -> (slot, step inside the pattern).
/// `None` for an empty chain.
pub fn locate(chain: &Chain, patterns: &[Pattern; PATTERNS], k: i64) -> Option<(u8, usize)> {
    place(chain, patterns, k).map(|(i, _, local)| (chain.entries[i].slot % PATTERNS as u8, local))
}
