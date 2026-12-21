# Patrones y cadena en la Machine Drum: plan de implementación

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 8 patrones de batería con largo propio, encadenables con texto (`A*3 F B*4`) y lanzables en vivo.

**Architecture:** Los datos (patrones, cadena) y la función "paso global → (patrón, paso local)" viven en un módulo puro, `nomad-core/src/drum_song.rs`. `DrumMachine` sigue usando la grilla global de 1/16 y solo guarda desde qué paso cuenta. La GUI, los presets y el MCP hablan con el audio por comandos y leen el espejo.

**Tech Stack:** Rust (edición del workspace), egui 0.37, egui_kittest, serde_json.

**Spec:** `docs/superpowers/specs/2026-12-20-drum-patterns-design.md`

## Global Constraints

- El hilo de audio no asigna ni libera (`tests/no_alloc.rs` en core y runtime).
- `PATTERNS = 8` (A–H), `DRUM_STEPS = 32`, `CHAIN_MAX = 64`, repeticiones 1–99, grupo 3 o 4. `STEPS = 16` del Synth no cambia.
- Paso = 1/16 sobre la grilla global; el swing es uno por máquina y se calcula sobre esa grilla.
- Los presets actuales (`seq.steps` 6×16) cargan como `A`, largo 16, cadena apagada.
- `rust/reference/` no se toca: `scenarios_match_python` y `factory_matches_python` deben seguir pasando.
- Sin dependencias nuevas. Textos de la GUI en español, como los actuales.
- Commits firmados en la rama `feat/drum-patterns`; si GPG falla, pedirle al usuario que lo desbloquee, nunca commitear sin firma.
- Puerta antes de cada commit, desde `rust/`: `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`.

## Review Focus

1. La cadena nombra un patrón vacío: suena silencio durante su largo (Task 1).
2. STOP y PLAY con la cadena prendida: arranca por la primera entrada (Task 2).
3. Acortar el patrón que suena: ni golpes dobles ni pánico por índice (Task 2).
4. Texto de cadena mal escrito (`A*0`, `I`, `A**2`): error y sigue la anterior (Tasks 1 y 5).
5. Cargar un preset con la batería andando: la posición queda dentro de rango (Task 2).

---

### Task 1: Datos de la canción (`drum_song`)

**Files:**
- Create: `rust/nomad-core/src/drum_song.rs`, `rust/nomad-core/tests/drum_song.rs`
- Modify: `rust/nomad-core/src/lib.rs`

**Interfaces — Produces:**
```rust
pub const PATTERNS: usize = 8;
pub const DRUM_STEPS: usize = 32;
pub const CHAIN_MAX: usize = 64;
pub const DRUM_TRACKS: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pattern { pub steps: [[u8; DRUM_STEPS]; DRUM_TRACKS], pub length: u8, pub track_len: [u8; DRUM_TRACKS], pub group: u8 }
// Default: vacío, length 16, track_len [0; 6] (= el del patrón), group 4
impl Pattern {
    pub fn set_shape(&mut self, length: u8, track_len: [u8; DRUM_TRACKS], group: u8); // length 1..=32; track_len 0 o 1..=32 (se usa min(length)); group 3 o 4, otro -> 4
    pub fn level(&self, track: usize, local: usize) -> u8; // steps[track][local % largo efectivo de la pista]
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ChainEntry { pub slot: u8, pub reps: u8 }
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chain { pub entries: [ChainEntry; CHAIN_MAX], pub len: u8 } // Default: vacía
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrumSong { pub patterns: [Pattern; PATTERNS], pub chain: Chain, pub chain_on: bool }

pub fn parse_chain(text: &str) -> Result<Chain, String>;
pub fn format_chain(chain: &Chain) -> String; // "A*3 F B*4"
/// Paso `k` contado desde el inicio de la cadena -> (slot, paso local). `None` si la cadena está vacía.
pub fn locate(chain: &Chain, patterns: &[Pattern; PATTERNS], k: i64) -> Option<(u8, usize)>;
```

- [ ] **Step 1: Tests que fallan**
```rust
#[test]
fn chain_text_round_trips() {
    let c = parse_chain("  a*3 f  B*4 ").unwrap();
    assert_eq!(format_chain(&c), "A*3 F B*4");
    assert_eq!(parse_chain("").unwrap().len, 0);
}
#[test]
fn bad_chain_text_is_an_error() {
    for bad in ["I", "A*0", "A*100", "A**2", "AB", "*2", "A*", &"A ".repeat(65)] {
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
```
- [ ] **Step 2:** `cargo test -p nomad-core --test drum_song` → falla: no existe `drum_song`.
- [ ] **Step 3:** Implementar. `locate` sin asignar: `k.rem_euclid(total)` y recorrer las entradas. Un patrón vacío cuenta con su largo.
- [ ] **Step 4:** Mismo comando → PASS.
- [ ] **Step 5:** Commit `feat(drums): pattern and chain model`.

### Task 2: La máquina toca la canción

**Files:**
- Modify: `rust/nomad-core/src/{clock,drums,engine,mirror}.rs`, `rust/nomad-runtime/src/{command,core}.rs`
- Modify (solo para compilar, todo sobre el slot 0): `rust/nomad-app/src/{drums_view,presets}.rs`, `rust/nomad-app/src/mcp/tools.rs`
- Test: `rust/nomad-core/tests/{drums,engine,no_alloc}.rs`, `rust/nomad-runtime/tests/{core,mirror,no_alloc}.rs`

**Interfaces — Consumes:** Task 1.
**Produces:**
- `StepTracker::poll_abs(&mut self, grid, clock, clock_id) -> Option<i64>`; `poll` pasa a ser `poll_abs(..).map(|k| grid.pattern_step(k))`.
- `DrumMachine { pub song: DrumSong, .. }` reemplaza `steps`, con:
  - `set_step(slot, track, step, level)`, `clear_pattern(slot)`, `copy_pattern(from, to)` (índices inválidos se ignoran)
  - `set_shape(slot, length, track_len, group)`, `set_chain(Chain)`, `set_chain_on(bool)`, `select(slot)`, `load_song(&DrumSong)`
  - `playing_slot(&self, clock) -> u8`, `queued_slot(&self) -> Option<u8>`, `position(&self, clock) -> usize` (paso local)
- Comandos: `DrumSetStep{id, slot, track, step, level}`, `DrumClear{id, slot}`, `DrumCopy{id, from, to}`, `DrumShape{id, slot, length, track_len, group}`, `DrumChain{id, chain}`, `DrumChainOn{id, on}`, `DrumSelect{id, slot}`, `DrumLoadSong{id, song: Box<DrumSong>}` (reemplaza `DrumLoadPattern`; la caja vuelve por `Garbage` como `SeqLoadPattern`).
- `DrumSnapshot { values, song: DrumSong, play_slot: u8, queued: Option<u8>, playing: bool }`. El espejo `step` es el paso local.

**Reglas de estado** (`origin` = paso global desde el que se cuenta; `current` = slot en loop):
- Reloj parado o reiniciado: `origin = 0`; `select` es inmediato; lo que estaba en espera se aplica.
- Cadena prendida y no vacía: suena `locate(chain, patterns, k - origin)`. Vacía o apagada: `(current, (k - origin) mod largo)`.
- `select(s)` en marcha: `current` y `origin` pasan a ser los del patrón que suena, la cadena se apaga y `s` queda en espera. Elegir el que ya suena cancela la espera.
- `set_chain_on(true)` en marcha: queda pendiente; en el próximo final de patrón `origin = k` y arranca la primera entrada.
- El cambio pendiente se aplica en el primer paso con paso local 0 (antes de disparar).

- [ ] **Step 1: Tests que fallan** en `tests/drums.rs`. Usar el helper `drums_render` de `common`, a 120 BPM y swing 0, observando `playing_slot` y `position` después de renderizar un número entero de pasos (6000 muestras cada uno a 48 kHz):
  - `queued_pattern_enters_at_the_end`: con A andando, `select(1)` en el paso 5 → pasos 6–15 siguen en A con `queued_slot() == Some(1)`; en el 16 suena B, paso 0.
  - `chain_restarts_from_first_entry_after_stop`: cadena `A B`, correr 20 pasos, `stop_all`, `start` → slot 0, paso 0.
  - `shrinking_the_playing_pattern_keeps_going`: en el paso 10, `set_shape(0, 4, [0;6], 4)`; renderizar 40 pasos: `position` siempre `< 4`, sin pánico.
  - `loading_a_song_while_playing_stays_in_range`: `load_song` de una canción con largo 3 a mitad → `position < 3`.
  - `chain_on_waits_for_the_pattern_end`: prender la cadena `B` en el paso 5 → A hasta el 15, B paso 0 en el 16.
  - `follower_joins_in_place`: con `clock.pos` ya en el paso 20 y cadena `A B`, primer `poll` → slot 1, paso 4.
  - `no_double_hits_across_a_switch`: patrón A con un golpe en el paso 15 y B con uno en el 0 en la misma pista; contar ataques en el audio renderizado = 2.
  - `default_pattern_matches_python` pasa a leer `song.patterns[0]`.
- [ ] **Step 2:** `cargo test -p nomad-core --test drums` → falla a compilar.
- [ ] **Step 3:** Implementar. El espejo guarda los patrones en átomos de tamaño fijo (8×6×32) y publica `play_slot` y `queued` (255 = ninguno).
- [ ] **Step 4:** Extender `nomad-runtime/tests/no_alloc.rs` con los comandos nuevos y un render que cruce un cambio de patrón; `tests/mirror.rs` con `play_slot`, `queued` y un patrón del slot 2. Puerta completa → PASS.
- [ ] **Step 5:** Commit `feat(drums): play patterns, chain and live select`.

### Task 3: Presets

**Files:**
- Modify: `rust/nomad-app/src/presets.rs`
- Test: `rust/nomad-app/tests/presets.rs`

**Interfaces — Consumes:** `DrumSong`, `parse_chain`, `format_chain`, `Command::DrumLoadSong`.
**Produces:** `seq` de un preset de batería:
`{"patterns": [8 × {"steps": 6×32, "length": n, "tracks": [6 × n], "group": 3|4}], "chain": "A*3 B", "chain_on": bool}`.
`check` acepta además el formato viejo `{"steps": 6×16}`. `factory()` sigue emitiendo el viejo.

- [ ] **Step 1: Tests que fallan:** `old_drum_preset_loads_as_pattern_a` (A = los 16 pasos, largo 16, B vacío, `chain_on == false`); `drum_song_survives_save_and_load` (patrón C largo 12, grupo 3, `track_len[4] = 6`, cadena `A C*2`, igual tras `capture` → `dumps` → `apply_commands`); `bad_drum_song_is_rejected` (7 patrones, largo 33, cadena `Z`, filas de 31: todos `Err`).
- [ ] **Step 2:** `cargo test -p nomad-app --test presets` → FAIL.
- [ ] **Step 3:** Implementar. Si `save_is_byte_identical_to_python` usa un preset de batería capturado, limitar esa comparación al synth y al formato viejo, y decirlo en el commit.
- [ ] **Step 4:** Puerta completa → PASS.
- [ ] **Step 5:** Commit `feat(presets): store drum patterns and chain`.

### Task 4: MCP

**Files:**
- Modify: `rust/nomad-app/src/mcp/tools.rs`
- Test: `rust/nomad-app/tests/mcp_tools.rs`

**Interfaces — Consumes:** comandos de Task 2, `parse_chain`.
**Produces:** `pattern` es un string `"A"`–`"H"`.
- `drum_set_step`: `pattern` opcional (`"A"`), `step` 0–31. `drum_clear`: `pattern` opcional (`"A"`).
- `drum_pattern {id, pattern, length?, group?, track_lengths?: [6 × 0..32]}`; lo omitido no cambia.
- `drum_chain {id, chain?, on?}`; texto inválido devuelve el error de `parse_chain` y no manda nada.
- `drum_select {id, pattern}`.

- [ ] **Step 1: Tests que fallan:** extender `drum_tools_edit_and_trigger` (paso 20 en `"B"` se ve en el espejo); `drum_chain_tool_validates` (`"A*2 B"` + `on` se ve en el espejo; `"A*0"` es `Err` y la cadena queda igual; `pattern: "I"` es `Err`); sumar las herramientas nuevas a `seq_and_drum_tools_reject_the_wrong_kind`.
- [ ] **Step 2:** `cargo test -p nomad-app --test mcp_tools` → FAIL.
- [ ] **Step 3:** Implementar siguiendo `drum_set_step`.
- [ ] **Step 4:** Puerta completa → PASS.
- [ ] **Step 5:** Commit `feat(mcp): drum pattern, chain and select tools`.

### Task 5: Pantalla

**Files:**
- Modify: `rust/nomad-app/src/{drums_view,help}.rs`
- Test: `rust/nomad-app/tests/{drums_view,help}.rs`

**Interfaces — Consumes:** `DrumSnapshot`, comandos de Task 2, `parse_chain`, `format_chain`.
**Produces:** `DrumViewState` suma `edit: u8`, `follow: bool` (arranca en `true`), `page: u8`, `chain_text: String`.

```
PATRÓN [A]..[H]   LARGO 16   GRUPO 4   DUPLICAR  CLEAR
CADENA [x]  A*3 F B*4                              SWING
KICK  tune decay level  largo   ■□□□ ■□□□ ■□□□ ■□□□   [1-16][17-32]
```
- Clic en slot: `edit = slot`, `follow = false`; si la máquina está andando manda además `DrumSelect`. Con `Shift` nunca lo manda. Parada, el clic manda `DrumSelect` (es lo que arranca con PLAY).
- Con cadena prendida y `follow`, `edit` sigue a `play_slot`. Prender la cadena pone `follow = true`.
- El slot que suena se pinta `GREEN`, el que espera con borde `ACCENT`, el que se edita con borde `PLAYHEAD`.
- Playhead solo si `edit == play_slot`. Separador cada `group` pasos; los pasos más allá del largo de la pista se ven apagados y no responden.
- Largo por pista: `DragValue` 0..=largo, `0` se muestra como `=`.
- La cadena se manda al perder el foco o con Enter; si no parsea, se muestra el error en `ACCENT` y no se manda. Sin foco, el campo refleja el espejo.
- Páginas solo si el largo > 16; con `follow` la página sigue al cursor.
- La rueda sobre `DragValue` no scrollea (`claim_wheel`).
- Cada control nuevo lleva `reg`/`reg_rect` con su texto de ayuda: `drum_slots`, `drum_length`, `drum_group`, `drum_track_length`, `drum_dup`, `drum_chain`, `drum_pages`.
- `DUPLICAR` copia al primer slot sin golpes y pasa a editarlo; sin slot libre queda deshabilitado.

- [ ] **Step 1: Tests que fallan** (kittest, como los de `drums_view.rs`; botones con etiquetas `patrón A`…): `slot_click_edits_and_queues`, `shift_click_only_edits`, `bad_chain_text_is_not_sent`, `long_pattern_has_two_pages` (largo 20: se ve `kick 17` tras ir a la página 2), `duplicate_copies_to_first_empty_slot`, `panel_fits_1366` (con largo 32, el ancho del panel ≤ 1366 − 270).
- [ ] **Step 2:** `cargo test -p nomad-app --test drums_view` → FAIL.
- [ ] **Step 3:** Implementar; si `drums_view.rs` pasa de unas 450 líneas, mover la barra de patrones y cadena a `drums_song_bar.rs`.
- [ ] **Step 4:** Puerta completa → PASS.
- [ ] **Step 5:** Commit `feat(gui): drum pattern slots, chain and pages`.

### Task 6: README y prueba de humo

**Files:**
- Modify: `README.md` (secciones Machine Drum, Controles y herramientas MCP)

- [ ] **Step 1:** Documentar patrones, cadena, lanzamiento y las herramientas nuevas.
- [ ] **Step 2:** `cargo build --release -p nomad-app` y `./target/release/nomad bench` → compila; el promedio del motor sigue en el orden del README (≤ 5 %).
- [ ] **Step 3:** Commit `docs: drum patterns and chain`.
- [ ] **Step 4:** Pedirle al usuario que pruebe: armar un 12 pasos en B, cadena `A*2 B`, lanzar patrones en vivo, cargar un preset viejo.
