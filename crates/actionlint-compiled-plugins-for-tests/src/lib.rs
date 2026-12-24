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

const PLUGINS_IN_THE_TARGET_DIRECTORY: &str = "wasm32-wasip2/release";

/// The directory that `mise run plugins` writes the compiled plugins to.
///
/// The running test lies in Cargo's build directory. That is the target directory, also one that
/// a flag of the command names, unless [`build.build-dir`][build-dir] places it elsewhere. The
/// plugins then lie in the directory that `cargo metadata` names.
///
/// # Panics
///
/// When `cargo metadata` gives no target directory.
///
/// [build-dir]: https://doc.rust-lang.org/cargo/reference/config.html#buildbuild-dir
#[must_use]
pub fn compiled_plugins_directory() -> &'static Path {
    static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
    DIRECTORY.get_or_init(|| {
        plugins_beside_the_running_test()
            .unwrap_or_else(|| target_directory().join(PLUGINS_IN_THE_TARGET_DIRECTORY))
    })
}

fn plugins_beside_the_running_test() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .ancestors()
        .map(|directory| directory.join(PLUGINS_IN_THE_TARGET_DIRECTORY))
        .find(|directory| {
            directory
                .join("actionlint_plugin_rshellcheck.wasm")
                .is_file()
        })
}

/// A relative directory in the environment counts from the workspace root, where Cargo starts.
fn target_directory() -> PathBuf {
    let output = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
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
