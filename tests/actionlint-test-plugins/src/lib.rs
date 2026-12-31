use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

/// A plugin component that `mise run plugins` compiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompiledPluginComponent {
    file_name: &'static str,
}

/// The plugin of `plugins/debug`.
#[must_use]
pub const fn debug_plugin_component() -> CompiledPluginComponent {
    CompiledPluginComponent {
        file_name: "actionlint_plugin_debug.wasm",
    }
}

/// The plugin of `plugins/rshellcheck`.
#[must_use]
pub const fn rshellcheck_plugin_component() -> CompiledPluginComponent {
    CompiledPluginComponent {
        file_name: "actionlint_plugin_rshellcheck.wasm",
    }
}

/// The plugin of `examples/actionlint-step-name-required`.
#[must_use]
pub const fn step_name_required_plugin_component() -> CompiledPluginComponent {
    CompiledPluginComponent {
        file_name: "actionlint_step_name_required.wasm",
    }
}

/// The plugin of `tests/actionlint-plugin-probe`.
#[must_use]
pub const fn host_protocol_probe_plugin_component() -> CompiledPluginComponent {
    CompiledPluginComponent {
        file_name: "actionlint_plugin_probe.wasm",
    }
}

impl CompiledPluginComponent {
    /// The name of the component file in the directory that `mise run plugins` writes to.
    #[must_use]
    pub const fn file_name(self) -> &'static str {
        self.file_name
    }

    /// The path of the compiled component.
    ///
    /// # Panics
    ///
    /// When the plugin isn't compiled.
    #[must_use]
    pub fn path(self) -> PathBuf {
        let path = compiled_plugins_directory().join(self.file_name);
        assert!(
            path.is_file(),
            "{}: `mise run plugins` builds the plugin components",
            path.display()
        );
        path
    }

    /// The bytes of the compiled component.
    ///
    /// # Panics
    ///
    /// When the plugin isn't compiled, or when its file can't be read.
    #[must_use]
    pub fn bytes(self) -> Vec<u8> {
        let path = self.path();
        fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    }
}

const TARGET_PLUGINS_SUBDIRECTORY: &str = "wasm32-wasip2/release";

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
fn compiled_plugins_directory() -> &'static Path {
    static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
    DIRECTORY.get_or_init(|| {
        find_plugins_beside_test_binary()
            .unwrap_or_else(|| target_directory().join(TARGET_PLUGINS_SUBDIRECTORY))
    })
}

fn find_plugins_beside_test_binary() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .ancestors()
        .map(|directory| directory.join(TARGET_PLUGINS_SUBDIRECTORY))
        .find(|directory| {
            directory
                .join(rshellcheck_plugin_component().file_name())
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
