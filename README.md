# Murulang

A small, purely functional language that compiles to tiny WebAssembly modules.

```muru
import color from "color.wasm"

# The colour of every point of a picture
export pixel : (f64, f64) -> (f64, f64, f64)
pixel(x, y) = escape(x * 3 - 2.2, y * 3 - 1.5, 0, 0, 0)

escape(_, _, _, _, 100) = (0, 0, 0)
escape(_, _, zx, zy, n) if zx * zx + zy * zy > 4 = color.hsv(f64(n) / 40, 0.7, 1)
escape(cx, cy, zx, zy, n) = escape(cx, cy, zx * zx - zy * zy + cx, 2 * zx * zy + cy, n + 1)
```

- Functions are equations with patterns and guards, and the compiler checks that they cover every case.
- Types are worked out for you. Exports state theirs.
- Recursion that can be a loop becomes one, and tuples are never allocated.
- A compiled module has no imports and no runtime. Most examples are between 100 and 2,000 bytes.
- Compiled `.wasm` files carry their types, so one program can import another with type checking.

## Documentation

Start with the [tour](docs/learn.md), then see the [reference](docs/reference.md), the
[playground guide](docs/playground.md), [use from JavaScript](docs/javascript.md), [editors](docs/editors.md) and
[how it works](docs/internals.md). The website is made from the same files, with a playground and an
[examples](examples) gallery.

## The command line

```sh
cargo install --path crates/muru
muru run examples/fibonacci.muru
muru build examples/mandelbrot.muru -o mandelbrot.wasm
```

## The website

```sh
rustup target add wasm32-unknown-unknown
site/build.sh
node site/test/serve.mjs 8080
```

`cargo test --workspace` checks the compiler, every example, and every program in the documentation.
`node --test site/test/site.test.mjs` uses the website in a browser, and needs Playwright.
