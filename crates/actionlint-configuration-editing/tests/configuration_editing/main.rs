use actionlint_configuration::{ConfigurationFormat, parse_configuration_file};
use actionlint_configuration_editing::{
    ConfigurationEditError, PluginEntry, add_plugin, remove_plugin, starter_configuration,
};
use actionlint_source_text::{SourceId, SourceText};

const SHELLCHECK_JSON: &str = r#"{ "name": "shellcheck", "component": "s.wasm" }"#;
const RUFF_JSON: &str = r#"{ "name": "ruff", "component": "r.wasm" }"#;
const SHELLCHECK_TOML: &str = r#"{ name = "shellcheck", component = "s.wasm" }"#;
const RUFF_TOML: &str = r#"{ name = "ruff", component = "r.wasm" }"#;

fn python() -> PluginEntry {
    PluginEntry {
        name: "python".to_owned(),
        component: "p.wasm".to_owned(),
    }
}

fn ruff() -> PluginEntry {
    PluginEntry {
        name: "ruff".to_owned(),
        component: "r.wasm".to_owned(),
    }
}

const PYTHON_JSON: &str = r#"{ "name": "python", "component": "p.wasm" }"#;
const PYTHON_TOML: &str = r#"{ name = "python", component = "p.wasm" }"#;

fn assert_valid(text: &str, format: ConfigurationFormat) {
    let source = SourceText::new(SourceId::new(0), "edited", text).unwrap();
    let parsed = parse_configuration_file(&source, format);
    assert_eq!(parsed.problems, [], "{text}");
}

fn removed(text: &str, format: ConfigurationFormat, name: &str) -> String {
    let edited = remove_plugin(text, format, name).unwrap();
    assert_valid(&edited, format);
    edited
}

fn added(text: &str, format: ConfigurationFormat, entry: &PluginEntry) -> String {
    let edited = add_plugin(text, format, entry).unwrap();
    assert_valid(&edited, format);
    edited
}

#[test]
fn toml_remove_keeps_the_comment_and_the_trailing_comma() {
    let source =
        format!("plugins = [\n  # shellcheck first\n  {SHELLCHECK_TOML},\n  {RUFF_TOML},\n]\n");
    assert_eq!(
        removed(&source, ConfigurationFormat::Toml, "ruff"),
        format!("plugins = [\n  # shellcheck first\n  {SHELLCHECK_TOML},\n]\n")
    );
}

#[test]
fn toml_append_keeps_the_comment_and_adds_the_entry_on_its_own_line() {
    let source = format!("plugins = [\n  # shellcheck first\n  {SHELLCHECK_TOML},\n]\n");
    assert_eq!(
        added(&source, ConfigurationFormat::Toml, &ruff()),
        format!("plugins = [\n  # shellcheck first\n  {SHELLCHECK_TOML},\n  {RUFF_TOML},\n]\n")
    );
}

#[test]
fn jsonc_remove_keeps_the_comment_and_the_multiline_layout() {
    let source = format!(
        "{{\n  \"plugins\": [\n    // shellcheck first\n    {SHELLCHECK_JSON},\n    {RUFF_JSON}\n  ]\n}}\n"
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        format!("{{\n  \"plugins\": [\n    // shellcheck first\n    {SHELLCHECK_JSON}\n  ]\n}}\n")
    );
}

#[test]
fn jsonc_append_keeps_the_trailing_comma_style() {
    let source = format!(
        "{{\n  \"plugins\": [\n    // shellcheck first\n    {SHELLCHECK_JSON},\n  ],\n}}\n"
    );
    assert_eq!(
        added(&source, ConfigurationFormat::JsonWithComments, &ruff()),
        format!(
            "{{\n  \"plugins\": [\n    // shellcheck first\n    {SHELLCHECK_JSON},\n    {RUFF_JSON},\n  ],\n}}\n"
        )
    );
}

#[test]
fn comments_beside_a_kept_entry_stay_with_it() {
    let source = format!(
        "{{\n  \"plugins\": [\n    {SHELLCHECK_JSON} /* keep */,\n    {RUFF_JSON}\n  ]\n}}\n"
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        format!("{{\n  \"plugins\": [\n    {SHELLCHECK_JSON} /* keep */\n  ]\n}}\n")
    );
    let source = format!("plugins = [\n  {SHELLCHECK_TOML} # keep\n  ,\n  {RUFF_TOML},\n]\n");
    assert_eq!(
        removed(&source, ConfigurationFormat::Toml, "ruff"),
        format!("plugins = [\n  {SHELLCHECK_TOML} # keep\n  ,\n]\n")
    );
    let source =
        format!("plugins = [\n  {SHELLCHECK_TOML}, # keep shellcheck\n  {RUFF_TOML},\n]\n");
    assert_eq!(
        removed(&source, ConfigurationFormat::Toml, "ruff"),
        format!("plugins = [\n  {SHELLCHECK_TOML}, # keep shellcheck\n]\n")
    );
    let source = format!(
        "{{\n  \"plugins\": [\n    {SHELLCHECK_JSON}, // keep shellcheck\n    {RUFF_JSON}\n  ]\n}}\n"
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        format!("{{\n  \"plugins\": [\n    {SHELLCHECK_JSON} // keep shellcheck\n  ]\n}}\n")
    );
    let source = format!(
        "{{\n  \"plugins\": [\n    {SHELLCHECK_JSON}, /* keep shellcheck */\n    {RUFF_JSON}\n  ]\n}}\n"
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        format!("{{\n  \"plugins\": [\n    {SHELLCHECK_JSON} /* keep shellcheck */\n  ]\n}}\n")
    );
}

#[test]
fn comments_of_a_removed_entry_leave_with_it() {
    let source = format!(
        "{{\n  \"plugins\": [\n    {SHELLCHECK_JSON},\n    {RUFF_JSON} // about ruff\n  ]\n}}\n"
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        format!("{{\n  \"plugins\": [\n    {SHELLCHECK_JSON}\n  ]\n}}\n")
    );
    let source = format!(
        "{{\n  \"plugins\": [\n    {SHELLCHECK_JSON}, /* about\n    ruff */\n    {RUFF_JSON}\n  ]\n}}\n"
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        format!("{{\n  \"plugins\": [\n    {SHELLCHECK_JSON}\n  ]\n}}\n")
    );
    let source = format!(
        "{{\n  \"plugins\": [\n    {SHELLCHECK_JSON}, /* about ruff */ {RUFF_JSON}\n  ]\n}}\n"
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        format!("{{\n  \"plugins\": [\n    {SHELLCHECK_JSON}\n  ]\n}}\n")
    );
    let source =
        format!("{{\n  \"plugins\": [\n    {SHELLCHECK_JSON} ,\n    {RUFF_JSON}\n  ]\n}}\n");
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        format!("{{\n  \"plugins\": [\n    {SHELLCHECK_JSON}\n  ]\n}}\n")
    );
}

#[test]
fn append_keeps_the_end_of_line_comment_with_the_former_last_entry() {
    let source = format!(
        "{{\n  \"plugins\": [\n    {SHELLCHECK_JSON},\n    {RUFF_JSON} // about ruff\n  ]\n}}\n"
    );
    assert_eq!(
        added(&source, ConfigurationFormat::JsonWithComments, &python()),
        format!(
            "{{\n  \"plugins\": [\n    {SHELLCHECK_JSON},\n    {RUFF_JSON}, // about ruff\n    {PYTHON_JSON}\n  ]\n}}\n"
        )
    );
}

#[test]
fn a_multiline_leading_comment_moves_with_its_entry() {
    let source = format!(
        "{{\n  \"plugins\": [\n    {SHELLCHECK_JSON}, // keep shellcheck\n    {RUFF_JSON}, /* about\n    python */ {PYTHON_JSON}\n  ]\n}}\n"
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        format!(
            "{{\n  \"plugins\": [\n    {SHELLCHECK_JSON}, // keep shellcheck\n    /* about\n    python */ {PYTHON_JSON}\n  ]\n}}\n"
        )
    );
}

#[test]
fn the_list_closes_on_a_new_line_after_an_end_of_line_comment() {
    let source = format!(
        "{{\n  \"plugins\": [\n    {SHELLCHECK_JSON}, // keep shellcheck\n    {RUFF_JSON} ]\n}}\n"
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        format!("{{\n  \"plugins\": [\n    {SHELLCHECK_JSON} // keep shellcheck\n]\n}}\n")
    );
}

#[test]
fn one_line_lists_stay_on_one_line() {
    let source = format!("{{\"plugins\": [{SHELLCHECK_JSON} /* keep */, {RUFF_JSON}]}}\n");
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        format!("{{\"plugins\": [{SHELLCHECK_JSON} /* keep */]}}\n")
    );
    assert_eq!(
        added("plugins = []\n", ConfigurationFormat::Toml, &python()),
        format!("plugins = [{PYTHON_TOML}]\n")
    );
    assert_eq!(
        added("plugins: [ ]\n", ConfigurationFormat::Yaml, &python()),
        "plugins: [ { name: \"python\", component: \"p.wasm\" } ]\n"
    );
    assert_eq!(
        removed(
            &format!("plugins = [{SHELLCHECK_TOML}, {RUFF_TOML}]\n"),
            ConfigurationFormat::Toml,
            "shellcheck"
        ),
        format!("plugins = [{RUFF_TOML}]\n")
    );
}

const TOML_TABLES: &str = "#:schema x\n\n[files]\nexcludes = []\n\n[[plugins]]\nname      = \"shellcheck\" # first\ncomponent = \"s.wasm\"\n\n[[plugins]]\nname      = \"ruff\"\ncomponent = \"r.wasm\"\n\n[network]\noffline = true\n";

#[test]
fn toml_tables_of_plugins_are_added_after_the_last_and_removed_whole() {
    assert_eq!(
        added(TOML_TABLES, ConfigurationFormat::Toml, &python()),
        "#:schema x\n\n[files]\nexcludes = []\n\n[[plugins]]\nname      = \"shellcheck\" # first\ncomponent = \"s.wasm\"\n\n[[plugins]]\nname      = \"ruff\"\ncomponent = \"r.wasm\"\n\n[[plugins]]\nname      = \"python\"\ncomponent = \"p.wasm\"\n\n[network]\noffline = true\n"
    );
    assert_eq!(
        removed(TOML_TABLES, ConfigurationFormat::Toml, "ruff"),
        "#:schema x\n\n[files]\nexcludes = []\n\n[[plugins]]\nname      = \"shellcheck\" # first\ncomponent = \"s.wasm\"\n\n[network]\noffline = true\n"
    );
    let last = "[files]\nexcludes = []\n\n[[plugins]]\nname = \"ruff\"\ncomponent = \"r.wasm\"\n";
    assert_eq!(
        removed(last, ConfigurationFormat::Toml, "ruff"),
        "[files]\nexcludes = []\n"
    );
    assert_eq!(
        added(last, ConfigurationFormat::Toml, &python()),
        "[files]\nexcludes = []\n\n[[plugins]]\nname = \"ruff\"\ncomponent = \"r.wasm\"\n\n[[plugins]]\nname      = \"python\"\ncomponent = \"p.wasm\"\n"
    );
}

const YAML_BLOCK: &str = "# settings\nplugins:\n  - name: shellcheck # first\n    component: s.wasm\n  - name: ruff\n    component: r.wasm\nfiles:\n  excludes: []\n";

#[test]
fn yaml_block_lists_take_and_lose_whole_items() {
    assert_eq!(
        added(YAML_BLOCK, ConfigurationFormat::Yaml, &python()),
        "# settings\nplugins:\n  - name: shellcheck # first\n    component: s.wasm\n  - name: ruff\n    component: r.wasm\n  - name: \"python\"\n    component: \"p.wasm\"\nfiles:\n  excludes: []\n"
    );
    assert_eq!(
        removed(YAML_BLOCK, ConfigurationFormat::Yaml, "shellcheck"),
        "# settings\nplugins:\n  - name: ruff\n    component: r.wasm\nfiles:\n  excludes: []\n"
    );
    let single = "plugins:\n- name: ruff\n  component: r.wasm\n";
    assert_eq!(removed(single, ConfigurationFormat::Yaml, "ruff"), "");
}

#[test]
fn a_missing_plugins_setting_is_created_in_each_format() {
    assert_eq!(
        added(
            "[files]\nexcludes = []",
            ConfigurationFormat::Toml,
            &python()
        ),
        "[files]\nexcludes = []\n\n[[plugins]]\nname      = \"python\"\ncomponent = \"p.wasm\"\n"
    );
    assert_eq!(
        added("", ConfigurationFormat::Toml, &python()),
        "[[plugins]]\nname      = \"python\"\ncomponent = \"p.wasm\"\n"
    );
    assert_eq!(
        added("files: {}\n", ConfigurationFormat::Yaml, &python()),
        "files: {}\nplugins:\n  - name: \"python\"\n    component: \"p.wasm\"\n"
    );
    assert_eq!(
        added(
            "{\n  \"files\": {}\n}\n",
            ConfigurationFormat::Json,
            &python()
        ),
        format!("{{\n  \"files\": {{}},\n  \"plugins\": [\n    {PYTHON_JSON}\n  ]\n}}\n")
    );
    assert_eq!(
        added("{}\n", ConfigurationFormat::Json, &python()),
        format!("{{\n  \"plugins\": [\n    {PYTHON_JSON}\n  ]\n}}\n")
    );
    assert_eq!(
        added("", ConfigurationFormat::Json, &python()),
        format!("{{\n  \"plugins\": [\n    {PYTHON_JSON}\n  ]\n}}\n")
    );
}

#[test]
fn edits_refuse_what_they_cannot_do_safely() {
    assert_eq!(
        add_plugin("a = [", ConfigurationFormat::Toml, &python()),
        Err(ConfigurationEditError::UnparsableConfiguration)
    );
    assert_eq!(
        add_plugin("[1]", ConfigurationFormat::Json, &python()),
        Err(ConfigurationEditError::RootIsNotAMapping)
    );
    assert_eq!(
        add_plugin("plugins: 3\n", ConfigurationFormat::Yaml, &python()),
        Err(ConfigurationEditError::PluginsIsNotAList)
    );
    assert_eq!(
        add_plugin("plugins:\n", ConfigurationFormat::Yaml, &python()),
        Err(ConfigurationEditError::UnsupportedLayout {
            detail: "\"plugins\" holds null; write an empty list first"
        })
    );
    assert_eq!(
        add_plugin(YAML_BLOCK, ConfigurationFormat::Yaml, &ruff()),
        Err(ConfigurationEditError::PluginAlreadyDeclared {
            name: "ruff".to_owned()
        })
    );
    for (text, format) in [
        (YAML_BLOCK, ConfigurationFormat::Yaml),
        ("", ConfigurationFormat::Yaml),
        ("files: {}\n", ConfigurationFormat::Yaml),
    ] {
        assert_eq!(
            remove_plugin(text, format, "missing"),
            Err(ConfigurationEditError::NoPluginNamed {
                name: "missing".to_owned()
            })
        );
    }
    assert_eq!(
        ConfigurationEditError::NoPluginNamed {
            name: "missing".to_owned()
        }
        .to_string(),
        "the configuration declares no plugin named \"missing\""
    );
    assert_eq!(
        ConfigurationEditError::PluginAlreadyDeclared {
            name: "ruff".to_owned()
        }
        .to_string(),
        "the configuration already declares plugin \"ruff\""
    );
}

#[test]
fn starter_configurations_parse_without_problems_and_take_plugins() {
    for format in [
        ConfigurationFormat::Yaml,
        ConfigurationFormat::Toml,
        ConfigurationFormat::Json,
        ConfigurationFormat::JsonWithComments,
    ] {
        let starter = starter_configuration(format);
        assert_valid(starter, format);
        let with_plugin = added(starter, format, &python());
        let edited = removed(&with_plugin, format, "python");
        assert_eq!(edited, starter, "{format}");
    }
}

#[test]
fn quotes_and_control_characters_are_escaped_in_new_entries() {
    let entry = PluginEntry {
        name: "a\"b\\c\n\u{1}".to_owned(),
        component: "x.wasm".to_owned(),
    };
    let edited = added("plugins = []\n", ConfigurationFormat::Toml, &entry);
    assert_eq!(
        edited,
        "plugins = [{ name = \"a\\\"b\\\\c\\n\\u0001\", component = \"x.wasm\" }]\n"
    );
}
