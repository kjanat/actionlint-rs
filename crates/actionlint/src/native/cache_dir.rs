use std::path::PathBuf;

pub fn user_cache_directory_of(application_directory_name: &str) -> Option<PathBuf> {
    dirs::cache_dir().map(|directory| directory.join(application_directory_name))
}
