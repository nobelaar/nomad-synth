# Arpegiador por synth Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Un arpegiador por synth (5 modos, 1 a 4 octavas, división, gate, latch) sincronizado al clock de audio, con clock de respaldo cuando el transporte está parado, controlable desde GUI y MCP.

**Architecture:** Módulo nuevo `nomad-core/src/arp.rs`, hermano de `StepSequencer` y con su mismo protocolo (`poll` / `frames_to_event` / `advance` sobre un `NoteSink`). `Synth` enruta las teclas al arp cuando está prendido y lo engancha a los hooks del secuenciador, así que `engine.rs` no cambia salvo la escritura al mirror. Un `Command::Arp` único lleva los seis ajustes.

**Tech Stack:** Rust (workspace en `rust/`: `nomad-core`, `nomad-runtime`, `nomad-app`), egui, tests con `cargo test`.

**Spec:** `docs/superpowers/specs/2026-11-28-arpeggiator-design.md`

Todos los comandos se corren desde `/home/imn0p/synth-lab/rust`.

## Global Constraints

- Sin alocar ni bloquear en el hilo de audio: arrays de tamaño fijo, `NumpyRng` se crea en `Arpeggiator::new`.
- Solo Rust; no se toca `nomad/` (Python).
- El formato de presets no cambia; el arp no se guarda en presets.
- Divisiones permitidas: las de `sequencer::DIVISIONS` (`[0.25, 0.5, 1.0, 2.0, 4.0]`), vía `snap_division`. Sin swing.
- Gate en `0.05..=1.0`, no finito → `0.5` (igual que `StepSequencer::set_gate`). Octavas `1..=4`.
- Arp y secuenciador son mutuamente excluyentes por synth.
- La UI y el MCP solo mandan `Command::*` y leen el mirror.
- Nada de notas colgadas al apagar, parar, hacer panic o cerrar el instrumento.

## Review Focus

Cada línea tiene su test en la tarea indicada.

1. Transporte parado y sin teclas: no hay eventos ni notas, y el clock de respaldo queda parado (`frames_to_event == FAR`). Tarea 3.
2. Pasar de clock de respaldo a PLAY (y al revés) con la nota sonando: sin doble disparo y sin nota colgada. Tarea 3.
3. Latch + `panic`/apagar el arp: nada sigue arpegiando ni sonando. Tareas 2 y 4.
4. Cambiar modo, octavas, división o gate con el arp sonando: sin pánico ni paso repetido. Tarea 2.
5. Más de 16 teclas, notas fuera de `0..=127`, velocity 0 y ajustes no finitos: se saturan o se ignoran sin romper. Tareas 2 y 5.
6. Prender el arp con una tecla ya apretada no la deja sonando fija. Tarea 4.

---

### Task 1: Modos y secuencia pura (`arp.rs`)

**Files:**
- Create: `nomad-core/src/arp.rs`
- Modify: `nomad-core/src/lib.rs` (agregar `pub mod arp;` en orden alfabético)
- Test: `nomad-core/tests/arp.rs`

**Interfaces:**
- Produces (todo `pub` en `nomad_core::arp`):
  - `pub const MAX_KEYS: usize = 16;`
  - `pub const EXPANDED_MAX: usize = MAX_KEYS * 4;`
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum ArpMode { Up, Down, UpDown, Random, AsPlayed }` con `pub const ALL: [ArpMode; 5]` (en ese orden), `pub fn index(self) -> u8` y `pub fn from_index(i: u8) -> ArpMode` (fuera de rango satura al último).
  - `pub fn expand(base: &[u8], mode: ArpMode, octaves: u8, out: &mut [u8; EXPANDED_MAX]) -> usize`
  - `pub fn pick(mode: ArpMode, len: usize, i: u64, rnd: u64) -> usize`

- [ ] **Step 1: Crear la rama y commitear el diseño**

```bash
git switch -c feat/arpeggiator
git add docs/superpowers/specs/2026-11-28-arpeggiator-design.md docs/superpowers/plans/2026-11-28-arpeggiator.md
git commit -m "docs(arp): arpeggiator design and plan"
```

- [ ] **Step 2: Escribir los tests que fallan** en `nomad-core/tests/arp.rs`

```rust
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
```

- [ ] **Step 3: Verificar que fallan**

Run: `cargo test -p nomad-core --test arp`
Expected: error de compilación (`unresolved import nomad_core::arp`).

- [ ] **Step 4: Implementar `arp.rs` con `ArpMode`, `expand` y `pick`**

`expand`: clampea `octaves` a `1..=4`; escribe cada nota de `base` + `12 × oct` (oct-major, luego orden de `base`) saltando las que pasan de 127; para todo modo menos `AsPlayed` ordena ascendente y quita duplicados (insertion sort sobre el slice, sin alocar). Devuelve el largo. `pick` con `len == 0` devuelve 0. `Random` = `rnd % len`; `UpDown` con `len == 1` = 0, si no período `2*len-2`.

- [ ] **Step 5: Verificar que pasan**

Run: `cargo test -p nomad-core --test arp`
Expected: 9 passed.

- [ ] **Step 6: Commit**

```bash
git add nomad-core/src/arp.rs nomad-core/src/lib.rs nomad-core/tests/arp.rs
git commit -m "feat(arp): modes and pure note-sequence functions"
```

---

### Task 2: `Arpeggiator` con transporte corriendo

**Files:**
- Modify: `nomad-core/src/arp.rs`
- Test: `nomad-core/tests/arp.rs`

**Interfaces:**
- Consumes: `Clock`, `StepGrid`, `StepTracker`, `FAR` (`clock.rs`); `NoteSink`, `NONE`, `snap_division` (`sequencer.rs`); `NumpyRng` (`rng.rs`: `new(seed: u64)`, `next_u64(&mut self) -> u64`); `expand`, `pick` (Tarea 1).
- Produces:
  - `#[derive(Clone, Copy, Debug, PartialEq)] pub enum ArpSetting { Enabled(bool), Mode(ArpMode), Octaves(u8), Division(f64), Gate(f64), Latch(bool) }`
  - `pub struct Arpeggiator { pub enabled: bool, pub mode: ArpMode, pub latch: bool, ... }`
  - `Arpeggiator::new(sample_rate: f64) -> Arpeggiator` — defaults: apagado, `Up`, 1 octava, división `0.25`, gate `0.5`, sin latch.
  - `octaves(&self) -> u8`, `set_octaves(&mut self, u8)` (clamp `1..=4`).
  - `gate(&self) -> f64`, `set_gate(&mut self, f64)`; `division(&self) -> f64`, `set_division(&mut self, f64)` (`snap_division`, no finito se ignora).
  - `key_down(&mut self, note: i64, vel: i64)`; `key_up(&mut self, note: i64, sink: &mut impl NoteSink)`.
  - `set_latch_on(&mut self, on: bool, sink: &mut impl NoteSink)` (apagar colapsa el conjunto a las teclas físicas).
  - `poll(&mut self, clock: &Clock, clock_id: u64, sink: &mut impl NoteSink)`; `frames_to_event(&self, clock: &Clock) -> i64`; `advance(&mut self, n: i64, sink: &mut impl NoteSink)`; `release(&mut self, sink: &mut impl NoteSink)`.

Estado interno: `down: u128`, `set: u128`, `order: [u8; MAX_KEYS]` + `n_order`, `vel: [u8; 128]`, `idx: u64`, `cur: u8` (`NONE` = nada sonando), `left: i64` (frames al apagado, `FAR` si nada suena), `tracker: StepTracker`, `grid: StepGrid::new(0.25, 1, 0.0)`, `rng: NumpyRng`.

Reglas (de la spec):
- `key_down` ignora notas fuera de `0..=127` y, si `set` ya tiene `MAX_KEYS` notas distintas, las nuevas. Velocity se satura a `1..=127`. Con latch y `down == 0` se vacía `set` y `order` antes de agregar. Si `set` estaba vacío, `idx = 0`. `order` guarda el orden de pulsación de las notas de `set`.
- `key_up` saca la nota de `down`; sin latch también de `set` y `order`; si `set` queda vacío apaga la nota que suena.
- `poll` con `enabled == false` hace `release` y vuelve. Con `enabled`, cuando el tracker devuelve un paso: apaga la nota previa, y si `expand` da largo > 0 toca `pick(mode, len, idx, rng.next_u64())` con la velocity de esa tecla (`vel[note] / 127.0`), agenda `left = max(1, gate × step_beats × 60 × sr / bpm)` e incrementa `idx`. Con el clock parado no dispara.
- Sin latch, `set == down`.

- [ ] **Step 1: Escribir los tests que fallan** en `nomad-core/tests/arp.rs`. Helper común:

```rust
use nomad_core::arp::{ArpSetting, Arpeggiator};
use nomad_core::clock::{Clock, FAR};
use nomad_core::sequencer::NoteSink;

#[derive(Default)]
struct Rec(Vec<(bool, i64, f64)>); // (on, note, vel)
impl NoteSink for Rec {
    fn note_on(&mut self, n: i64, v: f64) { self.0.push((true, n, v)); }
    fn note_off(&mut self, n: i64) { self.0.push((false, n, 0.0)); }
}
const SR: f64 = 48000.0;
fn arp() -> Arpeggiator { let mut a = Arpeggiator::new(SR); a.enabled = true; a }
fn running(bpm: f64) -> Clock { let mut c = Clock::new(SR); c.bpm = bpm; c.start(); c }
/// 120 bpm, 1/16: un paso = 6000 frames, gate 0.5 = 3000 frames.
fn tick(a: &mut Arpeggiator, c: &mut Clock, s: &mut Rec, frames: i64) {
    a.advance(frames, s); c.advance(frames); a.poll(c, 1, s);
}
```

Tests (nombre → aserciones):
- `up_walks_held_keys_in_step`: teclas 60, 64, 67 abajo; `poll` en `running(120.0)` → `s.0 == [(true,60,v)]` (con `v = 100.0/127.0` si se usó `key_down(n, 100)`); `frames_to_event == 3000`; `tick(3000)` → suma `(false,60)`; `tick(3000)` → `(true,64)`; seguir y esperar la secuencia on60, off60, on64, off64, on67.
- `velocity_comes_from_the_key`: `key_down(60, 90)` → primer `note_on` con vel `90.0/127.0`; `key_down(61, 0)` guarda velocity 1.
- `releasing_every_key_silences_immediately_without_latch`: con una nota sonando, `key_up` de todas → `(false, nota)` en el acto y `frames_to_event == FAR`.
- `latch_keeps_arpeggiating_and_new_chord_replaces_old`: latch, `key_down(60)`, `key_up(60)` → sigue sonando 60 en los pasos siguientes; `key_down(64)` → desde ahí solo suena 64 (60 ya no aparece).
- `turning_latch_off_with_no_keys_down_stops_it`: latch, `key_down(60)`, `key_up(60)`, `set_latch_on(false, s)` → `(false, 60)` y no hay más `note_on` en los pasos siguientes.
- `keys_beyond_limits_are_ignored`: 17 notas distintas → solo 16 participan; `key_down(128, 100)` y `key_down(-1, 100)` no cambian nada.
- `settings_are_clamped`: `set_gate(f64::NAN) == 0.5`, `set_gate(2.0) == 1.0`, `set_gate(0.0) == 0.05`; `set_octaves(0) == 1`, `set_octaves(9) == 4`; `set_division(0.3) == 0.25`; `set_division(f64::NAN)` no cambia la división.
- `changing_settings_while_running_never_repeats_or_panics`: con teclas abajo y nota sonando, recorrer todos los modos, octavas `1..=4`, divisiones y gates, un `tick(1000)` entre cambios; cada `note_on` va precedido de su `note_off` y nunca hay dos `note_on` seguidos sin `off`.
- `disabled_arp_plays_nothing_and_release_clears_everything`: `enabled = false` con teclas → `poll` sin eventos; con arp sonando `release` emite el `off`, y luego `key_down` + `poll` con `enabled = true` empieza de cero (sin latch fantasma).
- `random_mode_is_deterministic_per_instance`: dos `Arpeggiator::new` iguales, mismas teclas y ticks → misma secuencia.

- [ ] **Step 2: Verificar que fallan**

Run: `cargo test -p nomad-core --test arp`
Expected: error de compilación (`Arpeggiator` no definido).

- [ ] **Step 3: Implementar `ArpSetting` y `Arpeggiator`** según las reglas de arriba. `frames_to_event` = `min(left, tracker.frames_to_event(&grid, clock))` cuando `enabled` y hay `set`; si no, `left` (que es `FAR` cuando nada suena). Seed fija del `NumpyRng` (cualquier constante, por ejemplo `0xA4B`).

- [ ] **Step 4: Verificar que pasan**

Run: `cargo test -p nomad-core --test arp`
Expected: todos pasan (los 9 de la tarea 1 y los nuevos).

- [ ] **Step 5: Commit**

```bash
git add nomad-core/src/arp.rs nomad-core/tests/arp.rs
git commit -m "feat(arp): Arpeggiator state machine on a running clock"
```

---

### Task 3: Clock de respaldo con el transporte parado

**Files:**
- Modify: `nomad-core/src/arp.rs`
- Test: `nomad-core/tests/arp.rs`

**Interfaces:**
- Consumes: `Arpeggiator` y los helpers de test de la Tarea 2.
- Produces: mismo API; cambia el comportamiento de `poll`, `frames_to_event` y `advance` cuando `clock.running == false`.

Comportamiento: el arp tiene un `free: Clock` y una constante `FREE_ID: u64 = u64::MAX` como `clock_id` del tracker. En `poll`: si `clock.running`, `free.stop()` y se usa `(clock, clock_id)`; si no, `free.bpm = clock.bpm`, `free.start()` cuando `set != 0` y no corre, `free.stop()` cuando `set == 0`, y se usa `(&free, FREE_ID)`. `frames_to_event(&self, clock)` con transporte parado calcula sobre una copia de `free` con `bpm = clock.bpm` (sin mutar). `advance(n, sink)` también avanza `free` (que solo se mueve si corre).

- [ ] **Step 1: Escribir los tests que fallan** en `nomad-core/tests/arp.rs` (con `stopped = || { let mut c = Clock::new(SR); c.bpm = 120.0; c }`):
- `stopped_transport_still_plays`: `key_down(60, 100)`, `poll(&stopped, 1, s)` → `(true,60,_)` en el acto; `frames_to_event(&stopped) == 3000`; `advance(3000, s)` → `(false,60,_)`; `frames_to_event(&stopped) == 3000`; `advance(3000, s)` + `poll` → otro `(true,60,_)`.
- `fallback_clock_follows_the_synth_tempo`: igual pero con `stopped.bpm = 60.0` → `frames_to_event == 6000`.
- `fallback_stops_when_no_keys`: tras `key_up` de todas, `frames_to_event(&stopped) == FAR` y `poll` no emite nada en 100000 frames de `advance`.
- `idle_stopped_arp_emits_nothing`: sin teclas, `poll` + `advance(48000)` → `s.0.is_empty()`.
- `hitting_play_with_a_note_sounding_does_not_double_fire_or_hang`: nota sonando con respaldo; `poll` con `running(120.0)` en `pos = 0`: no hay `note_on` nuevo; avanzar el clock hasta el próximo borde (6000 frames) → un solo `note_on`; la nota anterior recibió su `off` por gate. Al final `Rec` queda balanceado (cada `on` tiene su `off` salvo el último).
- `stopping_play_hands_back_to_the_fallback`: con transporte corriendo y teclas abajo, pasar a `stopped` → vuelve a sonar sin quedar colgada ninguna nota.

- [ ] **Step 2: Verificar que fallan**

Run: `cargo test -p nomad-core --test arp -- stopped fallback idle hitting`
Expected: FAIL (con el transporte parado no suena nada).

- [ ] **Step 3: Implementar el clock de respaldo** según el comportamiento de arriba.

- [ ] **Step 4: Verificar que todo `arp` pasa**

Run: `cargo test -p nomad-core --test arp`
Expected: todos pasan.

- [ ] **Step 5: Commit**

```bash
git add nomad-core/src/arp.rs nomad-core/tests/arp.rs
git commit -m "feat(arp): fallback clock when the transport is stopped"
```

---

### Task 4: Integración en `Synth` (teclas, exclusión, panic, hooks)

**Files:**
- Modify: `nomad-core/src/synth.rs` (`note_on`, `note_off`, `panic`, `poll_sequencer`, `frames_to_event`, `advance_sequencer`; campo `pub arp`)
- Modify: `nomad-runtime/src/core.rs:324-328` (arm de `SeqEnabled` usa `set_seq_enabled`)
- Test: `nomad-core/tests/synth_arp.rs`

**Interfaces:**
- Consumes: `Arpeggiator`, `ArpSetting` (Tareas 2 y 3).
- Produces:
  - `Synth.arp: Arpeggiator` (público, como `sequencer`).
  - `Synth::set_arp_enabled(&mut self, on: bool)` y `Synth::set_seq_enabled(&mut self, on: bool)`: prender uno apaga el otro.
  - `Synth::apply_arp(&mut self, s: ArpSetting)`: `Enabled` → `set_arp_enabled`, `Latch` → `arp.set_latch_on(on, &mut self.vm)`, el resto a los setters del arp.

Cambios:
- `note_on`/`note_off`: con `arp.enabled`, la tecla va a `arp.key_down(note, (velocity × 127.0) as i64)` / `arp.key_up(note, &mut self.vm)` en vez de `vm`. `live` y la grabación del secuenciador siguen igual.
- `set_arp_enabled(true)`: `sequencer.enabled = false`; cada nota de `live` pasa a `vm.note_off(n)` + `arp.key_down(n, 100)`; `arp.enabled = true`. `set_arp_enabled(false)`: `arp.enabled = false` y `arp.release(&mut self.vm)`. `set_seq_enabled(true)`: `set_arp_enabled(false)` y luego `sequencer.enabled = true`; `false` solo apaga el secuenciador.
- `panic` suma `self.arp.release(&mut self.vm)`.
- `poll_sequencer`, `frames_to_event` y `advance_sequencer` también manejan el arp (el nombre se queda; agregar un comentario de una línea que lo diga). `frames_to_event` devuelve el mínimo de los dos.
- El `SeqEnabled` de `core.rs` llama `s.set_seq_enabled(enabled)`.

- [ ] **Step 1: Escribir los tests que fallan** en `nomad-core/tests/synth_arp.rs` (`Synth::new(48000.0, 8)`, `Clock` corriendo a 120 bpm, helper `bit(s, n)` = `s.held_mask() >> n & 1 == 1`):
- `arp_off_keys_sound_directly`: `note_on(60, 0.8, &clock)` → `bit(s, 60)`.
- `arp_on_keys_wait_for_the_arp`: `set_arp_enabled(true)`; `note_on(60, ..)` → `s.active_voices() == 0`; tras `poll_sequencer(&clock, 1)` → `bit(s, 60)`.
- `arp_and_seq_exclude_each_other`: `set_seq_enabled(true)` → `!arp.enabled`; `set_arp_enabled(true)` → `!sequencer.enabled`; `set_seq_enabled(true)` otra vez → `!arp.enabled && sequencer.enabled`.
- `enabling_with_a_held_key_hands_it_to_the_arp`: `note_on(60, ..)` con arp apagado → `bit(s,60)`; `set_arp_enabled(true)` → `!bit(s,60)`; `poll_sequencer` → `bit(s,60)` otra vez (ahora por el arp).
- `disabling_releases_what_the_arp_sounds`: arp sonando 60 → `set_arp_enabled(false)` → `s.held_mask() == 0`.
- `panic_clears_a_latched_arp`: latch, `note_on(60)`, `note_off(60)`, `poll_sequencer`, `panic()` → `held_mask() == 0`; seguir `poll_sequencer` + `advance_sequencer(6000)` varias veces → `held_mask() == 0` (el latch no sobrevive).
- `frames_to_event_includes_the_arp`: con arp prendido y una tecla, `frames_to_event(&clock)` es finito (`< FAR`); sin teclas y con el transporte parado, `== FAR`.
- `seq_enabled_command_path_still_works`: `set_seq_enabled(true)` → `sequencer.enabled` (cubre que el cambio en `core.rs` no rompe el comando; el test de comandos de runtime ya lo ejerce).

- [ ] **Step 2: Verificar que fallan**

Run: `cargo test -p nomad-core --test synth_arp`
Expected: error de compilación (`arp`, `set_arp_enabled` no existen).

- [ ] **Step 3: Implementar los cambios de `Synth` y el arm de `SeqEnabled`.**

- [ ] **Step 4: Verificar que pasa todo el core y el runtime**

Run: `cargo test -p nomad-core && cargo test -p nomad-runtime`
Expected: todo pasa, incluidos `synth_seq`, `sequencer` y `engine` (no deben cambiar).

- [ ] **Step 5: Commit**

```bash
git add nomad-core/src/synth.rs nomad-runtime/src/core.rs nomad-core/tests/synth_arp.rs
git commit -m "feat(arp): route keys through the arp, exclusive with the sequencer"
```

---

### Task 5: `Command::Arp` y mirror

**Files:**
- Modify: `nomad-runtime/src/command.rs` (variante nueva), `nomad-runtime/src/core.rs` (arm), `nomad-core/src/mirror.rs` (campos, `ArpSnapshot`, `arp_snapshot`, constructor), `nomad-core/src/engine.rs` (~línea 598, junto a `m.seq_enabled.store`)
- Test: `nomad-runtime/tests/core.rs`, `nomad-runtime/tests/mirror.rs`

**Interfaces:**
- Consumes: `Synth::apply_arp`, `ArpSetting`, `ArpMode::index` (Tareas 1 y 4).
- Produces:
  - `Command::Arp { id: InstrumentId, setting: ArpSetting }` (si `Command` deriva `PartialEq`/`Debug`/`Clone`, `ArpSetting` ya los cumple).
  - En `InstrumentShared`: `arp_enabled: AtomicBool`, `arp_mode: AtomicU8`, `arp_octaves: AtomicU8`, `arp_division: AtomicF64`, `arp_gate: AtomicF64`, `arp_latch: AtomicBool` (defaults: `false`, `0`, `1`, `0.25`, `0.5`, `false`).
  - `#[derive(Clone, Debug, Default, PartialEq)] pub struct ArpSnapshot { pub enabled: bool, pub mode: u8, pub octaves: u8, pub division: f64, pub gate: f64, pub latch: bool }` y `InstrumentShared::arp_snapshot(&self, out: &mut ArpSnapshot)`.

Los ajustes ya se saturan en el arp (Tarea 2); el arm de `core.rs` hace `if let Some(s) = e.synth_mut(id) { s.apply_arp(setting) }`, como `SeqGate`.

- [ ] **Step 1: Escribir los tests que fallan**
  - En `nomad-runtime/tests/core.rs`, a la lista de comandos hostiles (la que cierra con `Command::Start(SYNTH)`), agregar: `Arp { id: SYNTH, setting: Enabled(true) }`, `Gate(f64::NAN)`, `Division(f64::INFINITY)`, `Octaves(0)`, `Octaves(255)`, `Latch(true)`, `Mode(ArpMode::Random)`, y `Arp { id: DRUMS, setting: Enabled(true) }` y `Arp { id: 99, .. }` (id de drums y desconocido se ignoran). La aserción existente (`out` finito y `<= 1.0`) debe seguir pasando.
  - En `nomad-runtime/tests/mirror.rs` (seguir el patrón de los tests de `seq_*` de ese archivo): `arp_commands_reach_the_mirror` — enviar `Enabled(true)`, `Mode(Down)`, `Octaves(3)`, `Division(0.5)`, `Gate(0.8)`, `Latch(true)` y renderizar un bloque; `arp_snapshot` da `enabled && mode == 1 && octaves == 3 && division == 0.5 && gate == 0.8 && latch`. `seq_enable_turns_arp_off_in_the_mirror` — `Arp Enabled(true)` y luego `SeqEnabled { enabled: true }` → `arp_snapshot().enabled == false`.

- [ ] **Step 2: Verificar que fallan**

Run: `cargo test -p nomad-runtime`
Expected: error de compilación (`Command::Arp` no existe).

- [ ] **Step 3: Implementar** variante, arm, campos del mirror, snapshot y la escritura en `engine.rs`.

- [ ] **Step 4: Verificar**

Run: `cargo test -p nomad-core && cargo test -p nomad-runtime`
Expected: todo pasa.

- [ ] **Step 5: Commit**

```bash
git add nomad-runtime nomad-core
git commit -m "feat(arp): Command::Arp and mirror snapshot"
```

---

### Task 6: Cobertura `no_alloc`

**Files:**
- Modify: `nomad-core/tests/no_alloc.rs` (`busy_engine`, línea ~72, y el test de comandos ~104), `nomad-runtime/tests/no_alloc.rs` (lista de comandos ~línea 140)

**Interfaces:**
- Consumes: `Synth.arp`, `set_arp_enabled`, `Command::Arp` (Tareas 4 y 5).

- [ ] **Step 1: Escribir los tests**
  - `nomad-core/tests/no_alloc.rs`: nuevo `arp_render_is_allocation_free` — armar un engine como `busy_engine()` pero con `set_arp_enabled(true)`, latch prendido, 6 teclas abajo, modo `Random`, 4 octavas; correr dentro de `assert_no_alloc` el mismo `render` que `render_is_allocation_free`, una vez con el transporte corriendo y otra parado (para pasar por el clock de respaldo).
  - `nomad-runtime/tests/no_alloc.rs`: agregar a la lista de comandos todos los `Command::Arp { .. }` válidos (los seis ajustes) y un `NoteOn`/`NoteOff` con el arp prendido.

- [ ] **Step 2: Correr**

Run: `cargo test -p nomad-core --test no_alloc && cargo test -p nomad-runtime --test no_alloc`
Expected: PASS. Si alguno falla, hay una alocación en `arp.rs` o `Synth` que corregir ahí (no relajar el test).

- [ ] **Step 3: Commit**

```bash
git add nomad-core/tests/no_alloc.rs nomad-runtime/tests/no_alloc.rs nomad-core/src nomad-runtime/src
git commit -m "test(arp): arp path is allocation-free"
```

---

### Task 7: Herramientas MCP

**Files:**
- Modify: `nomad-app/src/mcp/tools.rs` (descriptores ~línea 190, dispatch ~330, `get_state` ~línea 400), `README.md` (la línea que lista las herramientas MCP, como el commit de `seq_enable`)
- Test: `nomad-app/tests/mcp_tools.rs`

**Interfaces:**
- Consumes: `Command::Arp`, `ArpSetting`, `ArpMode::ALL`, helpers existentes `synth_id`, `arg_int`, `opt_int`, `opt_f64`.
- Produces: herramientas `arp_enable {id, enabled: bool}` y `arp_config {id, mode?: "up"|"down"|"updown"|"random"|"asplayed", octaves?: 1..4, division?: number, gate?: number, latch?: bool}` (al menos un campo, como `seq_set`); `get_state` suma `"arp_enabled"` (bool para synths, `null` para drums).

- [ ] **Step 1: Escribir los tests que fallan** en `nomad-app/tests/mcp_tools.rs`, siguiendo `seq_enable_toggles_and_get_state_reports_it`:
  - `arp_enable_toggles_and_get_state_reports_it`: prende y apaga, `get_state` muestra `true`/`false` tras `step(&mut h)`; sin `enabled` da error.
  - `arp_enable_turns_the_sequencer_off`: `seq_enable true`, luego `arp_enable true` → `seq_enabled == false` y `arp_enabled == true`.
  - `arp_config_applies_settings`: `arp_config {mode:"down", octaves:3, division:0.5, gate:0.8, latch:true}` y verificar por el mirror de la instancia (`inst.shared.arp_snapshot`) los valores.
  - `arp_config_rejects_bad_input`: sin ningún campo, `mode:"sideways"`, `octaves:9`, `gate:"x"` → `Err`.
  - `arp_tools_reject_a_drums_instrument`: ambas herramientas con el id de un drum → `Err` (igual que `seq_*`).
  - El test `every_descriptor_is_dispatched` ya cubre que descriptor y handler no se desfasen.

- [ ] **Step 2: Verificar que fallan**

Run: `cargo test -p nomad-app --test mcp_tools arp`
Expected: FAIL (`unknown tool`).

- [ ] **Step 3: Implementar** descriptores, dispatch y el campo de `get_state`; actualizar el README.

- [ ] **Step 4: Verificar**

Run: `cargo test -p nomad-app --test mcp_tools --test mcp_http`
Expected: todo pasa.

- [ ] **Step 5: Commit**

```bash
git add nomad-app README.md
git commit -m "feat(mcp): arp_enable and arp_config tools"
```

---

### Task 8: Fila de GUI del arpegiador

**Files:**
- Create: `nomad-app/src/arp_view.rs`
- Modify: `nomad-app/src/lib.rs` (`pub mod arp_view;`), `nomad-app/src/ui.rs` (~línea 253: llamar `arp_view_ui` justo después de `seq_view_ui(...)` y antes de `ui.separator()`), `nomad-app/src/help.rs` (claves nuevas en la tabla de textos)
- Test: `nomad-app/tests/arp_view.rs`

**Interfaces:**
- Consumes: `ArpSnapshot` y `InstrumentShared::arp_snapshot` (Tarea 5), `Command::Arp`, `ArpMode`, `selector` (`widgets/selector.rs`), `reg` (`help.rs`), `DIVS` (`seq_view.rs`).
- Produces:
  - `pub fn mode_label(m: ArpMode) -> &'static str` → `"UP"`, `"DOWN"`, `"U-D"`, `"RND"`, `"ORD"` en el orden de `ArpMode::ALL`.
  - `pub fn arp_view_ui(ui: &mut egui::Ui, inst: &InstrumentView, model: &mut AppModel)`: una fila `horizontal_wrapped` con: botón `ARP` (verde si está prendido; manda `Arp Enabled(!on)`), `selector` de modo (5), `OCT` con `DragValue` `1..=4`, `selector` de división (con `DIVS`), `GATE` con slider `5..=100`, botón `LATCH`.
  - Claves de ayuda (texto en español, como el resto de `help.rs`): `arp_toggle`, `arp_mode`, `arp_oct`, `arp_div`, `arp_gate`, `arp_latch`.

- [ ] **Step 1: Escribir los tests que fallan** en `nomad-app/tests/arp_view.rs`, al estilo de `tests/seq_view.rs` (mismo arnés para correr egui sin ventana y leer los `Command` enviados):
  - `mode_labels_follow_the_mode_order`: `ArpMode::ALL.map(mode_label) == ["UP","DOWN","U-D","RND","ORD"]`.
  - `arp_button_toggles`: con el arp apagado, un click en `ARP` envía `Command::Arp { id, setting: ArpSetting::Enabled(true) }`; con el arp prendido envía `Enabled(false)`.
  - `mode_octaves_division_gate_and_latch_send_their_commands`: un cambio en cada control envía el `ArpSetting` correspondiente (`Mode(..)`, `Octaves(n)`, `Division(d)`, `Gate(g / 100.0)`, `Latch(!actual)`).
  - `every_arp_help_key_has_text`: `help_for("arp_toggle"/"arp_mode"/"arp_oct"/"arp_div"/"arp_gate"/"arp_latch")` devuelven `Some`.
  - El test de humo existente (`ui_smoke.rs`) debe seguir pasando con la fila nueva.

- [ ] **Step 2: Verificar que fallan**

Run: `cargo test -p nomad-app --test arp_view`
Expected: error de compilación (`arp_view` no existe).

- [ ] **Step 3: Implementar** `arp_view.rs`, los textos de ayuda y la llamada en `ui.rs`.

- [ ] **Step 4: Verificar todo el workspace**

Run: `cargo test --workspace`
Expected: todo pasa (incluidos `help.rs`, `ui_smoke`, `ui_synth`, `seq_view`, `no_alloc`).

- [ ] **Step 5: Probar a mano**

Run: `cargo run -p nomad-app --release` (o el comando de GUI del README). Con un synth: prender ARP, mantener un acorde, probar los 5 modos, latch, PLAY parado y corriendo, prender SEQ y comprobar que apaga ARP. Anotar en el reporte qué se probó y qué no.

- [ ] **Step 6: Commit**

```bash
git add nomad-app
git commit -m "feat(gui): arpeggiator row (ARP, mode, OCT, DIV, GATE, LATCH)"
```

---

## Self-Review

- **Cobertura de la spec:** modos/octavas/gate/latch → T1–T2; transporte parado (b) → T3; integración, exclusión, handoff, panic → T4; `Command::Arp` y mirror → T5; `no_alloc` → T6; MCP → T7; GUI y ayuda → T8; no objetivos (presets, Python, Machine Drum) → ninguna tarea los toca.
- **Consistencia de tipos:** `ArpMode`, `ArpSetting`, `Arpeggiator` y sus métodos se definen en T1–T3 y se usan igual en T4–T8; el nombre `set_latch_on` (arp) y `Latch(bool)` (setting) no se pisan; `arp_snapshot`/`ArpSnapshot` se definen en T5 y se leen en T7–T8.
- **Hueco que quedó a propósito:** el estado de latch no sobrevive a apagar/prender el arp (la spec lo propone así); `release` lo limpia.
- **Riesgo conocido:** el test de "primer paso al unirse a un clock corriendo" (T3) depende de que `StepTracker` espere a la próxima frontera cuando cambia de `clock_id`; si el comportamiento real difiere, el test lo muestra y se ajusta la aserción, no el tracker.
