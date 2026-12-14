mod bindings {
    wasmtime::component::bindgen!({
        path: "../actionlint-plugin-interface/wit",
        world: "plugin",
        additional_derives: [PartialEq, Eq],
    });
}

mod failures;
mod host;
mod occurrences;
mod plugin_interface_versions;
mod report_conversion;
mod running;
mod unchecked_scripts;

pub use crate::bindings::actionlint::plugin::types as plugin_types;
pub use crate::failures::{
    PluginCallFailure, PluginFailure, PluginFailureCause, PluginLoadError, PluginProtocolViolation,
};
pub use crate::host::{
    CompiledComponentStorage, LoadedPlugin, LoadedPluginRule, NO_PLUGIN_OPTIONS, PluginComponent,
    PluginHost, PluginHostError, PluginLimits, PluginRuleSubject,
};
pub use crate::report_conversion::diagnostics_from_reports;
pub use crate::running::{PluginRun, run_plugins};
pub use crate::unchecked_scripts::{UncheckedScript, UncheckedScriptReason};
