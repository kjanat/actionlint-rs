use std::ffi::OsString;
use std::fs::DirBuilder;
use std::fs::OpenOptions;
use std::fs::Permissions;
use std::fs::{self};
use std::io::Write as _;
use std::io::{self};
use std::path::Path;
use std::path::PathBuf;
use std::process;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemporaryFileNaming<'prefix> {
    /// `<target file name>.<process id>.<number>.tmp`
    AfterTheTarget,
    /// `<target file name without its extension>.<process id>.<number>.tmp`
    InPlaceOfTheExtension,
    /// `<prefix><process id>-<number>`
    WithPrefix(&'prefix str),
}

impl TemporaryFileNaming<'_> {
    fn file_name(self, target: &Path, process_id: u32, number: u64) -> OsString {
        match self {
            Self::AfterTheTarget => {
                let mut name = target.file_name().unwrap_or_default().to_owned();
                name.push(format!(".{process_id}.{number}.tmp"));
                name
            }
            Self::InPlaceOfTheExtension => {
                let mut name = target.file_stem().unwrap_or_default().to_owned();
                name.push(format!(".{process_id}.{number}.tmp"));
                name
            }
            Self::WithPrefix(prefix) => format!("{prefix}{process_id}-{number}").into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtomicFileWriteOptions<'prefix> {
    pub unix_mode_of_new_directories: u32,
    pub temporary_file_naming: TemporaryFileNaming<'prefix>,
}

/// Creates the missing directories above `path` and replaces the file at `path` in one rename.
pub fn write_file_atomically(
    path: &Path,
    text: &str,
    options: AtomicFileWriteOptions<'_>,
) -> io::Result<()> {
    let mut directories = DirBuilder::new();
    directories.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut directories, options.unix_mode_of_new_directories);
    directories.create(path.parent().unwrap_or(Path::new("")))?;
    let temporary_file_name = options.temporary_file_naming.file_name(
        path,
        process::id(),
        TEMPORARY_FILES_WRITTEN.fetch_add(1, Ordering::Relaxed),
    );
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temporary_file_is_named_after_its_target_or_with_the_prefix_of_the_caller() {
        let target = Path::new("cache/entry.json");
        similar_asserts::assert_eq!(
            actual: [
                TemporaryFileNaming::AfterTheTarget.file_name(target, 41, 7),
                TemporaryFileNaming::InPlaceOfTheExtension.file_name(target, 41, 7),
                TemporaryFileNaming::WithPrefix(".config-").file_name(target, 41, 7),
            ],
            expected: ["entry.json.41.7.tmp", "entry.41.7.tmp", ".config-41-7"].map(OsString::from),
        );
    }
}
