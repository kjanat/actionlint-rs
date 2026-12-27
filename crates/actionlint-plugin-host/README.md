# actionlint-plugin-host

Load a WebAssembly component with [`PluginHost::load`](src/host.rs) and inspect
its rules with `LoadedPlugin::rules`. Use
[`WasmtimeRuleProviderLoader`](src/wasmtime_rule_provider_loader.rs) to supply
plugins to actionlint.
