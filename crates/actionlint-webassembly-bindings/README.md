# actionlint-webassembly-bindings

Run `mise run wasm` from the workspace root to build the browser package in
`pkg/`. Call [`lintFiles`](src/lib.rs) to check a set of files or create a
`LanguageServer` for an editor. See the
[JavaScript tests](../../tests/wasm.test.mjs).
