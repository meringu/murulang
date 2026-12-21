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

## Drawing on a canvas

A function that gives the colour of a point is enough for a picture. Export one that gives the colour as a single
number:

```muru
import "color.muru"

export pixel : (f64, f64) -> i32
pixel(x, y) = color.pack((x, y, 0.5))
```

A few lines of JavaScript put it on a canvas:

```js
const size = 512;
const pixels = new Uint32Array(size * size);
for (let i = 0; i < pixels.length; i++) {
  const c = pixel((i % size) / size, Math.floor(i / size) / size); // 0xRRGGBB
  pixels[i] = 0xff000000 | (c & 255) << 16 | c & 0xff00 | c >> 16 & 255;
}
const image = new ImageData(new Uint8ClampedArray(pixels.buffer), size);
canvas.getContext('2d').putImageData(image, 0, 0);
```

Each tuple that reaches JavaScript becomes a new array, and one for every point is slow. That is why `color.pack` turns
three parts into one number. `color.muru` is one of the [playground's files](/libraries.html#color-muru).

A pure function depends on nothing but its arguments, so you can split a picture between Web Workers. Give each worker
some of the rows.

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

The playground is such a host. Its [worker](https://github.com/meringu/murulang/blob/main/site/static/worker.js) has the
functions for `canvas.muru`, `sound.muru` and `game.muru`, and you can copy what you need.

The libraries for files, printing and time use [WASI](https://wasi.dev), under the name `wasi_snapshot_preview1`.
Node.js has it built in, and the worker above has the part that printing needs.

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
