use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ConfigurationFormat {
    Yaml,
    Json,
    JsonWithComments,
    Toml,
}

impl ConfigurationFormat {
    pub fn of_file_name(file_name: &str) -> Option<Self> {
        let extension = file_name.rsplit_once('.')?.1;
        match extension.to_ascii_lowercase().as_str() {
            "yaml" | "yml" => Some(Self::Yaml),
            "json" => Some(Self::Json),
            "jsonc" => Some(Self::JsonWithComments),
            "toml" => Some(Self::Toml),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Yaml => "yaml",
            Self::Json => "json",
            Self::JsonWithComments => "jsonc",
            Self::Toml => "toml",
        }
    }

    pub fn parse_name(name: &str) -> Option<Self> {
        match name {
            "yaml" | "yml" => Some(Self::Yaml),
            "json" => Some(Self::Json),
            "jsonc" => Some(Self::JsonWithComments),
            "toml" => Some(Self::Toml),
            _ => None,
        }
    }
}

impl fmt::Display for ConfigurationFormat {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

pub const CONFIGURATION_DIRECTORY: &str = ".github";

/// The candidate order follows the configuration file discovery of the Go implementation.
///
/// - [`config.md`, lines 22 to 24][candidate-order]
///
/// [candidate-order]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/config.md#L22-L24
pub const CONFIGURATION_FILE_CANDIDATES: [(&str, ConfigurationFormat); 5] = [
    (".github/actionlint.yaml", ConfigurationFormat::Yaml),
    (".github/actionlint.yml", ConfigurationFormat::Yaml),
    (".github/actionlint.json", ConfigurationFormat::Json),
    (
        ".github/actionlint.jsonc",
        ConfigurationFormat::JsonWithComments,
    ),
    (".github/actionlint.toml", ConfigurationFormat::Toml),
];

pub fn default_configuration_file_path(format: ConfigurationFormat) -> &'static str {
    match format {
        ConfigurationFormat::Yaml => ".github/actionlint.yaml",
        ConfigurationFormat::Json => ".github/actionlint.json",
        ConfigurationFormat::JsonWithComments => ".github/actionlint.jsonc",
        ConfigurationFormat::Toml => ".github/actionlint.toml",
    }
}
