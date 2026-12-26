mod bindings {
    wasmtime::component::bindgen!({
        path: "../actionlint-plugin-sdk/wit",
        world: "plugin",
        additional_derives: [PartialEq, Eq],
    });
}

mod host;
mod occurrences;
mod plugin_interface;
mod report_conversion;
mod wasmtime_rule_provider;
mod wasmtime_rule_provider_loader;

pub use crate::host::CompiledComponentStorage;
pub use crate::host::LoadedPlugin;
pub use crate::host::LoadedPluginRule;
pub use crate::host::PluginComponent;
pub use crate::host::PluginHost;
pub use crate::host::PluginLimits;
pub use crate::wasmtime_rule_provider::run_plugin;
pub use crate::wasmtime_rule_provider_loader::WasmtimeRuleProviderLoader;
