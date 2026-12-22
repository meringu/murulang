# Using it from JavaScript

A compiled program is an ordinary WebAssembly module. If it has no effects, it has no imports, and you can load it as it
is. If it prints, draws or reads files, it calls functions that its host provides, and the host can be your page.

## On a web page

Write some functions and export them:

```muru
import std/math

export distance : (f64, f64, f64, f64) -> f64
distance(x1, y1, x2, y2) = math.hypot(x2 - x1, y2 - y1)

export divide : (i32, i32) -> (i32, i32)
divide(a, b) = (a / b, a % b)
```

Download the `.wasm` file from the playground, or run `muru build shapes.muru`. Then load it:

```js
const { instance } = await WebAssembly.instantiateStreaming(fetch('shapes.wasm'));
const { distance, divide } = instance.exports;

distance(0, 0, 3, 4);              // 5
const [q, r] = divide(17, 5);      // 3 and 2
```

`instantiateStreaming` needs the server to send the file as `application/wasm`. Most do.

## How values translate

| Murulang | Argument from JavaScript | Result in JavaScript |
|---|---|---|
| `i32` | number | number |
| `i64` | BigInt | BigInt |
| `f32`, `f64` | number | number |
| `bool` | `true`, `false`, 1 or 0 | 1 or 0 |
| `(A, B)` | each part as its own argument | an array; nested tuples are flattened |
| `bytes` | not possible | an array of three numbers, described below |

Constants are exported as functions without arguments, so `export limit : i32` is read with `limit()`.

Text as a result is a place in the module's memory. The second number is its address and the third its length:

```js
const [, at, length] = instance.exports.greeting();
new TextDecoder().decode(new Uint8Array(instance.exports.memory.buffer, at, length));
```

Functions that take text, lists or other functions, or that give lists, can't be called from outside the program.

## Pages, drawing, games and sound

Programs that use [`std/browser`](/libraries.html#std-browser) need [`browser.js`](/browser.js) on the page. It is one file
without dependencies. Copy it next to your module:

```html
<canvas width="512" height="512"></canvas>
<script type="module">
  import { Player } from './browser.js';

  const player = new Player(document.querySelector('canvas'));
  await player.start(await WebAssembly.compileStreaming(fetch('game.wasm')));
</script>
```

Text, buttons and fields go into a `<div>` after the canvas, or into an element that you choose. A program that draws nothing
needs no canvas:

```js
const player = new Player(undefined, { page: document.querySelector('main') });
```

They are ordinary elements without styles: `h2`, `p`, `a` and `button`, a `div` with the class `field` around each label and
its `input`, `textarea` or `select` (and `check` for a checkbox), and one with the class `row` for a `Row`.

The playground is made with the same file. The program runs in a worker, so your page keeps responding while it calculates.

| | |
|---|---|
| `await player.start(module)` | runs `main!`; gives an object that says whether the program is `running`, has `drawn`, shows elements in a `page`, wants `keys`, or offers a `sound` |
| `player.pause()`, `player.resume()` | stop and continue the frames |
| `player.listen()`, `player.silence()` | play and stop the sound that the program offers; browsers allow it only after a click or a key |
| `player.key('ArrowLeft', true)` | a key goes down, or with `false` up, for buttons on your page |
| `player.stop()` | ends the program |
| `player.onprint = (parts) => ...` | gets what the program prints, as pairs of 1 (or 2 for errors) and a text; without it, that goes to the console |
| `player.onerror = (message) => ...` | gets a sentence that says what went wrong |

A step that takes more than 5 seconds is stopped. `new Player(canvas, { limit: 0 })` never stops one.

`browser.load!` uses `fetch`, so your page has the same access as with JavaScript of its own. For anything else on the page,
give your program functions of your own, as described next.

## What a program asks for

A program with a `main!` exports `_start`, which runs it. What it uses from its host are its imports. This one calls two
functions that your page has to provide, [declared with `host`](/reference.html#functions-of-the-host):

```muru
host title! : bytes -> () from "page"
host every! : (f64, i32 ->! ()) -> () from "page"

main! = every!(1, count => title!(if count % 2 == 0 then "Tick" else "Tock"))
```

The page provides both. Text arrives as an address and a length, and a function as its place in the exported `table`:

```js
const text = (at, length) => new TextDecoder().decode(new Uint8Array(exports.memory.buffer, at, length));
const page = {
  title(at, length) {
    document.title = text(at, length);
  },
  every(seconds, index) {
    let count = 0;
    setInterval(() => exports.table.get(index)(count++), seconds * 1000);
  },
};
const { instance } = await WebAssembly.instantiateStreaming(fetch('clock.wasm'), { page });
const { exports } = instance;
exports._start();
```

The libraries for files, printing and time use [WASI](https://wasi.dev), under the name `wasi_snapshot_preview1`. Node.js
has it built in. `browser.js` has the parts for printing, time and random numbers.

## When something goes wrong

These make a call throw:

- Dividing a whole number by zero, and `x[i]` with a position that isn't there, throw a `WebAssembly.RuntimeError`.
- Recursion that goes too deep throws a `RangeError`. [Tail calls](/reference.html#recursion) don't have this limit.

## The muru command

`muru` compiles and runs programs outside the browser. Build it with [Rust](https://rustup.rs):

```sh
git clone https://github.com/meringu/murulang
cd murulang
cargo install --path crates/muru
```

| Command | |
|---|---|
| `muru run file.muru` | runs `main!`, or shows what `main` is |
| `muru run file.muru a b` | gives `main!` the arguments `a` and `b` |
| `muru run file.muru gcd 48 36` | calls an exported function |
| `./file.muru a b` | the same as `muru run file.muru a b`, if the file starts with the line `#!/usr/bin/env muru` and `chmod +x` was used on it |
| `muru build file.muru -o out.wasm` | compiles to WebAssembly |
| `muru check file.muru` | looks for errors only |
| `muru wat file.muru` | shows the WebAssembly as text |
| `muru types file.wasm` | shows what a compiled module exports |
| `muru lsp` | the language server, for [editors](/editors.html) |

A program with a `main!` can read and write your files, like any other command. `muru build` makes one into a `.wasm`
file that other WASI runtimes run too, such as `wasmtime --dir / file.wasm`. [MuruOS](https://muruos.henare.dev) is an
operating system whose commands are all built this way.

## Splitting a program into files

Import the source of another file by its path:

```muru part
import "shapes.muru"

main = shapes.distance(0, 0, 3, 4)
```

You can also give someone a compiled module without its source. After `muru build shapes.muru`, they write
`import "shapes.wasm"`. The file contains the types of its functions, and
`muru types shapes.wasm` lists them. Either way, the
functions you use are copied into the new module.

## Browsers

Programs use tail calls only when functions call each other in a circle. Those need Chrome 112, Firefox 121 or Safari
18.2. Everything else runs in any browser from the last five years.
