# Ventana del secuenciador (piano roll) y LEN/DIV directos

Fecha: 2026-11-24. Estado: pendiente de aprobación.

## Intención y por qué

La edición de notas del secuenciador (`rust/nomad-app/src/seq_view.rs`) es mala: la rueda
sobre un step transpone el acorde un semitono por notch, y la misma rueda scrollea la
ventana. No da precisión y se pelea con el scroll. Además LEN y DIV rotan al hacer click,
así que ir de LEN 1 a 16 obliga a pasar por todos los valores intermedios.

## Objetivos

- Editar notas y acordes con el mouse sobre una grilla de pitch (mini piano roll).
- Una ventana del secuenciador que se abre y cierra con un atajo, para el synth seleccionado.
- La vista rápida actual queda como control de bolsillo.
- LEN y DIV se eligen directo, sin ciclar.

## No objetivos

- Carril de velocity, edición por arrastre de duración o selección múltiple.
- Ventana real del sistema (viewport aparte, segundo monitor). La grilla es un widget
  independiente para poder moverla a un viewport después.
- Cambiar el motor: sólo se agrega un comando.

## Anti-objetivos

- Que la rueda siga editando notas o scrolleando a la vez.
- Que el atajo se dispare mientras se escribe en un campo de texto.

## Enfoques considerados

1. Botón `ROLL` que despliega la grilla debajo de los steps. Simple, pero empuja el layout.
2. Editor de un solo step en un popover. Compacto, pero no es un piano roll y no ve el patrón.
3. **Elegido:** ventana flotante `egui::Window` con el secuenciador completo. No toca el
   layout. Se descartó el viewport del sistema por el costo extra (input y cierre aparte).

## Diseño

**Vista rápida** (`seq_view_ui`, existente). Queda SEQ, REC, REST, GATE, CLEAR y los
16 steps. Se quita la rueda sobre steps. DIV y LEN dejan de ciclar y se eligen directo
aquí mismo (DIV: fila de 5 botones; LEN: valor que se arrastra o escribe, 1 a 16).
Hay un botón que abre la ventana. (Ajuste del 2026-11-24: DIV y LEN directos viven en la
vista rápida, no en la ventana, porque ahí se controlan y la ayuda ya los registra ahí.)

**Ventana** (nueva, módulo propio junto a `seq_view.rs`). `egui::Window` ligada al
instrumento seleccionado. Si el seleccionado cambia con la ventana abierta, muestra el
nuevo. Contiene:
- Grilla de 16 columnas por unas 2 octavas de filas, con teclas de piano a la izquierda
  y playhead. El rango se centra solo en las notas del patrón y se desplaza con botones
  de octava ▲▼, nunca con la rueda.
- Click en celda vacía: agrega la nota al step. Si el step estaba apagado, lo prende
  con velocity 100 y esa nota como raíz. Click en celda ocupada: la saca. Shift+click: acento.
- Regla numerada sobre la grilla: click en una columna fija LEN en ese valor.
- Swing: control para el comando `SeqSwing`, que hoy no tiene UI.

**Atajo.** `S` abre y cierra la ventana. Se ignora si un campo de texto tiene el foco.
Hoy sólo se usan F1 y Esc, y el teclado de notas es el de pantalla, así que no choca.
Es una decisión mía, no acordada.

**Motor.** Nuevo `Command::SeqRemoveNote { id, step, note }` y su método en
`nomad-core/src/sequencer.rs`. Si se saca la raíz, se promueve una nota extra a raíz.
Si no quedan notas, el step se apaga. Agregar usa `SeqAddNote` y `SeqSetStep`.
LEN usa `SeqLength`, DIV usa `SeqDivision`, swing usa `SeqSwing`.

**Servidor MCP.** Fuera de alcance. Se puede sumar una herramienta de remove aparte.

## Restricciones

- La UI sólo lee el mirror (`seq_snapshot`) y manda `Command::*`, como `seq_view.rs`.
- Las reglas puras (nota por celda, rango centrado, celda por click) van en funciones
  testeables sin egui, como el resto de `seq_view.rs`.

## Para el implementador

- Qué hace exactamente la promoción de raíz con el orden del acorde.
- Cómo se guarda la visibilidad de la ventana y el rango de octavas (estado de UI, no preset).
- Colores y tamaño de celda, siguiendo `theme.rs`.
