<!-- Generated from editors.json by scripts/render-docs-tables.py. Do not edit by hand; regenerate with `python3 scripts/render-docs-tables.py`. -->

# Editor clients catalog

## Editor clients

| Editor | Setup | Highlighting |
| --- | --- | --- |
| <a id="editor-vs-code"></a>**VS Code** | [`vscode/`](../../editors/vscode) — `npm install`; then either <kbd>F5</kbd>, after `npm run vscode:prepublish` and `code --install-extension redhat.vscode-yaml`, or `vsce package` + `code --install-extension`. See [`vscode/README.md`](../../editors/vscode/README.md). | TextMate grammar ([`vscode/syntaxes/lute.tmLanguage.json`](../../editors/vscode/syntaxes/lute.tmLanguage.json)) + LSP semantic tokens |
| <a id="editor-neovim"></a>**Neovim** | [`nvim/`](../../editors/nvim) — drop `plugin/lute.lua` on `runtimepath` or use the nvim-lspconfig snippet. See [`nvim/README.md`](../../editors/nvim/README.md). | tree-sitter grammar ([`../tree-sitter-lute/`](../../tree-sitter-lute)) + LSP semantic tokens |
| <a id="editor-oh-my-pi"></a>**Oh My Pi** | [`../.omp/lsp.json`](../../.omp/lsp.json) — auto-detects `lute-lsp` for `.lute` when the binary is on `PATH` and a root marker (`lute.project.yaml` / `.git`) is present. Zero extra setup. | LSP semantic tokens |
