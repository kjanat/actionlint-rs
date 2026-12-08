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
