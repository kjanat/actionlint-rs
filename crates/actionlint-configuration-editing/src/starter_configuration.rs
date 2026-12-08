use actionlint_configuration::ConfigurationFormat;

const STARTER_YAML: &str = "lint:\n  rules:\n    preset: recommended\n    disable: []\nfiles:\n  excludes: []\nignores: []\nplugins: []\n";

const STARTER_TOML: &str = "plugins = []\n\n[lint.rules]\npreset  = \"recommended\"\ndisable = []\n\n[files]\nexcludes = []\n";

const STARTER_JSON: &str = "{\n  \"lint\": {\n    \"rules\": {\n      \"preset\": \"recommended\",\n      \"disable\": []\n    }\n  },\n  \"files\": {\n    \"excludes\": []\n  },\n  \"ignores\": [],\n  \"plugins\": []\n}\n";

pub fn starter_configuration(format: ConfigurationFormat) -> &'static str {
    match format {
        ConfigurationFormat::Yaml => STARTER_YAML,
        ConfigurationFormat::Toml => STARTER_TOML,
        ConfigurationFormat::Json | ConfigurationFormat::JsonWithComments => STARTER_JSON,
    }
}
