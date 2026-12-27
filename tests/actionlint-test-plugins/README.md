# actionlint-test-plugins

Run `mise run plugins` from the workspace root before loading fixtures. Call
[`step_name_required_plugin_component()`](src/lib.rs) and use `.path()` for a
file path or `.bytes()` for the compiled component.
