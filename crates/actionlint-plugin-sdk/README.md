# actionlint-plugin-sdk

Implement `Rule` for the checks your plugin provides, register them in
`Plugin::rules` and export the plugin with `export_plugin!`. The
[step name example](../../examples/actionlint-step-name-required/src/lib.rs)
shows how to report a warning on a step.
