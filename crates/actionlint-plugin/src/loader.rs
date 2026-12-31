use std::path::PathBuf;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use actionlint_linter::external::ExternalRuleProvider;
use actionlint_linter::external::ExternalRuleProviderLoader;
use actionlint_linter::external::PluginLoadError;
use actionlint_linter::external::PluginSupport;

use crate::host::CompiledComponentStorage;
use crate::host::PluginComponent;
use crate::host::PluginHost;
use crate::host::PluginLimits;
use crate::provider::WasmtimeRuleProvider;

const COMPILED_PLUGIN_COMPONENT_DIRECTORY: &str = "compiled-plugin-components";

fn compiled_component_storage(user_cache_directory: Option<PathBuf>) -> CompiledComponentStorage {
    match user_cache_directory {
        Some(directory) => CompiledComponentStorage::ProcessMemoryAndUserCacheDirectory {
            directory: directory.join(COMPILED_PLUGIN_COMPONENT_DIRECTORY),
        },
        None => CompiledComponentStorage::ProcessMemory,
    }
}

/// Loads plugins into one [`PluginHost`], which every clone of the loader shares.
#[derive(Clone)]
pub struct WasmtimeRuleProviderLoader {
    shared: Arc<LazyPluginHost>,
    stdout_components: Vec<PathBuf>,
    stdout_written: Arc<AtomicBool>,
}

struct LazyPluginHost {
    limits: PluginLimits,
    storage: CompiledComponentStorage,
    host: OnceLock<Result<Arc<PluginHost>, PluginLoadError>>,
}

impl WasmtimeRuleProviderLoader {
    pub fn new(limits: PluginLimits, storage: CompiledComponentStorage) -> Self {
        Self {
            stdout_components: Vec::new(),
            stdout_written: Arc::default(),
            shared: Arc::new(LazyPluginHost {
                limits,
                storage,
                host: OnceLock::new(),
            }),
        }
    }

    pub fn in_user_cache_directory(
        limits: PluginLimits,
        user_cache_directory: Option<PathBuf>,
    ) -> Self {
        Self::new(limits, compiled_component_storage(user_cache_directory))
    }

    /// Let the listed components write to standard output during checks.
    pub fn inherit_stdout_for(&mut self, components: &[PathBuf]) {
        self.stdout_components = components.to_vec();
        self.stdout_written = Arc::default();
    }

    pub fn plugin_wrote_stdout(&self) -> bool {
        self.stdout_written.load(Ordering::Relaxed)
    }

    pub fn compilation_count(&self) -> usize {
        self.shared
            .host
            .get()
            .and_then(|host| host.as_ref().ok())
            .map_or(0, |host| host.compilation_count())
    }

    fn host(&self) -> Result<Arc<PluginHost>, PluginLoadError> {
        let shared = &*self.shared;
        shared
            .host
            .get_or_init(|| PluginHost::new(shared.limits, shared.storage.clone()).map(Arc::new))
            .clone()
    }
}

impl ExternalRuleProviderLoader for WasmtimeRuleProviderLoader {
    fn start(&self) -> Result<PluginSupport<'_>, PluginLoadError> {
        let host = self.host()?;
        Ok(PluginSupport::LoadsComponents(Box::new(move |component| {
            let mut plugin = host
                .load(PluginComponent {
                    display_name: &component.path.display().to_string(),
                    bytes: component.bytes,
                })?
                .with_options(component.options.to_owned());
            plugin.stdout_written = self
                .stdout_components
                .iter()
                .any(|path| path == component.path)
                .then(|| self.stdout_written.clone());
            let provider: Box<dyn ExternalRuleProvider> = Box::new(WasmtimeRuleProvider {
                host: Arc::clone(&host),
                plugin,
            });
            Ok(provider)
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiled_components_go_below_user_cache_directory_when_platform_has_one() {
        similar_asserts::assert_eq!(
            actual: compiled_component_storage(Some(PathBuf::from("/home/user/.cache/actionlint"))),
            expected: CompiledComponentStorage::ProcessMemoryAndUserCacheDirectory {
                directory: PathBuf::from("/home/user/.cache/actionlint/compiled-plugin-components"),
            }
        );
        similar_asserts::assert_eq!(
            actual: compiled_component_storage(None),
            expected: CompiledComponentStorage::ProcessMemory
        );
    }

    #[test]
    fn loader_makes_host_on_start_and_clones_share_it() {
        let loader = WasmtimeRuleProviderLoader::new(
            PluginLimits::default(),
            CompiledComponentStorage::ProcessMemory,
        );
        let clone = loader.clone();
        assert!(loader.shared.host.get().is_none());
        similar_asserts::assert_eq!(actual: loader.compilation_count(), expected: 0);
        assert!(matches!(
            loader.start(),
            Ok(PluginSupport::LoadsComponents(_))
        ));
        assert!(matches!(clone.shared.host.get(), Some(Ok(_))));
        assert!(clone.start().is_ok());
        assert!(Arc::ptr_eq(&loader.host().unwrap(), &clone.host().unwrap()));
        similar_asserts::assert_eq!(actual: loader.compilation_count(), expected: 0);
    }
}
