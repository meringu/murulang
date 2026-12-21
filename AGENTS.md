# Murulang

A pure functional language compiling to WebAssembly: compiler, `muru` command, language server, and the website
murulang.henare.dev. `docs/reference.md` defines the language; `docs/internals.md` explains the compiler.

| Folder | |
|---|---|
| `crates/murulang` | the compiler, without dependencies: `lexer` → `parser` → `check` (types, `cases` for coverage) → `ir` → `opt` → `codegen` → `wasm`; `link` copies imports in |
| `shape`, `tape` in `crates/murulang` | models for Muru3D: numbers as inputs, slopes, regions, GLSL |
| `crates/murulang/std` | the libraries, in Murulang; comments above exports are their documentation |
| `crates/muru` | command line and language server |
| `crates/web` | the compiler for the browser |
| `crates/site` | turns `docs/`, `examples/` and `site/` into `dist/` |
| `editors` | VS Code extension, Vim files |
| `bench` | `node bench/run.mjs` after `cargo build --release -p muru` |

## Rules

- A change to the language changes `docs/reference.md`, `docs/learn.md`, the highlighters (`highlight.rs`, the TextMate
  grammar, the Vim syntax) and the tests in the same commit.
- Every `muru` block in `docs/` is compiled by a test. Mark it `muru = VALUE` to check `main`, `muru live` to draw it,
  `muru error` if it must not compile, `muru part` if it isn't a whole program.
- A new example goes in `examples/index.txt` too. Open it in the playground and look at it.
- The optimiser must not change results; `tests/optimiser.rs` compares random programs with and without it.
- The website has no dependencies and no build step for its JavaScript. Browser features must be Baseline Widely available.
- Text is plain and says what things do.

## Checks

`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, then
`site/build.sh && node --test site/test/site.test.mjs`.

GitHub Actions runs these on pull requests and `main`, and publishes `main` to GitHub Pages at murulang.henare.dev.
