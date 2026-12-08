pub const PLUGIN_INTERFACE_PACKAGE: &str = "actionlint:plugin";

pub const PLUGIN_INTERFACE_VERSION: &str = "0.1.0";

pub const PLUGIN_WORLD: &str = "plugin";

pub const PLUGIN_INTERFACE_WIT: &str = include_str!("../wit/plugin.wit");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wit_package_declares_the_package_name_and_version_of_this_crate() {
        let declaration = format!("package {PLUGIN_INTERFACE_PACKAGE}@{PLUGIN_INTERFACE_VERSION};");
        assert_eq!(
            PLUGIN_INTERFACE_WIT.lines().next(),
            Some(declaration.as_str())
        );
        assert!(
            PLUGIN_INTERFACE_WIT.contains(&format!("world {PLUGIN_WORLD} {{")),
            "the WIT package declares the world {PLUGIN_WORLD}"
        );
    }
}
