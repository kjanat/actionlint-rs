use actionlint_plugin_interface::{PLUGIN_INTERFACE_PACKAGE, PLUGIN_INTERFACE_VERSION};
use wasmtime::Engine;
use wasmtime::component::Component;

const RULES_INTERFACE_NAME: &str = "rules";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReleasedPluginInterfaceVersion {}

impl ReleasedPluginInterfaceVersion {
    pub(crate) const ALL: [Self; 0] = [];

    pub(crate) fn version(self) -> &'static str {
        match self {}
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExportedPluginInterfaceVersion {
    Working,
    Released(ReleasedPluginInterfaceVersion),
}

pub(crate) fn supported_plugin_interface_versions() -> Vec<&'static str> {
    ReleasedPluginInterfaceVersion::ALL
        .into_iter()
        .map(ReleasedPluginInterfaceVersion::version)
        .chain([PLUGIN_INTERFACE_VERSION])
        .collect()
}

pub(crate) fn plugin_interface_version_from_export_names<'names>(
    export_names: impl IntoIterator<Item = &'names str>,
) -> Result<ExportedPluginInterfaceVersion, Vec<String>> {
    let prefix = format!("{PLUGIN_INTERFACE_PACKAGE}/{RULES_INTERFACE_NAME}@");
    let exported_versions: Vec<&str> = export_names
        .into_iter()
        .filter_map(|name| name.strip_prefix(prefix.as_str()))
        .collect();
    if exported_versions.is_empty() || exported_versions.contains(&PLUGIN_INTERFACE_VERSION) {
        return Ok(ExportedPluginInterfaceVersion::Working);
    }
    ReleasedPluginInterfaceVersion::ALL
        .into_iter()
        .find(|released| exported_versions.contains(&released.version()))
        .map(ExportedPluginInterfaceVersion::Released)
        .ok_or_else(|| {
            exported_versions
                .iter()
                .map(|version| (*version).to_owned())
                .collect()
        })
}

pub(crate) fn plugin_interface_version_of(
    component: &Component,
    engine: &Engine,
) -> Result<ExportedPluginInterfaceVersion, Vec<String>> {
    let component_type = component.component_type();
    plugin_interface_version_from_export_names(component_type.exports(engine).map(|(name, _)| name))
}

#[cfg(test)]
mod tests {
    use actionlint_plugin_interface::RELEASED_PLUGIN_INTERFACES;

    use super::*;

    #[test]
    fn the_host_adapts_every_released_plugin_interface_version_and_runs_the_working_one() {
        let released: Vec<&str> = RELEASED_PLUGIN_INTERFACES
            .iter()
            .map(|released| released.version)
            .chain([PLUGIN_INTERFACE_VERSION])
            .collect();
        similar_asserts::assert_eq!(actual: supported_plugin_interface_versions(), expected: released);
    }

    #[test]
    fn the_exported_rules_interface_decides_the_version() {
        similar_asserts::assert_eq!(
            actual: plugin_interface_version_from_export_names(["actionlint:plugin/rules@0.0.0"]),
            expected: Ok(ExportedPluginInterfaceVersion::Working)
        );
        similar_asserts::assert_eq!(
            actual: plugin_interface_version_from_export_names([
                "actionlint:plugin/rules@0.9.0",
                "actionlint:plugin/rules@0.0.0",
            ]),
            expected: Ok(ExportedPluginInterfaceVersion::Working)
        );
        similar_asserts::assert_eq!(
            actual: plugin_interface_version_from_export_names(["other:package/rules@1.0.0"]),
            expected: Ok(ExportedPluginInterfaceVersion::Working)
        );
        similar_asserts::assert_eq!(
            actual: plugin_interface_version_from_export_names([
                "actionlint:plugin/rules@0.9.0",
                "actionlint:plugin/rules@1.0.0",
            ]),
            expected: Err(vec!["0.9.0".to_owned(), "1.0.0".to_owned()])
        );
    }
}
