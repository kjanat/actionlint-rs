use std::fs;
use std::io;
use std::path::Path;
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMPORARY_FILES_WRITTEN: AtomicU64 = AtomicU64::new(0);

pub fn write_file_atomically(path: &Path, text: &str) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new("")))?;
    let mut temporary_name = path.file_name().unwrap_or_default().to_owned();
    temporary_name.push(format!(
        ".{}.{}.tmp",
        process::id(),
        TEMPORARY_FILES_WRITTEN.fetch_add(1, Ordering::Relaxed)
    ));
    let temporary = path.with_file_name(temporary_name);
    fs::write(&temporary, text)?;
    fs::rename(&temporary, path).inspect_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}
