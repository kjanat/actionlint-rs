use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// The path of a compiled plugin.
///
/// # Panics
///
/// When the plugin isn't compiled.
#[must_use]
pub fn compiled_plugin(file_name: &str) -> PathBuf {
    let path = compiled_plugins_directory().join(file_name);
    assert!(
        path.is_file(),
        "{}: `mise run plugins` builds the plugin components",
        path.display()
    );
    path
}

/// The directory that `mise run plugins` writes the compiled plugins to.
///
/// The path comes from `cargo metadata`. `CARGO_TARGET_TMPDIR` and the running test lie in the
/// build directory, and [`build.build-dir`][build-dir] can place that elsewhere.
///
/// # Panics
///
/// When `cargo metadata` gives no target directory.
///
/// [build-dir]: https://doc.rust-lang.org/cargo/reference/config.html#buildbuild-dir
#[must_use]
pub fn compiled_plugins_directory() -> &'static Path {
    static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
    DIRECTORY.get_or_init(|| target_directory().join("wasm32-wasip2/release"))
}

fn target_directory() -> PathBuf {
    let output = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap_or_else(|error| panic!("cargo metadata doesn't start: {error}"));
    assert!(
        output.status.success(),
        "cargo metadata fails: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|error| panic!("cargo metadata writes no JSON: {error}"));
    metadata["target_directory"]
        .as_str()
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("cargo metadata names no target directory"))
}
