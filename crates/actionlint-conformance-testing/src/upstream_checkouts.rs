use std::fmt;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

pub fn upstream_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../upstream")
}

pub fn actionlint() -> PathBuf {
    upstream_directory().join("actionlint")
}

pub fn actions_languageservices() -> PathBuf {
    upstream_directory().join("actions-languageservices")
}

pub fn actions_runner() -> PathBuf {
    upstream_directory().join("actions-runner")
}

pub fn schemastore() -> PathBuf {
    upstream_directory().join("schemastore")
}

pub fn yaml_test_suite() -> PathBuf {
    upstream_directory().join("yaml-test-suite")
}

pub const PINNED_CHECKOUTS_BOOTSTRAP_INSTRUCTION: &str =
    "Run `mise bootstrap --only tools,repos` to create the pinned checkouts";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadablePinnedUpstreamFile {
    pub path: PathBuf,
    pub error_kind: ErrorKind,
}

impl fmt::Display for UnreadablePinnedUpstreamFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} is unreadable ({}). {PINNED_CHECKOUTS_BOOTSTRAP_INSTRUCTION}",
            self.path.display(),
            self.error_kind
        )
    }
}

fn unreadable(path: &Path) -> impl Fn(std::io::Error) -> UnreadablePinnedUpstreamFile {
    move |error| UnreadablePinnedUpstreamFile {
        path: path.to_path_buf(),
        error_kind: error.kind(),
    }
}

pub fn read_pinned_upstream_file(path: &Path) -> Result<String, UnreadablePinnedUpstreamFile> {
    std::fs::read_to_string(path).map_err(unreadable(path))
}

pub fn read_pinned_upstream_directory(
    path: &Path,
) -> Result<Vec<PathBuf>, UnreadablePinnedUpstreamFile> {
    let mut entries = std::fs::read_dir(path)
        .map_err(unreadable(path))?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(unreadable(path))?;
    entries.sort();
    Ok(entries)
}
