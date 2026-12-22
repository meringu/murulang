# Playground guide

The playground compiles and runs your program as you type. The compiler runs in your browser, and your program isn't
sent to a server.

| Your program has | You get |
|---|---|
| `main` | its value |
| `main!` | what it does: text it prints, a page with buttons and fields, a picture, a sound, a game |
| other exported functions | a form to call each with your own arguments |

`main!` can use all of the [libraries](/libraries.html). `std/browser` has the functions for text, buttons and fields,
drawing, keys, the pointer and sound, and works the same on [your own page](/javascript.html#pages-drawing-games-and-sound).

The examples here also import five files that aren't a part of Murulang. They are ordinary programs in Murulang. Open them
in the example menu under "To import" to read them, and copy them to use them elsewhere.

| File | For |
|---|---|
| `canvas.muru` | pictures, animations and shapes |
| `game.muru` | games |
| `color.muru`, `noise.muru`, `vec.muru` | working out colours, random numbers, and points in space |

## Pictures

`canvas.picture!` takes a function that gives the colour of a point. `x` runs from 0 at the left to 1 at the right, and
`y` from 0 at the top to 1 at the bottom. The colour is red, green and blue from 0 to 1.

```muru live
import "canvas.muru"

main! = canvas.picture!(board)

board(x, y) =
  if (i32(x * 8) + i32(y * 8)) % 2 == 0 then (0.95, 0.9, 0.8)
  else (0.45, 0.3, 0.2)
```

## Animation

The function for `canvas.animate!` gets the time in seconds since the program started as a third argument.

```muru live
import "canvas.muru"
import std/math

main! = canvas.animate!(sea)

sea(x, y, time) =
  height = 0.5 + math.sin(x * 8 + time * 2) * 0.15
  if y < height then (0.75, 0.88, 0.95) else (0.1, 0.35, 0.55)
```

The one for `canvas.follow!` also gets the position of the pointer, from 0 to 1 like `x` and `y`. It starts in the
middle.

```muru live
import "canvas.muru"
import std/math

main! = canvas.follow!(lamp)

lamp(x, y, _, px, py) =
  light = 0.15 / (0.1 + math.hypot(x - px, y - py))
  (light, light * 0.8, light * 0.5)
```

An animation that your computer can't draw smoothly at 512 × 512 points is drawn with fewer. If your system is set to
reduce motion, animations wait for you to press Play.

## Shapes and text

Some things are easier to draw one after the other. These functions do that, with the same positions from 0 to 1.

| Function | Draws |
|---|---|
| `canvas.clear!(colour)` | the whole picture in one colour |
| `canvas.box!(left, top, width, height, colour)` | a rectangle |
| `canvas.disc!(x, y, radius, colour)` | a circle |
| `canvas.stroke!((x1, y1), (x2, y2), width, colour)` | a line |
| `canvas.write!(x, y, size, text, colour)` | text, with its middle at the point |

```muru live
import "canvas.muru"
import std/list

main! =
  canvas.clear!((0.95, 0.93, 0.88))
  list.each!(list.range(0, 6), ring!)
  canvas.write!(0.5, 0.92, 0.07, "Six discs", (0.2, 0.2, 0.25))

ring!(n) =
  light = f64(n) / 6
  canvas.disc!(0.5, 0.45, 0.36 - light * 0.36, (0.2 + light * 0.75, 0.45, 0.5 - light * 0.3))
```

`canvas.film!` calls a function for every frame, with the time in seconds. That function draws whatever it likes.

```muru live
import "canvas.muru"
import std/math

main! = canvas.film!(draw!)

draw!(time) =
  canvas.clear!((0.1, 0.12, 0.2))
  height = abs(math.sin(time * 3))
  canvas.box!(0.35, 0.88, 0.3, 0.02, (0.25, 0.3, 0.45))
  canvas.disc!(0.5, 0.8 - height * 0.6, 0.08, (1, 0.6, 0.3))
```

## Sound

`browser.play!` takes a function that gives the position of the loudspeaker, from -1 to 1, at a time in seconds. The
playground calls it about 48,000 times for every second of sound. A sine wave is a pure tone; this one is the A that
orchestras tune to:

```muru
import std/browser
import std/math

main! = browser.play!(t => math.sin(t * 440 * math.tau) * 0.3)
```

Press Play sound to hear it. Edits are heard while it plays, without starting again.

## Without the files

This draws and listens with `std/browser` alone. `browser.run!` takes a first state, and a function that gives the next
state for each event: a frame, a key or the pointer. Move the pointer over the picture:

```muru live
import std/browser
import std/math

main! = browser.run!((0, 0), next!)

next! : ((f64, f64), browser.Event) -> (f64, f64)
next!(_, browser.PointerMove(x, y)) = (x, y)
next!((x, y), browser.Frame(_)) =
  browser.color!((0.1, 0.15, 0.2))
  browser.fill_rect!(0, 0, browser.width!, browser.height!)
  browser.color!((1, 0.8, 0.2))
  browser.begin_path!
  browser.arc!(x, y, browser.width! / 12, 0, math.tau)
  browser.fill!
  (x, y)
next!(place, _) = place
```

## Games

A game has a **state**: a value that holds everything about one moment. It can have any type. `game.play!` takes the
first state and two functions:

- one that gives the next state from the last one and the keys that are down, 60 times a second
- one that draws a state

This is a complete game. Click the picture and move the square with the arrow keys:

```muru
import "canvas.muru"
import "game.muru"

main! = game.play!((0.5, 0.5), step, draw!)

step((x, y), keys) =
  up = if game.held(keys, game.up) then 0.01 else 0
  down = if game.held(keys, game.down) then 0.01 else 0
  (x + game.across(keys) * 0.01, y + down - up)

draw!((x, y)) =
  canvas.clear!((0.1, 0.15, 0.2))
  canvas.box!(x - 0.05, y - 0.05, 0.1, 0.1, (1, 0.8, 0.2))
```

The keys are `game.left`, `game.right`, `game.up`, `game.down` and `game.space`. A, D, W and S work like the arrows, and
touching the picture is the same as space. [Snake](/#snake) keeps its state in lists, and
[Breakout](/#breakout) its bricks.

## Buttons and fields

`browser.app!` takes a first state and two functions: one that gives the next state for each event, and one that gives the
elements that the page shows for a state. The page changes only where the elements are different.

```muru
import std/browser
import std/bytes

main! = browser.app!(0, next!, page)

next!(count, browser.Click("more")) = count + 1
next!(count, browser.Click("less")) = count - 1
next!(count, _) = count

page(count) = [
  browser.Heading("Counter"),
  browser.Text(bytes.from_int(count)),
  browser.Row([browser.Button("less", "One less"), browser.Button("more", "One more")]),
]
```

| Element | Shows | Events |
|---|---|---|
| `Heading(text)`, `Text(text)` | a heading, a paragraph | |
| `Link(text, address)` | a link to a website or an e-mail address | |
| `Button(name, text)` | a button | `Click(name)` |
| `Field(name, label, value)` | a field for a line of text | `Typed(name, value)` after each change, `Entered(name)` for the Enter key |
| `Lines(name, label, value)` | a field for several lines | `Typed(name, value)` |
| `Checkbox(name, label, checked)` | a box to tick | `Checked(name, checked)` |
| `Choice(name, label, options, chosen)` | a list to choose from | `Typed(name, option)` |
| `Row(elements)` | elements beside each other | |

A field shows the value that the program gives it. If the state doesn't change when somebody types, the field goes back to
what it had. The [to-do list](/#todo) keeps its tasks in records.

`browser.load!(name, address)` gets a file. The event `Loaded(name, contents)` follows, with `Some` of the bytes, or `None`
if it didn't work. In the playground, a program can load files only from murulang.henare.dev. This one shows the size
of the file with the examples:

```muru
import std/browser
import std/bytes

main! =
  browser.app!("Loading", next!, words => [browser.Text(words)])
  browser.load!("list", "/examples.json")

next!(_, browser.Loaded(_, Some(file))) = bytes.from_int(i64(len(file))) ++ " bytes"
next!(_, browser.Loaded(_, None)) = "It couldn't be loaded."
next!(words, _) = words
```

## Text

What a program prints appears above its other results. Errors that it prints with `io.warn!` are red.

```muru prints = 1, 2, 3, liftoff!
import std/bytes
import std/io
import std/list

main! =
  list.each!([1, 2, 3], n => io.print!(bytes.from_int(n) ++ ", "))
  io.print!("liftoff!\n")
```

There are no files and nothing to read here. For those, use the [`muru` command](/javascript.html#the-muru-command).

## Calling functions

Exported functions that take numbers and bools get a form. `i64` values keep all of their digits.

```muru
export power : (i64, i32) -> i64
power(_, 0) = 1
power(x, n) if n % 2 == 0 = power(x * x, n / 2)
power(x, n) = x * power(x, n - 1)
```

## Limits

- A program that runs for more than 5 seconds without finishing or drawing a frame is stopped.
- A program can import the libraries and the examples, but not a file from your computer.
- Your program is saved in this browser, on this computer. Copy link makes an address with the whole program after the `#`.
  Browsers don't send that part to a server, and anyone who opens the link gets the program.
- A module that you download runs on any page with `browser.js`.
  [Using it from JavaScript](/javascript.html#pages-drawing-games-and-sound) shows how.

## Keys in the editor

Tab indents, and Shift+Tab goes back. Press Escape and then Tab to move out of the editor with the keyboard.
