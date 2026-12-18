# Playground guide

The playground compiles your program as you type, in your browser. It looks at the names and types of the functions you
export, and decides what to show.

| You export | You get |
|---|---|
| `pixel` | a picture, or an animation |
| `sound` | a button that plays it |
| `start`, `step` and `draw` | a game |
| `main` | its value |
| any other function | a form to call it with your own arguments |

A program can have more than one of these.

## Pictures

`pixel` gives the colour of a point. `x` runs from 0 at the left to 1 at the right, and `y` from 0 at the top to 1 at the
bottom.

```muru live
export pixel : (f64, f64) -> (f64, f64, f64)
pixel(x, y) =
  if (i32(x * 8) + i32(y * 8)) % 2 == 0 then (0.95, 0.9, 0.8)
  else (0.45, 0.3, 0.2)
```

The colour is red, green and blue from 0 to 1. It can also be a single `i32` written as `0xRRGGBB`, the way colours are
written in CSS:

```muru live
export pixel : (f64, f64) -> i32
pixel(x, y) = if x + y < 1 then 0x0b5f54 else 0xffd166
```

## Animation

With three parameters, the third is the time in seconds since the program started.

```muru live
import math from "math.wasm"

export pixel : (f64, f64, f64) -> (f64, f64, f64)
pixel(x, y, time) =
  height = 0.5 + math.sin(x * 8 + time * 2) * 0.15
  if y < height then (0.75, 0.88, 0.95) else (0.1, 0.35, 0.55)
```

With five, the last two are the position of the pointer, from 0 to 1 like `x` and `y`. It starts in the middle.

```muru live
import math from "math.wasm"

export pixel : (f64, f64, f64, f64, f64) -> (f64, f64, f64)
pixel(x, y, _, mx, my) =
  light = 0.15 / (0.1 + math.hypot(x - mx, y - my))
  (light, light * 0.8, light * 0.5)
```

An animation that your computer can't draw smoothly at 512 × 512 points is drawn with fewer. If your system is set to
reduce motion, animations wait for you to press Play.

## Sound

`sound` gives the position of the loudspeaker, from -1 to 1, at a time in seconds. The playground calls it about 48,000
times for every second of sound. A sine wave is a pure tone; this one is the A that orchestras tune to:

```muru
import math from "math.wasm"

export sound : f64 -> f64
sound(t) = math.sin(t * 440 * math.tau) * 0.3
```

Edits are heard while it plays, without starting again.

## Games

A game has a **state**: a value that holds everything about one moment. It can be any type, and three functions use it.

| Function | Type | |
|---|---|---|
| `start` | `State` | the first state |
| `step` | `(State, i32) -> State` | the next state, 60 times a second |
| `draw` | `(State, f64, f64) -> (f64, f64, f64)` | the colour of a point |

The second argument of `step` holds the keys that are down. Each key is one bit, so test it with `&`:

| Key | Bit |
|---|---|
| left, or A | 1 |
| right, or D | 2 |
| up, or W | 4 |
| down, or S | 8 |
| space, or touching the picture | 16 |

This is a complete one. Click the picture and move the square with the arrow keys:

```muru
type State = (f64, f64)

export start : State
start = (0.5, 0.5)

export step : (State, i32) -> State
step((x, y), keys) =
  (x + held(keys, 2) - held(keys, 1), y + held(keys, 8) - held(keys, 4))

held(keys, bit) = if keys & bit != 0 then 0.01 else 0

export draw : (State, f64, f64) -> (f64, f64, f64)
draw((sx, sy), x, y) =
  if abs(x - sx) < 0.05 and abs(y - sy) < 0.05 then (1, 0.8, 0.2)
  else (0.1, 0.15, 0.2)
```

If you edit a game while it runs, it carries on from the same state, unless you change the state's type. Start again goes
back to `start`.

There are no arrays yet, so a board has to fit in numbers. The [Game of Life](/#life) keeps 256 cells in four `i64`.

## Calling functions

Other exported functions get a form. `i64` values keep all of their digits.

```muru
export power : (i64, i32) -> i64
power(_, 0) = 1
power(x, n) if n % 2 == 0 = power(x * x, n / 2)
power(x, n) = x * power(x, n - 1)
```

## Limits

- A program that runs for more than 5 seconds without giving an answer is stopped.
- Imports are the [libraries](/libraries.html) that come with Murulang. Your own modules work with the
  [command line](/javascript.html#the-muru-command).
- Your program is kept in this browser. Copy link puts all of it in the address, so nothing is stored on a server.

## Keys in the editor

Tab indents, and Shift+Tab goes back. Press Escape and then Tab to move out of the editor with the keyboard.
