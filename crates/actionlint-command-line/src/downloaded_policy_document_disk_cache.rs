use std::fs::File;
use std::io::Read as _;
use std::io::{self};
use std::path::Path;
use std::path::PathBuf;

use actionlint::CachedDocument;
use actionlint::DownloadedDocumentCache;
use actionlint::DownloadedDocumentCacheFailure;
use actionlint_native_host_implementations::atomic_file_write::AtomicFileWriteOptions;
use actionlint_native_host_implementations::atomic_file_write::TemporaryFileNaming;
use actionlint_native_host_implementations::atomic_file_write::write_file_atomically;
use sha2::Digest;
use sha2::Sha256;

const DOCUMENT_WRITE_OPTIONS: AtomicFileWriteOptions<'static> = AtomicFileWriteOptions {
    unix_mode_of_new_directories: 0o700,
    temporary_file_naming: TemporaryFileNaming::WithPrefix(".config-"),
};

/// The Go implementation keeps a downloaded configuration under `configs` of the cache
/// directory, named by the SHA-256 digest of its address in lower-case hexadecimal.
///
/// - [`disk_cache.go`, lines 16 to 22][cache-path]
///
/// [cache-path]: https://github.com/kjanat/actionlint/blob/8512f5c5ff5f94f29063212904499398416d87dd/internal/input/configuration/configsource/disk_cache.go#L16-L22
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadedPolicyDocumentDiskCache {
    directory: PathBuf,
}

impl DownloadedPolicyDocumentDiskCache {
    pub fn in_cache_directory(cache_directory: &Path) -> Self {
        Self {
            directory: cache_directory.join("configs"),
        }
    }

    fn document_path(&self, address: &str) -> PathBuf {
        let digest = Sha256::digest(address.as_bytes());
        let name: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        self.directory.join(name)
    }
}

fn cache_failure(error: &io::Error) -> DownloadedDocumentCacheFailure {
    DownloadedDocumentCacheFailure {
        detail: error.to_string(),
    }
}

impl DownloadedDocumentCache for DownloadedPolicyDocumentDiskCache {
    fn read(
        &self,
        address: &str,
        limit_in_bytes: u64,
    ) -> Result<CachedDocument, DownloadedDocumentCacheFailure> {
        let file = match File::open(self.document_path(address)) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(CachedDocument::NotCached);
            }
            Err(error) => return Err(cache_failure(&error)),
        };
        let mut bytes = Vec::new();
        file.take(limit_in_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| cache_failure(&error))?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit_in_bytes {
            return Ok(CachedDocument::ExceedsLimit);
        }
        Ok(CachedDocument::Found(bytes))
    }

    fn write(&self, address: &str, text: &str) -> Result<(), DownloadedDocumentCacheFailure> {
        write_file_atomically(&self.document_path(address), text, DOCUMENT_WRITE_OPTIONS)
            .map_err(|error| cache_failure(&error))
    }
}
