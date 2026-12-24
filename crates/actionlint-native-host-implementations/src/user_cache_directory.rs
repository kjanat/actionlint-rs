use std::path::PathBuf;

const CACHE_APPLICATION_DIRECTORY: &str = "actionlint";

pub fn default_cache_directory() -> Option<PathBuf> {
    dirs::cache_dir().map(|directory| directory.join(CACHE_APPLICATION_DIRECTORY))
}
