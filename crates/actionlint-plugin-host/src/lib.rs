mod bindings {
    wasmtime::component::bindgen!({
        path: "../actionlint-plugin-sdk/wit",
        world: "plugin",
        additional_derives: [PartialEq, Eq],
    });
}

mod host;
mod loader;
mod occurrences;
mod plugin_interface;
mod provider;
mod report_conversion;

pub use crate::host::CompiledComponentStorage;
pub use crate::host::LoadedPlugin;
pub use crate::host::LoadedPluginRule;
pub use crate::host::PluginComponent;
pub use crate::host::PluginHost;
pub use crate::host::PluginLimits;
pub use crate::loader::WasmtimeRuleProviderLoader;
pub use crate::provider::run_plugin;
