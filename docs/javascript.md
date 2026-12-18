# Using it from JavaScript

A compiled program is an ordinary WebAssembly module without imports. It needs no extra JavaScript to load.

## On a web page

Write some functions and export them:

```muru
import math from "math.wasm"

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

Constants are exported as functions without arguments, so `export limit : i32` is read with `limit()`.

## Drawing on a canvas

Murulang doesn't draw. It works out colours, and a few lines of JavaScript put them on a canvas. This is in essence what
the playground does:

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

Give the colour as one `i32` for this. Each tuple that reaches JavaScript becomes a new array, and one for every point is
slow. `color.pack` turns three parts into one number.

A function depends on nothing but its arguments, so you can split a picture between Web Workers. Give each worker some
of the rows; they don't need to share anything.

## When something goes wrong

Two things make a call throw:

- Dividing a whole number by zero throws a `WebAssembly.RuntimeError`.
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
| `muru run file.muru` | shows what `main` is |
| `muru run file.muru gcd 48 36` | calls an exported function |
| `muru build file.muru -o out.wasm` | compiles to WebAssembly |
| `muru check file.muru` | looks for errors only |
| `muru wat file.muru` | shows the WebAssembly as text |
| `muru types file.wasm` | shows what a compiled module exports |
| `muru lsp` | the language server, for [editors](/editors.html) |

## Splitting a program into modules

Compile the part you want to share, and import the `.wasm` file from another program in the same folder:

```sh
muru build shapes.muru
```

```muru part
import shapes from "shapes.wasm"

main = shapes.distance(0, 0, 3, 4)
```

The types travel inside the `.wasm` file, so you can give it to someone without its source. `muru types shapes.wasm` lists
them. The functions you use are copied into the new module, which again has no imports.

## Browsers

Programs use tail calls only when functions call each other in a circle. Those need Chrome 112, Firefox 121 or Safari
18.2. Everything else runs in any browser from the last five years.
