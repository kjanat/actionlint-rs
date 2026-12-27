# actionlint-wasm

Run `mise run wasm` from the workspace root to build the browser package in
`pkg/`. Call [`lintFiles`](src/lib.rs) to check a set of files or create a
`LanguageServer` for an editor. See the
[JavaScript tests](../../tests/wasm.test.mjs).

Use `new DocumentSnapshot({ path, text }).rename(text, position, newName)`
to get edits for a job ID or environment variable in one file. The position
uses one-based `line` and `column` values and counts UTF-16 code units. A
snapshot rejects edits if the supplied text has changed.
