# Murulang for VS Code

Highlighting, errors as you type, types on hover, go to definition, rename, completion and a command to run a file.

Everything but highlighting comes from the `muru` program. Build it with `cargo build --release -p muru`, then put
`target/release/muru` on your `PATH`, or set `murulang.path` to where it is.

To build and install the extension:

```sh
npm ci
npm run package
code --install-extension murulang-*.vsix
```
