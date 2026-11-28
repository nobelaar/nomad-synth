# Arpegiador por synth

Fecha: 2026-11-28. Estado: aprobado el 2026-11-28 ("go on"). Transporte parado: se tomó la opción (b), clock de respaldo, por ser la recomendada; el usuario no la eligió explícitamente.

## Intención y por qué

Hoy cada synth solo suena "una tecla = una nota" o con el secuenciador de patrón fijo. Falta
la herramienta más básica para tocar en vivo: mantener un acorde y que se recorra solo, en
tempo. Es el primero de dos pedidos (el segundo, más síntesis en la Machine Drum, va aparte).

## Objetivos

- Un arpegiador por synth que toma las teclas apretadas y las recorre sincronizado al clock.
- Modos: up, down, up-down, random, as-played. Octavas 1 a 4. División y gate. Latch.
- Control desde la GUI (panel chico junto al secuenciador) y desde el MCP.
- Todo en el hilo de audio sin alocar (hay un test `no_alloc.rs` que lo vigila).

## No objetivos

- Que el arpegiador viva en presets (el formato de preset no cambia en esta etapa).
- Más divisiones que las cinco existentes (`DIVISIONS`: 1/16 a 4 beats). Sin swing.
- Modos chord, random-octave, patrones rítmicos o por-paso de velocity.
- Arpegiador en la Machine Drum (es de synths).
- Tocar el código Python: es el original del port; solo Rust.

## Anti-objetivos

- Notas colgadas: al apagar el arp, parar el clock, hacer panic o cerrar el instrumento no
  puede quedar ninguna nota sonando.
- Que arpegiador y secuenciador suenen a la vez sobre el mismo synth.
- Que prender el arp mientras hay una tecla apretada la deje sonando fija.

## Enfoques considerados

1. **Módulo `Arpeggiator` propio, hermano de `StepSequencer` (elegido).** Mismo protocolo
   (`poll`, `frames_to_event`, `advance`, `NoteSink`), sincronizado con el clock de audio.
2. Reusar `StepSequencer` reescribiendo su patrón con las teclas apretadas: pisa el patrón
   del usuario, sin latch, atado a 16 pasos. Descartado.
3. Hacerlo en la capa MIDI de la app: sirve a todos los instrumentos pero el timing sale del
   hilo de control, con jitter. Descartado.

## Diseño

**Núcleo: `rust/nomad-core/src/arp.rs` (nuevo).**
- `enum ArpMode { Up, Down, UpDown, Random, AsPlayed }`.
- `struct Arpeggiator { enabled, mode, octaves (1..=4), latch, gate (0.05..=1.0, como el
  secuenciador), grid: StepGrid, ... }`. La grilla usa `StepGrid::new(division, 1, 0.0)`:
  con `length = 1` el `StepTracker` dispara en cada frontera de división, sin patrón.
- Estado de teclas, todo de tamaño fijo: `down: u128` (físicamente apretadas), `set: u128`
  (las que se arpegian; con latch puede tener teclas ya soltadas), `order: [u8; 16]` + `n`
  (orden de pulsación, para as-played; tope 16 teclas, las extra se ignoran) y `vel: [u8; 128]`.
- Con latch, al apretar una tecla cuando no hay ninguna física abajo, `set` se vacía primero
  (empieza un acorde nuevo). Sin latch, `set == down`.
- La secuencia se calcula por índice sin alocar: una función pura `note_at(mode, notes,
  octaves, i, rng)` donde `notes` sale de `set` (ordenadas ascendente, u otro orden en
  as-played) y la lista expandida es cada nota + 12 × octava, descartando lo que pase de 127.
  Up recorre `i mod L`. Down la invierte. Up-down rebota sin repetir los extremos (período
  `2L-2`, y `1` si `L = 1`). Random usa `rng.rs` con semilla fija. As-played recorre el orden
  de pulsación y apila las octavas.
- Cada paso: apaga la nota anterior, suena la siguiente con la velocity de su tecla, y
  agenda el apagado en `gate × step_beats × 60 × sr / bpm` frames (misma cuenta que el
  secuenciador). `frames_to_event` devuelve el mínimo entre la próxima frontera y el apagado.
- El índice vuelve a 0 cuando `set` pasa de vacío a no vacío, así que arranca por abajo.
- Si `set` queda vacío (sin latch al soltar todo) se apaga la nota que suena en el acto.
- Apagar el latch con teclas ya soltadas colapsa `set` a `down`: si no, esas teclas quedarían
  arpegiándose sin forma de pararlas salvo apagando el arp.
- Si la lista expandida queda vacía (todas las notas + octavas pasan de 127) no suena nada ese
  paso; `note_at` no debe dividir por cero ni indexar fuera de rango.
- `release` (panic, apagar, cerrar) apaga la nota que suena y vacía `set` y `down`, para que
  un latch no sobreviva a un panic.

**Integración en `Synth` (`synth.rs`).**
- `pub arp: Arpeggiator`.
- `note_on`/`note_off`: con el arp prendido, las teclas van a `arp.key_down/key_up` y **no** a
  `vm`. `live` se sigue actualizando. El secuenciador en REC sigue grabando como hoy.
- `set_arp_enabled(on)` y `set_seq_enabled(on)` (nuevos) garantizan la exclusión mutua:
  prender uno apaga el otro. `Command::SeqEnabled` (`nomad-runtime/src/core.rs:326`) pasa a
  usar `set_seq_enabled`. Hoy también escriben `sequencer.enabled = true` directo `bench.rs:80`
  y `scene.rs:69` (escena de demo y benchmark); no pasan por el comando, pero el arp nace
  apagado, así que no rompen la exclusión y se dejan como están. Los presets no lo tocan.
- Al prender el arp, las teclas de `live` se pasan al arp (velocity 100) y se sueltan del
  `vm`, para no dejar una tecla apretada sonando fija. Al apagarlo, se suelta lo que el arp
  tenía sonando; las teclas que sigan apretadas vuelven a sonar al volver a pulsarlas
  (atajo aceptado: no se re-disparan solas).
- `panic`: también `arp.release`. `poll_arp`, `frames_to_event` y `advance` se suman a los
  hooks del secuenciador que ya llama `engine.rs` (`poll`, `frames_to_event`, `advance`).

**Transporte parado (DECISIÓN ABIERTA).** El `StepTracker` no dispara con el clock parado, y
el PLAY/STOP es el clock del instrumento. Opciones:
- (a) El arp solo suena con PLAY. Simple y coherente con SEQ, pero apretar una tecla con el
  arp prendido y sin PLAY no suena nada.
- (b) **Recomendada:** el arp lleva un clock propio de respaldo. Si el clock efectivo no
  corre, usa el suyo (arranca al primer `set` no vacío, se para al vaciarse, avanza en
  `advance`); si corre, se engancha a la grilla de ese clock. Es como un arpegiador de
  hardware: suena siempre y, si hay transporte, queda en fase con él. Cuesta unas 30 líneas.
  Detalles que el implementador debe resolver, porque `advance(n)` solo recibe frames:
  el clock de respaldo necesita su propio `clock_id` para el `StepTracker`; copia el `bpm` del
  clock efectivo en cada `poll` (también cuando está parado) y `frames_to_event` lo usa sin
  mutar; al pasar de respaldo a transporte (o al revés) el tracker "se une a mitad de paso" y
  espera la próxima frontera, así que no hay doble disparo, pero sí un hueco de a lo sumo un paso.
- (c) Apretar una tecla arranca el PLAY del instrumento. Tiene un efecto lateral sobre el
  transporte y no funciona si el instrumento sigue el clock de otro.

**Comandos y mirror (`nomad-runtime`, `mirror.rs`).**
- `Command::Arp { id, setting: ArpSetting }` con `ArpSetting::{Enabled(bool), Mode(ArpMode),
  Octaves(u8), Division(f64), Gate(f64), Latch(bool)}`. Se sanean igual que los `Seq*`
  (clamp, `snap_division`, no finitos ignorados). Un solo comando evita seis variantes casi
  iguales.
- El mirror suma `arp_enabled, arp_mode, arp_octaves, arp_division, arp_gate, arp_latch`
  como los `seq_*`, con un snapshot para la GUI.

**GUI (`nomad-app/src/arp_view.rs`, nuevo).** Una fila al lado de la vista rápida del
secuenciador (el implementador decide el lugar exacto en `ui.rs` y `synth_layout.rs`):
botón `ARP`, selector de modo (5), `OCT` 1 a 4, `DIV` (mismo control que el secuenciador),
`GATE` y botón `LATCH`. Solo lee el mirror y manda `Command::Arp`. Registra ayuda en
`help.rs` como el resto. Las reglas puras (etiquetas, rangos) van en funciones testeables
sin egui.

**MCP (`mcp/tools.rs`).** Herramienta `arp_enable` (como `seq_enable`) y `arp_config` con
campos opcionales mode, octaves, division, gate, latch. `get_state` suma `arp_enabled`.

## Restricciones

- Sin alocar ni bloquear en `render`: arrays de tamaño fijo. Se extiende `no_alloc.rs`.
- Sin cambios al formato de presets ni al Python.
- La UI y el MCP solo mandan `Command::*` y leen el mirror.

## Pruebas

- Unitarias de `note_at`: los 5 modos, 1 a 4 octavas, tope 127, 1 tecla (up-down no divide
  por cero), as-played conserva el orden.
- Con un `NoteSink` falso (el trait ya existe): secuencia exacta de `note_on/note_off` y
  temporización del gate; latch (acorde nuevo reemplaza al anterior); vaciado de teclas
  apaga la nota; PLAY detenido no deja notas colgadas; `panic` y `close_now` limpian.
- Integración en `Synth`: con el arp prendido la tecla no suena directo; exclusión con SEQ en
  ambos sentidos; prender con una tecla apretada.
- `no_alloc.rs`: `busy_engine()` (línea 72) hoy deja prendido solo el secuenciador; hay que
  armar una variante con el arp prendido y teclas apretadas, y pasarla por `render` y por los
  comandos `Arp`. `NumpyRng` (`rng.rs`) no aloca al sortear (`next_u64`/`random`), pero se
  construye una sola vez en `Arpeggiator::new`, nunca en el hilo de audio. `mcp_tools.rs` cubre las dos herramientas nuevas.
  Una prueba de la fila de GUI al estilo de `seq_view.rs`.

## Para el implementador

- Lugar exacto de la fila `arp_view` en el layout.
- Semilla y generador para Random (el de `rng.rs`), determinista para poder testear.
- Si el estado de latch debe sobrevivir a apagar y prender el arp (mi propuesta: no).
