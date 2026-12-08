use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};
use wasmtime::Engine;
use wasmtime::component::Component;

pub const COMPILED_COMPONENT_DIRECTORY: &str = "plugin-compiled-components-v1";

const COMPILED_COMPONENT_EXTENSION: &str = "cwasm";

static NEXT_WRITE_NUMBER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledComponentCache {
    directory: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompiledComponentSource {
    CompiledNow,
    LoadedFromCache,
}

impl CompiledComponentCache {
    pub fn in_cache_directory(cache_directory: &Path) -> Self {
        Self {
            directory: cache_directory.join(COMPILED_COMPONENT_DIRECTORY),
        }
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn entry_path(&self, engine: &Engine, component_bytes: &[u8]) -> PathBuf {
        let component_digest = Sha256::digest(component_bytes);
        let mut engine_hasher = DefaultHasher::new();
        engine
            .precompile_compatibility_hash()
            .hash(&mut engine_hasher);
        let file_name = format!(
            "{}-{:016x}.{COMPILED_COMPONENT_EXTENSION}",
            hexadecimal(&component_digest),
            engine_hasher.finish()
        );
        self.directory.join(file_name)
    }

    pub(crate) fn load_or_compile(
        &self,
        engine: &Engine,
        component_bytes: &[u8],
    ) -> wasmtime::Result<(Component, CompiledComponentSource)> {
        let entry = self.entry_path(engine, component_bytes);
        if let Ok(serialized) = fs::read(&entry) {
            // Wasmtime requires deserialized bytes to come from a trusted Component::serialize, and this cache directory holds only files written below.
            if let Ok(component) = unsafe { Component::deserialize(engine, &serialized) } {
                return Ok((component, CompiledComponentSource::LoadedFromCache));
            }
        }
        let component = Component::new(engine, component_bytes)?;
        if let Ok(serialized) = component.serialize() {
            self.store(&entry, &serialized);
        }
        Ok((component, CompiledComponentSource::CompiledNow))
    }

    fn store(&self, entry: &Path, serialized: &[u8]) {
        let write_number = NEXT_WRITE_NUMBER.fetch_add(1, Ordering::Relaxed);
        let temporary = entry.with_extension(format!(
            "{COMPILED_COMPONENT_EXTENSION}.{}-{write_number}.partial",
            std::process::id()
        ));
        let written = fs::create_dir_all(&self.directory)
            .and_then(|()| fs::write(&temporary, serialized))
            .and_then(|()| fs::rename(&temporary, entry));
        if written.is_err() {
            drop(fs::remove_file(&temporary));
        }
    }
}

fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
