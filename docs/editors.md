# Editors

`muru lsp` is a language server. It gives an editor:

- errors and warnings while you type
- the type and description of the name under the cursor
- completion, also of library functions, and help with arguments
- go to definition, find references and rename
- an outline of the file

First [install the `muru` command](/javascript.html#the-muru-command). The files mentioned below are in the `editors`
folder of the [repository](https://github.com/meringu/murulang).

## VS Code

```sh
cd editors/vscode
npm ci
npm run package
code --install-extension murulang-*.vsix
```

If `muru` isn't on your `PATH`, set `murulang.path` to where it is. "Murulang: Run This File" in the command palette runs
the open file in a terminal. `muru` code blocks in Markdown files are highlighted as well.

## Neovim

Neovim 0.11 or later. Copy the folders in `editors/vim` to `~/.config/nvim` for highlighting and indentation, then add
this to `init.lua`:

```lua
vim.lsp.config('muru', {
  cmd = { 'muru', 'lsp' },
  filetypes = { 'muru' },
  root_markers = { '.git' },
})
vim.lsp.enable('muru')
```

## Vim

Copy the folders in `editors/vim` to `~/.vim`. For errors and completion, point a language server plugin such as
[vim-lsp](https://github.com/prabirshrestha/vim-lsp) at `muru lsp`.

## Helix

Add this to `~/.config/helix/languages.toml`:

```toml
[language-server.muru]
command = "muru"
args = ["lsp"]

[[language]]
name = "muru"
scope = "source.muru"
file-types = ["muru"]
comment-token = "#"
indent = { tab-width = 2, unit = "  " }
language-servers = ["muru"]
```

Helix highlights with Tree-sitter, and there is no grammar for Murulang yet, so you get everything except colours.

## Other editors

Any editor that can start a language server works: the command is `muru lsp`, and it talks over standard input and output.
For colours, `editors/vscode/syntaxes/muru.tmLanguage.json` is a TextMate grammar, which JetBrains editors and
many others can read.
