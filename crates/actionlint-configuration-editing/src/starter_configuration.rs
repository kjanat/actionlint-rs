use actionlint_configuration::ConfigurationFormat;

const STARTER_YAML: &str = include_str!("../starter/actionlint.yaml");

const STARTER_TOML: &str = include_str!("../starter/actionlint.toml");

const STARTER_JSON: &str = include_str!("../starter/actionlint.json");

pub fn starter_configuration(format: ConfigurationFormat) -> &'static str {
    match format {
        ConfigurationFormat::Yaml => STARTER_YAML,
        ConfigurationFormat::Toml => STARTER_TOML,
        ConfigurationFormat::Json | ConfigurationFormat::JsonWithComments => STARTER_JSON,
    }
}
