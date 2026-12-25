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

pub use crate::host::{
    CompiledComponentStorage, LoadedPlugin, LoadedPluginRule, PluginComponent, PluginHost,
    PluginLimits, PluginRuleSubject,
};
pub use crate::wasmtime_rule_provider::run_plugin;
pub use crate::wasmtime_rule_provider_loader::WasmtimeRuleProviderLoader;
