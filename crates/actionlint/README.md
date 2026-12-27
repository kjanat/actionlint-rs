# actionlint

Pass a `CheckEnvironment`, paths and `CheckSettings` to
[`check_paths_with_configuration`](src/configured_check.rs) to lint a repository
from Rust. For files you already have in memory, use
[`in_memory_check::check_in_memory_files`](src/in_memory_check/mod.rs).

Create an
[`editor_features::document_snapshot::DocumentSnapshot`](src/editor_features/document_snapshot.rs)
from one file's text. Call
[`editor_features::rename::rename_at`](src/editor_features/rename.rs)
with the snapshot, a byte offset and a new name to rename a job ID or
environment
variable at its declaration or a reference. The operation returns the edits and
updated text without linting the file.
