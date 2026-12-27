# actionlint

Pass a `CheckEnvironment`, paths and `CheckSettings` to
[`check_paths_with_configuration`](src/configured_check.rs) to lint a repository
from Rust. For files you already have in memory, use
[`in_memory_check::check_in_memory_files`](src/in_memory_check/mod.rs).
