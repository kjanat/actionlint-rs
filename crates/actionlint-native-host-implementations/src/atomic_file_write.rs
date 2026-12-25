use std::ffi::OsString;
use std::fs::{self, OpenOptions, Permissions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};

static TEMPORARY_FILES_WRITTEN: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExistingTemporaryFile {
    Overwrite,
    Reject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileSynchronization {
    SynchronizeWithTheDisk,
    LeaveToTheOperatingSystem,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedFileOptions {
    pub temporary_file_name: OsString,
    pub existing_temporary_file: ExistingTemporaryFile,
    pub permissions: Option<Permissions>,
    pub synchronization: FileSynchronization,
}

/// The new content of a target file, written to a temporary file beside it. A drop before
/// [`StagedFile::replace_target`] succeeds removes the temporary file.
#[derive(Debug)]
pub struct StagedFile {
    target: PathBuf,
    temporary: PathBuf,
    renamed: bool,
}

impl StagedFile {
    pub fn stage(
        target: &Path,
        contents: &[u8],
        options: &StagedFileOptions,
    ) -> io::Result<StagedFile> {
        let temporary = target.with_file_name(&options.temporary_file_name);
        let mut open_options = OpenOptions::new();
        open_options.write(true);
        match options.existing_temporary_file {
            ExistingTemporaryFile::Overwrite => open_options.create(true).truncate(true),
            ExistingTemporaryFile::Reject => open_options.create_new(true),
        };
        let mut file = open_options.open(&temporary)?;
        let staged = StagedFile {
            target: target.to_owned(),
            temporary,
            renamed: false,
        };
        file.write_all(contents)?;
        if let Some(permissions) = &options.permissions {
            file.set_permissions(permissions.clone())?;
        }
        match options.synchronization {
            FileSynchronization::SynchronizeWithTheDisk => file.sync_all()?,
            FileSynchronization::LeaveToTheOperatingSystem => {}
        }
        Ok(staged)
    }

    pub fn replace_target(mut self) -> io::Result<()> {
        fs::rename(&self.temporary, &self.target)?;
        self.renamed = true;
        Ok(())
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if !self.renamed {
            drop(fs::remove_file(&self.temporary));
        }
    }
}

pub fn write_file_atomically(path: &Path, text: &str) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap_or(Path::new("")))?;
    let mut temporary_file_name = path.file_name().unwrap_or_default().to_owned();
    temporary_file_name.push(format!(
        ".{}.{}.tmp",
        process::id(),
        TEMPORARY_FILES_WRITTEN.fetch_add(1, Ordering::Relaxed)
    ));
    StagedFile::stage(
        path,
        text.as_bytes(),
        &StagedFileOptions {
            temporary_file_name,
            existing_temporary_file: ExistingTemporaryFile::Overwrite,
            permissions: None,
            synchronization: FileSynchronization::LeaveToTheOperatingSystem,
        },
    )?
    .replace_target()
}
