mod bindings {
    wasmtime::component::bindgen!({
        path: "../actionlint-plugin-sdk/wit",
        world: "plugin",
        additional_derives: [PartialEq, Eq],
    });
}

pub mod compiled_plugins_for_tests;
mod host;
mod occurrences;
mod plugin_interface;
mod report_conversion;
mod wasmtime_rule_provider;
mod wasmtime_rule_provider_loader;

pub use crate::bindings::actionlint::plugin::types as plugin_types;
pub use crate::host::{
    CompiledComponentStorage, LoadedPlugin, LoadedPluginRule, NO_PLUGIN_OPTIONS, PluginComponent,
    PluginHost, PluginLimits, PluginRuleSubject,
};
pub use crate::plugin_interface::{
    PLUGIN_INTERFACE_PACKAGE, PLUGIN_INTERFACE_VERSION, PLUGIN_INTERFACE_WIT, PLUGIN_WORLD,
    RELEASED_PLUGIN_INTERFACES, ReleasedPluginInterface,
};
pub use crate::report_conversion::diagnostics_from_reports;
pub use crate::wasmtime_rule_provider::run_plugin;
pub use crate::wasmtime_rule_provider_loader::WasmtimeRuleProviderLoader;
