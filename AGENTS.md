# Murulang

A functional language compiling to WebAssembly: compiler, `muru` command, language server, and the website
murulang.henare.dev. `docs/reference.md` defines the language; `docs/internals.md` explains the compiler.

| Folder | |
|---|---|
| `crates/murulang` | the compiler, without dependencies: `lexer` → `parser` → `load` (imports) → `check` (types, effects, `cases` for coverage) → `lower` (copies of generic functions, reference counts) → `opt` → `codegen` → `wasm`; `link` copies functions from `.wasm` imports |
| `shape`, `tape` in `crates/murulang` | models for [Muru3D](https://muru3d.henare.dev): numbers as inputs, slopes, regions, GLSL. `tape` runs recursion and lists while compiling |
| `crates/murulang/std` | the libraries, in Murulang; comments above exports are their documentation. `prelude` manages memory, `wasi` is only for the others |
| `crates/muru` | command line and language server |
| `crates/web` | the compiler for the browser |
| `examples` | programs for the playground, and the files it can import (`canvas`, `game`, ...), written with `std/browser` |
| `crates/site` | turns `docs/`, `examples/` and `site/` into `dist/` |
| `editors` | VS Code extension, Vim files |
| `bench` | `node bench/run.mjs` after `cargo build --release -p muru` |

## Rules

- A change to the language changes `docs/reference.md`, `docs/learn.md`, the highlighters (`highlight.rs`, the TextMate
  grammar, the Vim syntax) and the tests in the same commit.
- Every `muru` block in `docs/` is compiled by a test. Mark it `muru = VALUE` to check `main`, `muru prints = TEXT`
  to check what it prints, `muru live` to draw it, `muru error` if it must not compile, `muru part` if it isn't a whole
  program.
- A new example goes in `examples/index.txt` too. Open it in the playground and look at it.
- The optimiser must not change results; `tests/optimiser.rs` compares random programs with and without it. Programs
  must give back all memory; `tests/heap.rs` checks random ones, and every test that runs a command checks it too.
- MuruOS (github.com/meringu/MuruOS) builds its commands with the compiler as a library, at a fixed commit.
- Two hosts are built in: WASI, and the browser. `site/static/browser.js` is the host of `std/browser` and works on any page;
  nothing in it or in `std` may be made for the playground. What only examples need is Murulang in `examples`.
- The website has no dependencies and no build step for its JavaScript. Browser features must be Baseline Widely available.

## Writing

Rules for the documentation, the website, messages and comments. Reread every changed sentence against them before a push.

- Write what happens, where, and to what: "Commands and files stay in the memory of this tab, and aren't sent to a server",
  not "nothing you do leaves this page". A reader has to be able to check the sentence, or act on it.
- Test: if a sentence would fit on the page of any other product, or needs the reader to work out what it refers to, replace
  it with the fact behind it, or remove it.
- No slogans and no drama: "nothing you do ...", "that is all it takes", "costs nothing", "the price is", "is a promise",
  "disappears", "magic". No things that act like people ("the types travel", "the compiler quietly ...").
- No praise ("small, fast", "simply", "powerful") without a number or an example next to it.

## Checks

`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, then
`site/build.sh && node --test site/test/site.test.mjs`.

GitHub Actions runs these on pull requests and `main`, and publishes `main` to GitHub Pages at murulang.henare.dev.
