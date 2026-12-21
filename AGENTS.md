# Murulang

A functional language compiling to WebAssembly: compiler, `muru` command, language server, and the website
murulang.henare.dev. `docs/reference.md` defines the language; `docs/internals.md` explains the compiler.

| Folder | |
|---|---|
| `crates/murulang` | the compiler, without dependencies: `lexer` → `parser` → `load` (imports) → `check` (types, effects, `cases` for coverage) → `lower` (copies of generic functions, reference counts) → `opt` → `codegen` → `wasm`; `link` copies functions from `.wasm` imports |
| `crates/murulang/std` | the libraries, in Murulang; comments above exports are their documentation. `prelude` manages memory, `wasi` is only for the others |
| `crates/muru` | command line and language server |
| `crates/web` | the compiler for the browser |
| `examples` | programs for the playground, and the files it can import (`canvas`, `sound`, `game`, ...), whose host is `site/static/worker.js` |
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
- The website has no dependencies and no build step for its JavaScript. Browser features must be Baseline Widely available.
- Text is plain and says what things do.

## Checks

`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, then
`site/build.sh && node --test site/test/site.test.mjs`.

GitHub Actions runs these on pull requests and `main`, and publishes `main` to GitHub Pages at murulang.henare.dev.
