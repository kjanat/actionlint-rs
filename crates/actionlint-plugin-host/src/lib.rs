mod bindings {
    wasmtime::component::bindgen!({
        path: "../actionlint-plugin-interface/wit",
        world: "plugin",
        additional_derives: [PartialEq, Eq],
    });
}

mod compiled_component_cache;
mod failures;
mod host;
mod occurrences;
mod report_conversion;
mod running;

pub use crate::bindings::actionlint::plugin::types as plugin_types;
pub use crate::compiled_component_cache::{
    COMPILED_COMPONENT_DIRECTORY, CompiledComponentCache, CompiledComponentSource,
};
pub use crate::failures::{
    PluginCallFailure, PluginContractViolation, PluginFailure, PluginFailureCause, PluginLoadError,
};
pub use crate::host::{
    LoadedPlugin, LoadedPluginRule, PluginComponent, PluginHost, PluginHostError, PluginLimits,
};
pub use crate::report_conversion::diagnostics_from_reports;
pub use crate::running::{PluginRun, run_plugins};
