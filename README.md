# Murulang

A small functional language that compiles to WebAssembly. Use it for commands, functions for a web page, pictures and
games. Try it at [murulang.henare.dev](https://murulang.henare.dev).

```muru
import std/bytes
import std/io
import std/list

type Shape = Circle(f64) | Box(f64, f64)

main! = list.each!([Circle(1), Box(2, 3.5)], show!)

show!(shape) = io.print!(bytes.from_float(area(shape), 2) ++ "\n")

area(Circle(radius)) = 3.14159 * radius * radius
area(Box(width, height)) = width * height
```

- Functions are equations with patterns and guards, and the compiler checks that they cover every case.
- The compiler works out the types. Only exported functions need theirs written down.
- Functions that print, read files or have another effect have a name that ends in `!`. All others are pure.
- Text, lists and trees never change. Their memory is freed after their last use, without a garbage collector.
- A function that calls itself as its last step compiles to a loop, so it can't overflow the stack.
- Most examples are between 200 and 3,000 bytes. A copy of the `cat` command is 5 kB.
- `muru lsp` gives editors errors, types and completion.

## Documentation

Start with the [tour](docs/learn.md), then see the [reference](docs/reference.md), the
[playground guide](docs/playground.md), [use from JavaScript](docs/javascript.md), [editors](docs/editors.md) and
[how it works](docs/internals.md). The website is made from the same files, with a playground and an
[examples](examples) gallery.

## The command line

```sh
cargo install --path crates/muru
muru run examples/words.muru
muru build examples/words.muru -o words.wasm
```

## The website

```sh
rustup target add wasm32-unknown-unknown
site/build.sh
node site/test/serve.mjs 8080
```

`cargo test --workspace` checks the compiler, every example, and every program in the documentation.
`node --test site/test/site.test.mjs` uses the website in a browser, and needs Playwright.
