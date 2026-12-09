use actionlint_configuration::{ConfigurationFormat, parse_configuration_file};
use actionlint_configuration_editing::{
    ConfigurationEditError, PluginEntry, add_plugin, remove_plugin, starter_configuration,
};
use actionlint_source_text::{SourceId, SourceText};
use indoc::{formatdoc, indoc};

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
    let source = formatdoc!(
        r#"
            plugins = [
              # shellcheck first
              {SHELLCHECK_TOML},
              {RUFF_TOML},
            ]
        "#
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::Toml, "ruff"),
        formatdoc!(
            r#"
            plugins = [
              # shellcheck first
              {SHELLCHECK_TOML},
            ]
        "#
        )
    );
}

#[test]
fn toml_append_keeps_the_comment_and_adds_the_entry_on_its_own_line() {
    let source = formatdoc!(
        r#"
        plugins = [
          # shellcheck first
          {SHELLCHECK_TOML},
        ]
    "#
    );
    assert_eq!(
        added(&source, ConfigurationFormat::Toml, &ruff()),
        formatdoc!(
            r#"
            plugins = [
              # shellcheck first
              {SHELLCHECK_TOML},
              {RUFF_TOML},
            ]
        "#
        )
    );
}

#[test]
fn jsonc_remove_keeps_the_comment_and_the_multiline_layout() {
    let source = formatdoc!(
        r#"
            {{
              "plugins": [
                // shellcheck first
                {SHELLCHECK_JSON},
                {RUFF_JSON}
              ]
            }}
        "#
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        formatdoc!(
            r#"
            {{
              "plugins": [
                // shellcheck first
                {SHELLCHECK_JSON}
              ]
            }}
        "#
        )
    );
}

#[test]
fn jsonc_append_keeps_the_trailing_comma_style() {
    let source = formatdoc!(
        r#"
            {{
              "plugins": [
                // shellcheck first
                {SHELLCHECK_JSON},
              ],
            }}
        "#
    );
    assert_eq!(
        added(&source, ConfigurationFormat::JsonWithComments, &ruff()),
        formatdoc!(
            r#"
                {{
                  "plugins": [
                    // shellcheck first
                    {SHELLCHECK_JSON},
                    {RUFF_JSON},
                  ],
                }}
            "#
        )
    );
}

#[test]
fn comments_beside_a_kept_entry_stay_with_it() {
    let source = formatdoc!(
        r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON} /* keep */,
                {RUFF_JSON}
              ]
            }}
        "#
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        formatdoc!(
            r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON} /* keep */
              ]
            }}
        "#
        )
    );
    let source = formatdoc!(
        r#"
        plugins = [
          {SHELLCHECK_TOML} # keep
          ,
          {RUFF_TOML},
        ]
    "#
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::Toml, "ruff"),
        formatdoc!(
            r#"
            plugins = [
              {SHELLCHECK_TOML} # keep
              ,
            ]
        "#
        )
    );
    let source = formatdoc!(
        r#"
            plugins = [
              {SHELLCHECK_TOML}, # keep shellcheck
              {RUFF_TOML},
            ]
        "#
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::Toml, "ruff"),
        formatdoc!(
            r#"
            plugins = [
              {SHELLCHECK_TOML}, # keep shellcheck
            ]
        "#
        )
    );
    let source = formatdoc!(
        r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON}, // keep shellcheck
                {RUFF_JSON}
              ]
            }}
        "#
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        formatdoc!(
            r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON} // keep shellcheck
              ]
            }}
        "#
        )
    );
    let source = formatdoc!(
        r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON}, /* keep shellcheck */
                {RUFF_JSON}
              ]
            }}
        "#
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        formatdoc!(
            r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON} /* keep shellcheck */
              ]
            }}
        "#
        )
    );
}

#[test]
fn comments_of_a_removed_entry_leave_with_it() {
    let source = formatdoc!(
        r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON},
                {RUFF_JSON} // about ruff
              ]
            }}
        "#
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        formatdoc!(
            r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON}
              ]
            }}
        "#
        )
    );
    let source = formatdoc!(
        r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON}, /* about
                ruff */
                {RUFF_JSON}
              ]
            }}
        "#
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        formatdoc!(
            r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON}
              ]
            }}
        "#
        )
    );
    let source = formatdoc!(
        r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON}, /* about ruff */ {RUFF_JSON}
              ]
            }}
        "#
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        formatdoc!(
            r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON}
              ]
            }}
        "#
        )
    );
    let source = formatdoc!(
        r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON} ,
                {RUFF_JSON}
              ]
            }}
        "#
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        formatdoc!(
            r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON}
              ]
            }}
        "#
        )
    );
}

#[test]
fn append_keeps_the_end_of_line_comment_with_the_former_last_entry() {
    let source = formatdoc!(
        r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON},
                {RUFF_JSON} // about ruff
              ]
            }}
        "#
    );
    assert_eq!(
        added(&source, ConfigurationFormat::JsonWithComments, &python()),
        formatdoc!(
            r#"
                {{
                  "plugins": [
                    {SHELLCHECK_JSON},
                    {RUFF_JSON}, // about ruff
                    {PYTHON_JSON}
                  ]
                }}
            "#
        )
    );
}

#[test]
fn a_multiline_leading_comment_moves_with_its_entry() {
    let source = formatdoc!(
        r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON}, // keep shellcheck
                {RUFF_JSON}, /* about
                python */ {PYTHON_JSON}
              ]
            }}
        "#
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        formatdoc!(
            r#"
                {{
                  "plugins": [
                    {SHELLCHECK_JSON}, // keep shellcheck
                    /* about
                    python */ {PYTHON_JSON}
                  ]
                }}
            "#
        )
    );
}

#[test]
fn the_list_closes_on_a_new_line_after_an_end_of_line_comment() {
    let source = formatdoc!(
        r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON}, // keep shellcheck
                {RUFF_JSON} ]
            }}
        "#
    );
    assert_eq!(
        removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        formatdoc!(
            r#"
            {{
              "plugins": [
                {SHELLCHECK_JSON} // keep shellcheck
            ]
            }}
        "#
        )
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

const TOML_TABLES: &str = indoc! {r#"
    #:schema x

    [files]
    excludes = []

    [[plugins]]
    name      = "shellcheck" # first
    component = "s.wasm"

    [[plugins]]
    name      = "ruff"
    component = "r.wasm"

    [network]
    offline = true
"#};

#[test]
fn toml_tables_of_plugins_are_added_after_the_last_and_removed_whole() {
    assert_eq!(
        added(TOML_TABLES, ConfigurationFormat::Toml, &python()),
        indoc! {r#"
            #:schema x

            [files]
            excludes = []

            [[plugins]]
            name      = "shellcheck" # first
            component = "s.wasm"

            [[plugins]]
            name      = "ruff"
            component = "r.wasm"

            [[plugins]]
            name      = "python"
            component = "p.wasm"

            [network]
            offline = true
        "#}
    );
    assert_eq!(
        removed(TOML_TABLES, ConfigurationFormat::Toml, "ruff"),
        indoc! {r#"
            #:schema x

            [files]
            excludes = []

            [[plugins]]
            name      = "shellcheck" # first
            component = "s.wasm"

            [network]
            offline = true
        "#}
    );
    let last = indoc! {r#"
        [files]
        excludes = []

        [[plugins]]
        name = "ruff"
        component = "r.wasm"
    "#};
    assert_eq!(
        removed(last, ConfigurationFormat::Toml, "ruff"),
        indoc! {r#"
            [files]
            excludes = []
        "#}
    );
    assert_eq!(
        added(last, ConfigurationFormat::Toml, &python()),
        indoc! {r#"
            [files]
            excludes = []

            [[plugins]]
            name = "ruff"
            component = "r.wasm"

            [[plugins]]
            name      = "python"
            component = "p.wasm"
        "#}
    );
}

const YAML_BLOCK: &str = indoc! {r#"
    # settings
    plugins:
      - name: shellcheck # first
        component: s.wasm
      - name: ruff
        component: r.wasm
    files:
      excludes: []
"#};

#[test]
fn yaml_block_lists_take_and_lose_whole_items() {
    assert_eq!(
        added(YAML_BLOCK, ConfigurationFormat::Yaml, &python()),
        indoc! {r#"
            # settings
            plugins:
              - name: shellcheck # first
                component: s.wasm
              - name: ruff
                component: r.wasm
              - name: "python"
                component: "p.wasm"
            files:
              excludes: []
        "#}
    );
    assert_eq!(
        removed(YAML_BLOCK, ConfigurationFormat::Yaml, "shellcheck"),
        indoc! {r#"
            # settings
            plugins:
              - name: ruff
                component: r.wasm
            files:
              excludes: []
        "#}
    );
    let single = indoc! {r#"
        plugins:
        - name: ruff
          component: r.wasm
    "#};
    assert_eq!(removed(single, ConfigurationFormat::Yaml, "ruff"), "");
}

#[test]
fn a_missing_plugins_setting_is_created_in_each_format() {
    assert_eq!(
        added(
            indoc! {r#"
                [files]
                excludes = []"#},
            ConfigurationFormat::Toml,
            &python()
        ),
        indoc! {r#"
            [files]
            excludes = []

            [[plugins]]
            name      = "python"
            component = "p.wasm"
        "#}
    );
    assert_eq!(
        added("", ConfigurationFormat::Toml, &python()),
        indoc! {r#"
            [[plugins]]
            name      = "python"
            component = "p.wasm"
        "#}
    );
    assert_eq!(
        added("files: {}\n", ConfigurationFormat::Yaml, &python()),
        indoc! {r#"
            files: {}
            plugins:
              - name: "python"
                component: "p.wasm"
        "#}
    );
    assert_eq!(
        added(
            indoc! {r#"
                {
                  "files": {}
                }
            "#},
            ConfigurationFormat::Json,
            &python()
        ),
        formatdoc!(
            r#"
            {{
              "files": {{}},
              "plugins": [
                {PYTHON_JSON}
              ]
            }}
        "#
        )
    );
    assert_eq!(
        added("{}\n", ConfigurationFormat::Json, &python()),
        formatdoc!(
            r#"
            {{
              "plugins": [
                {PYTHON_JSON}
              ]
            }}
        "#
        )
    );
    assert_eq!(
        added("", ConfigurationFormat::Json, &python()),
        formatdoc!(
            r#"
            {{
              "plugins": [
                {PYTHON_JSON}
              ]
            }}
        "#
        )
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
        Err(ConfigurationEditError::PluginsIsNull)
    );
    for (error, statement, help) in [
        (
            ConfigurationEditError::UnparsableConfiguration,
            "the configuration file has syntax errors",
            Some("fix them before editing it"),
        ),
        (
            ConfigurationEditError::PluginsIsNull,
            "setting \"plugins\" in the configuration file holds null",
            Some("write an empty list first"),
        ),
        (
            ConfigurationEditError::RootIsNotAMapping,
            "the configuration file does not hold a mapping",
            None,
        ),
    ] {
        assert_eq!(error.to_string(), statement);
        assert_eq!(error.help(), help);
    }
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
        name: concat!("a\"b\\c\n", "\u{1}",).to_owned(),
        component: "x.wasm".to_owned(),
    };
    let edited = added("plugins = []\n", ConfigurationFormat::Toml, &entry);
    assert_eq!(
        edited,
        "plugins = [{ name = \"a\\\"b\\\\c\\n\\u0001\", component = \"x.wasm\" }]\n"
    );
}
