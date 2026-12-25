use actionlint::configuration::ConfigurationFormat;
use actionlint::configuration::editing::starter_configuration;
use indoc::indoc;

#[test]
fn the_starter_configuration_in_toml_lists_plugins_the_rule_preset_and_file_excludes() {
    similar_asserts::assert_eq!(
        actual: starter_configuration(ConfigurationFormat::Toml),
        expected: indoc! {r#"
            plugins = []

            [lint.rules]
            preset  = "recommended"
            disable = []

            [files]
            excludes = []
        "#}
    );
}
