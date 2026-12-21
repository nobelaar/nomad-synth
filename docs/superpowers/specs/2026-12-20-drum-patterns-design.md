# Patrones y cadena en la Machine Drum

Fecha: 2026-12-20. Estado: borrador, pendiente de aprobación.

Lo marcado **(mi decisión)** no lo pidió ni confirmó el usuario.

## Intención y por qué

Hoy todo termina sonando a techno. El usuario quiere bocetar ideas, tocar en vivo y jugar con
techno, pop, rock y folklore, y experimentar con ritmos le parece crucial. Hoy la batería tiene
un solo compás fijo de 16 pasos. Es la primera de tres etapas; después vienen un sampler con
teclas MIDI asignables y más flexibilidad de sonido con kits por estilo.

## Objetivos

- Varios patrones por Machine Drum, cada uno con su largo.
- Una línea de texto que arma la canción: `A*3 F B*4`.
- En vivo, un botón por patrón: el elegido entra cuando termina el que suena.
- Guardarlo en presets; los presets actuales siguen cargando.

## No objetivos

- Sampler, sonidos nuevos, kits, presets de fábrica por estilo (etapas siguientes).
- Cadena en el Synth y escenas globales. La cadena es una lista `(patrón, veces)` para que
  después se puedan sumar.
- Grupos anidados en el texto (`(A B)*2`).
- Lanzar patrones desde MIDI.
- Tresillos; y pistas que giren libres más allá del final del patrón **(mi decisión)**.
- Swing por patrón: sigue siendo uno por máquina **(mi decisión)**.

## Anti-objetivos

- Que armar un solo compás sea más complicado que hoy.
- Que un cambio de patrón saltee o repita golpes, o que la batería se corra del tempo de los
  instrumentos que comparten el reloj.
- Asignar o liberar memoria en el hilo de audio.

## Enfoques

| Enfoque | A favor | En contra |
|---|---|---|
| **a + c: slots, línea de texto y botones en vivo** (elegido) | La grilla se mantiene; el texto da lo programático | El texto solo ordena, no escribe ritmos |
| b: todo como texto, live coding | Lo más potente | Otra forma de usar la app |
| Escenas globales (drums + synth juntos) | Canciones enteras | Capa extra; queda para después |

## Diseño

### Patrones
- 8 slots, `A` a `H` **(mi decisión)**.
- Cada uno: 6 filas, largo de 1 a 32 pasos de 1/16, y agrupado visual de 3 o 4 pasos
  (para leer un 6/8 o un 4/4; no cambia el sonido). 3/4 = 12 pasos, 5/4 = 20.
- Cada pista puede tener un largo propio más corto que el del patrón: se repite adentro y vuelve
  a empezar con el patrón (bombo en 16, hat en 12). Por defecto, el del patrón **(mi decisión)**.
- La batería usa su propia constante de 32 pasos; `STEPS = 16` del Synth no cambia.
- Achicar el largo no borra los pasos que quedan afuera.

### Cadena
- Texto: letras `A`-`H`, `*n` opcional (1 a 99), separadas por espacios; minúsculas valen.
  Máximo 64 entradas.
- La GUI lo interpreta y manda al audio un arreglo de tamaño fijo. Texto inválido: se avisa
  y sigue la cadena anterior.
- Interruptor `CADENA`. Apagado, repite un patrón.

### Tiempo
- La posición es función de la posición del reloj: con la cadena prendida,
  `pulsos mod duración_total` da entrada, patrón y paso. Así PLAY empieza por la primera
  entrada, y un instrumento que sigue un reloj o entra a mitad cae donde corresponde.
- Un patrón dura `largo × 1/16`. El swing se calcula sobre la grilla global del reloj, no
  desde el inicio del patrón, para que un largo impar no cambie la duración.
- Cambiar la cadena o un largo en marcha recalcula la posición sin repetir golpes (el mismo
  cuidado que el arreglo de `DIV` del secuenciador).
- Sin cadena, la máquina recuerda el patrón y el pulso en que empezó; el siguiente entra al
  terminar el actual.
- Lo que suena y lo que se dibuja salen del mismo estado: el espejo publica patrón y paso.

### Pantalla
```
PATRÓN [A][B][C][D][E][F][G][H]   LARGO 16   GRUPO 4   DUPLICAR  CLEAR
CADENA [on]  A*3 F B*4                                   SWING
KICK   ◯ ◯ ◯  ■□□□ ■□□□ ■□□□ ■□□□   [1-16][17-32]
```
- Clic en un slot: se edita ese patrón. Con la batería andando, además queda en espera y entra
  al terminar el actual; eso apaga `CADENA` **(mi decisión)**.
- `Shift` + clic: editar sin tocar lo que suena.
- Al prender `CADENA`, arranca desde el principio cuando termina el patrón actual.
- La grilla muestra el patrón en edición; el cursor de reproducción aparece solo si es el que
  suena. El slot que suena y el que espera se marcan distinto. Con la cadena prendida la
  edición sigue a lo que suena hasta que elijas un slot a mano.
- Más de 16 pasos: dos páginas (para entrar en 1366 px) **(mi decisión)**.
- `DUPLICAR` copia al primer slot vacío. `CLEAR` borra el patrón en edición.

### Presets
- Guardan patrones, largos (del patrón y de cada pista), agrupado, cadena y si está prendida.
- Un preset viejo (6 filas de 16) carga como `A`, largo 16, cadena apagada; los otros slots
  quedan vacíos.
- Las pruebas que comparan byte a byte con los presets de Python cambian a propósito; esas
  referencias ya no se regeneran.

### MCP
- `drum_set_step` y `drum_clear` suman `pattern` opcional (por defecto `A`); `step` pasa a 0-31.
- Nuevas: `drum_pattern` (largos, agrupado), `drum_chain` (texto, on/off), `drum_select`.

## Pruebas
- Núcleo: cadena con largos distintos, pista más corta que su patrón, largo impar con swing, seguidor que entra a mitad,
  cambio en vivo sin golpes dobles ni perdidos.
- `no_alloc`: un cambio de patrón en el borde.
- Presets: viejo carga; nuevo va y vuelve igual.
- GUI y MCP: slots, texto inválido, páginas.

## Queda para quien lo construya
Estructuras internas, nombres de comandos y el dibujo exacto de los botones.
