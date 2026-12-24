use wasmtime::Engine;
use wasmtime::component::Component;

pub const PLUGIN_INTERFACE_PACKAGE: &str = "actionlint:plugin";

pub const PLUGIN_INTERFACE_VERSION: &str = "0.0.0";

pub const PLUGIN_WORLD: &str = "plugin";

pub const PLUGIN_INTERFACE_WIT: &str = include_str!("../../actionlint-plugin-sdk/wit/plugin.wit");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleasedPluginInterface {
    pub version: &'static str,
    pub wit_sha256: &'static str,
}

pub const RELEASED_PLUGIN_INTERFACES: &[ReleasedPluginInterface] = &[];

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
    use std::fs;
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};

    use sha2::{Digest, Sha256};

    use super::*;

    fn sha256_in_hexadecimal(text: &str) -> String {
        Sha256::digest(text.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn package_declaration(version: &str) -> String {
        format!("package {PLUGIN_INTERFACE_PACKAGE}@{version};")
    }

    fn crate_directory() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
    }

    fn released_texts_directory() -> PathBuf {
        crate_directory().join("released_plugin_interfaces")
    }

    fn subdirectory_names(directory: &Path) -> Vec<String> {
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Vec::new(),
            Err(error) => panic!("{}: {error}", directory.display()),
        };
        let mut names: Vec<String> = entries
            .map(|entry| entry.unwrap())
            .filter(|entry| entry.file_type().unwrap().is_dir())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn the_plugin_interface_stays_at_version_0_0_0_until_the_first_release() {
        similar_asserts::assert_eq!(actual: PLUGIN_INTERFACE_VERSION, expected: "0.0.0");
    }

    #[test]
    fn the_wit_package_declares_the_package_name_and_version_of_this_crate() {
        let declaration = package_declaration(PLUGIN_INTERFACE_VERSION);
        similar_asserts::assert_eq!(
            actual: PLUGIN_INTERFACE_WIT.lines().next(),
            expected: Some(declaration.as_str())
        );
        let world = format!("world {PLUGIN_WORLD} {{");
        similar_asserts::assert_eq!(
            actual: PLUGIN_INTERFACE_WIT
                .lines()
                .find(|line| line.starts_with("world ")),
            expected: Some(world.as_str())
        );
    }

    #[test]
    fn the_text_of_a_released_interface_version_never_changes() {
        for released in RELEASED_PLUGIN_INTERFACES {
            let path = released_texts_directory()
                .join(released.version)
                .join("plugin.wit");
            let text = fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
            similar_asserts::assert_eq!(
                actual: sha256_in_hexadecimal(&text),
                expected: released.wit_sha256,
                "{} differs from the released text of {PLUGIN_INTERFACE_PACKAGE}@{}. Restore it.",
                path.display(),
                released.version,
            );
            let declaration = package_declaration(released.version);
            similar_asserts::assert_eq!(actual: text.lines().next(), expected: Some(declaration.as_str()));
        }
    }

    #[test]
    fn every_released_text_directory_has_a_released_version_entry_and_the_reverse() {
        let mut recorded: Vec<String> = RELEASED_PLUGIN_INTERFACES
            .iter()
            .map(|released| released.version.to_owned())
            .collect();
        recorded.sort();
        similar_asserts::assert_eq!(
            actual: subdirectory_names(&released_texts_directory()),
            expected: recorded
        );
        let released_working_versions: Vec<&String> = recorded
            .iter()
            .filter(|version| *version == PLUGIN_INTERFACE_VERSION)
            .collect();
        similar_asserts::assert_eq!(
            actual: released_working_versions,
            expected: Vec::<&String>::new(),
            "{PLUGIN_INTERFACE_PACKAGE}@{PLUGIN_INTERFACE_VERSION} is released. Give the next \
             change to crates/actionlint-plugin-sdk/wit/plugin.wit a new version."
        );
    }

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
