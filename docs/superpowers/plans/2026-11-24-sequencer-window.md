# Ventana del secuenciador Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Editar notas y acordes en una grilla de pitch dentro de una ventana flotante (atajo `S`), y elegir DIV y LEN directo en la vista rápida.

**Architecture:** El motor gana un comando para sacar una nota de un acorde. Las reglas de la grilla (rango, celda a comando) son funciones puras en un módulo nuevo `seq_roll.rs`, probadas sin egui. La UI sólo lee el mirror (`seq_snapshot`) y manda `Command::*`, como `seq_view.rs`.

**Tech Stack:** Rust workspace en `rust/` (`nomad-core`, `nomad-runtime`, `nomad-app`), egui, `egui_kittest` para tests de UI.

**Spec:** `docs/superpowers/specs/2026-11-24-sequencer-window-design.md`

## Global Constraints

- Se corre todo desde `rust/` con `cargo test -p <crate>`.
- Constantes existentes: `STEPS = 16` (`nomad_core::clock`), `EXTRA = 5` y `NONE = 255` (`nomad_core::sequencer`), `NORMAL_VEL = 100` y `ACCENT_VEL = 127` (`seq_view.rs`).
- La rueda del mouse deja de editar notas. No se agrega ninguna lectura de rueda nueva.
- Atajo `S` sin modificadores, ignorado cuando un campo de texto tiene el foco.
- Ventana: `egui::Window` dentro de la app, no un viewport del sistema.
- El servidor MCP no cambia.
- Cada clave registrada con `reg(...)` necesita texto en `help_for` (lo valida `nomad-app/tests/help.rs`).

## Review Focus

- Sacar la raíz de un step sin extras: el step queda apagado, no con una nota fantasma.
- Sacar la raíz de un acorde: otra nota pasa a raíz y el acorde conserva las demás.
- Click en una nota que no está en el acorde de un step lleno (5 extras): no cambia nada y no rompe.
- Rango en el borde: patrón con nota 127 o 0, la grilla no pide filas fuera de 0..=127.
- Patrón vacío: la grilla abre en una base fija (C3, nota 48), no falla.
- La tecla `S` mientras se escribe en un campo de texto: no abre ni cierra la ventana.
- Instrumento seleccionado que es una batería: el atajo no hace nada y no hay ventana.

---

### Task 1: `remove_note` en el motor

**Files:**
- Modify: `rust/nomad-core/src/sequencer.rs` (junto a `add_note`, ~línea 150)
- Modify: `rust/nomad-runtime/src/command.rs` (junto a `SeqAddNote`, ~línea 62)
- Modify: `rust/nomad-runtime/src/core.rs` (junto al brazo de `SeqAddNote`, ~línea 283)
- Test: `rust/nomad-core/tests/sequencer.rs`

**Interfaces:**
- Produces: `StepSequencer::remove_note(&mut self, step: usize, n: i64)` y `Command::SeqRemoveNote { id: InstrumentId, step: u8, note: u8 }`.

- [ ] **Step 1: Escribir los tests que fallan** en `rust/nomad-core/tests/sequencer.rs`, con un `StepSequencer` nuevo (mismo constructor que usan los demás tests de ese archivo):
  - `remove_extra_note_keeps_root`: step 2 con raíz 60 y extras 64, 67. `remove_note(2, 64)` deja `chord(2) == [60, 67]`.
  - `remove_root_promotes_extra`: mismo step. `remove_note(2, 60)` deja `chord(2) == [64, 67]` y `on[2] == 1`.
  - `remove_last_note_turns_step_off`: step con sólo la raíz 60. `remove_note(s, 60)` deja `on[s] == 0`.
  - `remove_missing_note_is_noop`: `remove_note(2, 61)` no cambia el acorde.
  - `remove_note_out_of_range_step_is_noop`: `remove_note(16, 60)` no entra en pánico.

- [ ] **Step 2: Correr y ver que fallan**

Run: `cargo test -p nomad-core --test sequencer remove_`
Expected: error de compilación, `remove_note` no existe.

- [ ] **Step 3: Implementar `pub fn remove_note(&mut self, step: usize, n: i64)`** en `sequencer.rs`. Si `n` está en `extra[step]`, esa celda pasa a `NONE`. Si `n == note[step]`, se promueve la primera extra distinta de `NONE` a raíz (y su celda pasa a `NONE`); sin extras, `on[step] = 0`. Fuera de rango o nota ausente: no hace nada. Después agregar la variante `SeqRemoveNote` en `command.rs` y su brazo en `core.rs` con el mismo patrón que `SeqAddNote`.

- [ ] **Step 4: Correr y ver que pasan**

Run: `cargo test -p nomad-core --test sequencer && cargo build -p nomad-runtime`
Expected: PASS y el build compila (si hay otros `match` exhaustivos sobre `Command`, el compilador los señala: agregar el brazo).

- [ ] **Step 5: Commit**

```bash
git add rust/nomad-core rust/nomad-runtime
git commit -m "feat(seq): remove_note and Command::SeqRemoveNote"
```

---

### Task 2: reglas puras de la grilla

**Files:**
- Create: `rust/nomad-app/src/seq_roll.rs`
- Modify: `rust/nomad-app/src/lib.rs` (declarar `pub mod seq_roll;`)
- Test: `rust/nomad-app/tests/seq_roll.rs`

**Interfaces:**
- Consumes: `SeqSnapshot` (`nomad_runtime::mirror`), `Command`, `NONE`, `NORMAL_VEL`/`ACCENT_VEL` de `seq_view`.
- Produces:
  - `pub const ROWS: u8 = 24;`
  - `pub fn auto_base(snap: &SeqSnapshot) -> u8`: múltiplo de 12 que centra 2 octavas en las notas de los steps encendidos; sin notas, `48`.
  - `pub fn roll_base(snap: &SeqSnapshot, shift: i8) -> u8`: `auto_base + 12*shift`, limitado a `0..=127 - (ROWS - 1)`.
  - `pub fn cell_command(id: InstrumentId, snap: &SeqSnapshot, step: usize, note: u8, accent: bool) -> Command`.

- [ ] **Step 1: Escribir los tests que fallan** en `tests/seq_roll.rs` (armar `SeqSnapshot` a mano como `snap_with` en `tests/seq_view.rs`):
  - `auto_base_empty_is_48`.
  - `auto_base_centers_on_pattern`: un solo step encendido con nota 60 da `48`; notas 36 y 84 dan una base múltiplo de 12 entre 48 y 60.
  - `roll_base_clamps_at_edges`: pattern con nota 127 y `shift = 5` da `127 - (ROWS - 1)` (104); pattern con nota 0 y `shift = -5` da `0`.
  - `cell_on_empty_step_turns_it_on`: `cell_command` sobre un step apagado es `SeqSetStep { on: true, note: Some(n), vel: Some(100) }`, y con `accent` es vel `Some(127)`.
  - `cell_on_existing_note_removes_it`: step encendido con raíz 60 y extra 64, `cell_command(.., 64, ..)` es `SeqRemoveNote { note: 64 }`; con `note = 60` también.
  - `cell_on_free_note_adds_it`: step encendido, nota 67 fuera del acorde, es `SeqAddNote { note: 67 }`.

- [ ] **Step 2: Correr y ver que fallan**

Run: `cargo test -p nomad-app --test seq_roll`
Expected: error de compilación, módulo inexistente.

- [ ] **Step 3: Implementar** las tres funciones y la constante en `seq_roll.rs`. "Notas del patrón" son las raíces y extras de los steps con `on != 0`.

- [ ] **Step 4: Correr y ver que pasan**

Run: `cargo test -p nomad-app --test seq_roll`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add rust/nomad-app/src/seq_roll.rs rust/nomad-app/src/lib.rs rust/nomad-app/tests/seq_roll.rs
git commit -m "feat(seq): pure rules for the roll grid"
```

---

### Task 3: DIV y LEN directos en la vista rápida, fuera la rueda

**Files:**
- Modify: `rust/nomad-app/src/seq_view.rs`
- Test: `rust/nomad-app/tests/seq_view.rs`

**Interfaces:**
- Consumes: `selector` de `crate::widgets::selector` (`fn selector(ui, labels: &[&str], index: usize) -> Option<usize>`), `DIVS`, `division_label`.
- Produces: `seq_view_ui` sin rueda ni botones cíclicos. Se eliminan `next_division`, `next_length`, `wheel_command` y el uso de `wheel_notches` en este archivo.

- [ ] **Step 1: Reescribir los tests afectados** en `tests/seq_view.rs`:
  - Borrar `wheel_transposes_whole_chord_via_command` y las aserciones de `next_division` y `next_length` dentro de `pure_logic_matches_python` (el JSON de referencia queda intacto).
  - Reemplazar `div_len_buttons_cycle` por `div_selector_picks_directly`: click en el botón `1/2` deja `snap.division == 2.0` sin pasar por `1/8` ni `1/4`.
  - Agregar `len_drag_value_sets_length`: el LEN es un `egui::DragValue` de 1 a 16. Escribir 1 dispara `SeqLength { length: 1 }` en un solo evento (usar la forma de test de `DragValue` con kittest que ya use el repo; si no hay, simular doble click y teclear).

- [ ] **Step 2: Correr y ver que fallan**

Run: `cargo test -p nomad-app --test seq_view`
Expected: FAIL (`1/2` no existe como botón suelto).

- [ ] **Step 3: Implementar.** En `seq_view_ui`, reemplazar el botón `DIV` por `selector(ui, &labels, i)` con `labels = DIVS.map(|d| d.1)`, `i` = índice de la división más cercana a `snap.division`, y enviar `SeqDivision` al elegir. Reemplazar el botón `LEN` por una etiqueta `LEN` y un `DragValue::new(&mut len).range(1..=16)`, y enviar `SeqLength` al cambiar. Mantener `reg(..., "seq_div")` y `reg(..., "seq_len")` sobre esos controles (el test de ayuda los exige). Quitar el bloque de rueda sobre los steps y los imports sin uso.

- [ ] **Step 4: Correr y ver que pasan**

Run: `cargo test -p nomad-app --test seq_view --test help`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add rust/nomad-app
git commit -m "feat(seq): direct DIV/LEN, drop wheel transpose"
```

---

### Task 4: ventana, botón y atajo `S`

**Files:**
- Modify: `rust/nomad-app/src/seq_roll.rs`
- Modify: `rust/nomad-app/src/seq_view.rs` (botón de abrir)
- Modify: `rust/nomad-app/src/ui.rs` (estado, atajo, ventana)
- Modify: `rust/nomad-app/src/help.rs` (texto de las claves nuevas)
- Test: `rust/nomad-app/tests/seq_roll.rs`

**Interfaces:**
- Consumes: Task 2 (`ROWS`, `roll_base`, `cell_command`), `note_name` y `step_style` de `seq_view`, `Command::SeqLength`, `Command::SeqSwing`.
- Produces:
  - `#[derive(Default)] pub struct SeqRollState { pub open: bool, pub shift: i8 }`.
  - `pub fn seq_roll_window(ctx: &egui::Context, st: &mut SeqRollState, inst: &InstrumentView, model: &mut AppModel)`: dibuja el `egui::Window` si `st.open`.
  - `pub fn toggle_wanted(ctx: &egui::Context) -> bool`: `true` si se pulsó `S` sin modificadores y `!ctx.wants_keyboard_input()` (o el nombre equivalente en la versión de egui fijada).

- [ ] **Step 1: Escribir los tests que fallan** en `tests/seq_roll.rs`, con un harness como el de `tests/seq_view.rs` que dibuja `seq_roll_window` sobre una instancia real:
  - `s_key_toggles_open`: con `S` y nada enfocado, `toggle_wanted` es `true`; con un campo de texto enfocado, `false`.
  - `click_cell_adds_note`: abrir la ventana, click en la celda (step 3, nota de la fila 60) enciende el step 3 con raíz 60. Dar a la grilla una etiqueta accesible `seq grid` para ubicar su rect en kittest y calcular la celda por posición.
  - `click_occupied_cell_removes_note`: segundo click en la misma celda apaga el step.
  - `ruler_click_sets_length`: click en la regla sobre la columna 8 deja `snap.length == 8`.
  - `octave_buttons_shift_range`: ▲ sube la base de la grilla en 12 (verificable con `roll_base(snap, st.shift)`).

- [ ] **Step 2: Correr y ver que fallan**

Run: `cargo test -p nomad-app --test seq_roll`
Expected: FAIL por símbolos inexistentes.

- [ ] **Step 3: Implementar** `SeqRollState`, `toggle_wanted` y `seq_roll_window`. La ventana contiene, de arriba abajo: botones de octava ▲▼ que cambian `st.shift`, una regla con los números 1 a 16 (click fija `SeqLength`), y la grilla de `STEPS` columnas por `ROWS` filas con teclas de piano a la izquierda (`note_name` en las C), celdas de acorde en `GREEN` o `ACCENT` según velocity, columnas más allá de LEN atenuadas y el contorno del playhead (`PLAYHEAD`) usando el mismo cálculo de posición que `seq_view_ui`. Click en celda manda `cell_command` con shift como acento. Debajo, un slider de swing 0.0 a 0.6 que manda `SeqSwing`. En `seq_view.rs` agregar un botón `ROLL` junto a `CLEAR` que alterna `open`, y en `ui.rs` guardar `SeqRollState` en `NomadApp`, evaluar `toggle_wanted` cada frame y llamar a `seq_roll_window` sólo cuando hay un synth seleccionado (con batería seleccionada el atajo no hace nada). Registrar `reg(..., "seq_roll")` en el botón y agregar su texto en `help.rs`.

- [ ] **Step 4: Correr toda la suite de la app**

Run: `cargo test -p nomad-app`
Expected: PASS, incluido `help.rs` y `ui_smoke.rs`.

- [ ] **Step 5: Probar a mano**

Run: `cargo run -p nomad-app --release`
Expected: `S` abre y cierra la ventana; click agrega y saca notas; la rueda ya no scrollea ni transpone sobre los steps.

- [ ] **Step 6: Commit**

```bash
git add rust/nomad-app
git commit -m "feat(seq): floating sequencer window with piano-roll grid, S hotkey"
```
