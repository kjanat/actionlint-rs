use actionlint::configuration::ConfigurationFormat;
use actionlint::configuration::editing::ConfigurationEditError;
use actionlint::configuration::editing::PluginEntry;
use actionlint::configuration::editing::add_plugin;
use actionlint::configuration::editing::remove_plugin;
use actionlint::configuration::editing::starter_configuration;
use actionlint::configuration::parse_configuration_file;
use actionlint_diagnostics::source_text::SourceId;
use actionlint_diagnostics::source_text::SourceText;
use indoc::formatdoc;
use indoc::indoc;

mod starter_configuration_text;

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
    similar_asserts::assert_eq!(actual: parsed.problems, expected: [], "{text}");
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
    similar_asserts::assert_eq!(
        actual: removed(&source, ConfigurationFormat::Toml, "ruff"),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: added(&source, ConfigurationFormat::Toml, &ruff()),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: added(&source, ConfigurationFormat::JsonWithComments, &ruff()),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: removed(&source, ConfigurationFormat::Toml, "ruff"),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: removed(&source, ConfigurationFormat::Toml, "ruff"),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: added(&source, ConfigurationFormat::JsonWithComments, &python()),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: removed(&source, ConfigurationFormat::JsonWithComments, "ruff"),
        expected: format!("{{\"plugins\": [{SHELLCHECK_JSON} /* keep */]}}\n")
    );
    similar_asserts::assert_eq!(
        actual: added("plugins = []\n", ConfigurationFormat::Toml, &python()),
        expected: format!("plugins = [{PYTHON_TOML}]\n")
    );
    similar_asserts::assert_eq!(
        actual: added("plugins: [ ]\n", ConfigurationFormat::Yaml, &python()),
        expected: "plugins: [ { name: \"python\", component: \"p.wasm\" } ]\n"
    );
    similar_asserts::assert_eq!(
        actual: removed(
            &format!("plugins = [{SHELLCHECK_TOML}, {RUFF_TOML}]\n"),
            ConfigurationFormat::Toml,
            "shellcheck"
        ),
        expected: format!("plugins = [{RUFF_TOML}]\n")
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
    similar_asserts::assert_eq!(
        actual: added(TOML_TABLES, ConfigurationFormat::Toml, &python()),
        expected: indoc! {r#"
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
    similar_asserts::assert_eq!(
        actual: removed(TOML_TABLES, ConfigurationFormat::Toml, "ruff"),
        expected: indoc! {r#"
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
    similar_asserts::assert_eq!(
        actual: removed(last, ConfigurationFormat::Toml, "ruff"),
        expected: indoc! {r#"
            [files]
            excludes = []
        "#}
    );
    similar_asserts::assert_eq!(
        actual: added(last, ConfigurationFormat::Toml, &python()),
        expected: indoc! {r#"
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

const TOML_TABLES_WITH_PLUGIN_OPTIONS: &str = indoc! {r#"
    [[plugins]]
    name      = "shellcheck"
    component = "s.wasm"

    [plugins.options]
    severity = "warning"

    [[plugins]]
    name      = "ruff"
    component = "r.wasm"

    [plugins.options]
    select = ["E"]

    [network]
    offline = true
"#};

#[test]
fn toml_options_tables_of_a_plugin_stay_with_its_entry_when_plugins_are_added_or_removed() {
    similar_asserts::assert_eq!(
        actual: added(TOML_TABLES_WITH_PLUGIN_OPTIONS, ConfigurationFormat::Toml, &python()),
        expected: indoc! {r#"
            [[plugins]]
            name      = "shellcheck"
            component = "s.wasm"

            [plugins.options]
            severity = "warning"

            [[plugins]]
            name      = "ruff"
            component = "r.wasm"

            [plugins.options]
            select = ["E"]

            [[plugins]]
            name      = "python"
            component = "p.wasm"

            [network]
            offline = true
        "#}
    );
    similar_asserts::assert_eq!(
        actual: removed(TOML_TABLES_WITH_PLUGIN_OPTIONS, ConfigurationFormat::Toml, "shellcheck"),
        expected: indoc! {r#"
            [[plugins]]
            name      = "ruff"
            component = "r.wasm"

            [plugins.options]
            select = ["E"]

            [network]
            offline = true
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
    similar_asserts::assert_eq!(
        actual: added(YAML_BLOCK, ConfigurationFormat::Yaml, &python()),
        expected: indoc! {r#"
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
    similar_asserts::assert_eq!(
        actual: removed(YAML_BLOCK, ConfigurationFormat::Yaml, "shellcheck"),
        expected: indoc! {r#"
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
    similar_asserts::assert_eq!(actual: removed(single, ConfigurationFormat::Yaml, "ruff"), expected: "");
}

#[test]
fn a_missing_plugins_setting_is_created_in_each_format() {
    similar_asserts::assert_eq!(
        actual: added(
            indoc! {r#"
                [files]
                excludes = []"#},
            ConfigurationFormat::Toml,
            &python()
        ),
        expected: indoc! {r#"
            [files]
            excludes = []

            [[plugins]]
            name      = "python"
            component = "p.wasm"
        "#}
    );
    similar_asserts::assert_eq!(
        actual: added("", ConfigurationFormat::Toml, &python()),
        expected: indoc! {r#"
            [[plugins]]
            name      = "python"
            component = "p.wasm"
        "#}
    );
    similar_asserts::assert_eq!(
        actual: added("files: {}\n", ConfigurationFormat::Yaml, &python()),
        expected: indoc! {r#"
            files: {}
            plugins:
              - name: "python"
                component: "p.wasm"
        "#}
    );
    similar_asserts::assert_eq!(
        actual: added(
            indoc! {r#"
                {
                  "files": {}
                }
            "#},
            ConfigurationFormat::Json,
            &python()
        ),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: added("{}\n", ConfigurationFormat::Json, &python()),
        expected: formatdoc!(
            r#"
            {{
              "plugins": [
                {PYTHON_JSON}
              ]
            }}
        "#
        )
    );
    similar_asserts::assert_eq!(
        actual: added("", ConfigurationFormat::Json, &python()),
        expected: formatdoc!(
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
    similar_asserts::assert_eq!(
        actual: add_plugin("a = [", ConfigurationFormat::Toml, &python()),
        expected: Err(ConfigurationEditError::UnparsableConfiguration)
    );
    similar_asserts::assert_eq!(
        actual: add_plugin("[1]", ConfigurationFormat::Json, &python()),
        expected: Err(ConfigurationEditError::RootIsNotAMapping)
    );
    similar_asserts::assert_eq!(
        actual: add_plugin("plugins: 3\n", ConfigurationFormat::Yaml, &python()),
        expected: Err(ConfigurationEditError::PluginsIsNotAList)
    );
    similar_asserts::assert_eq!(
        actual: add_plugin("plugins:\n", ConfigurationFormat::Yaml, &python()),
        expected: Err(ConfigurationEditError::PluginsIsNull)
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
        similar_asserts::assert_eq!(actual: error.to_string(), expected: statement);
        similar_asserts::assert_eq!(actual: error.help(), expected: help);
    }
    similar_asserts::assert_eq!(
        actual: add_plugin(YAML_BLOCK, ConfigurationFormat::Yaml, &ruff()),
        expected: Err(ConfigurationEditError::PluginAlreadyDeclared {
            name: "ruff".to_owned()
        })
    );
    for (text, format) in [
        (YAML_BLOCK, ConfigurationFormat::Yaml),
        ("", ConfigurationFormat::Yaml),
        ("files: {}\n", ConfigurationFormat::Yaml),
    ] {
        similar_asserts::assert_eq!(
            actual: remove_plugin(text, format, "missing"),
            expected: Err(ConfigurationEditError::NoPluginNamed {
                name: "missing".to_owned()
            })
        );
    }
    similar_asserts::assert_eq!(
        actual: ConfigurationEditError::NoPluginNamed {
            name: "missing".to_owned()
        }
        .to_string(),
        expected: "the configuration declares no plugin named \"missing\""
    );
    similar_asserts::assert_eq!(
        actual: ConfigurationEditError::PluginAlreadyDeclared {
            name: "ruff".to_owned()
        }
        .to_string(),
        expected: "the configuration already declares plugin \"ruff\""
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
        similar_asserts::assert_eq!(actual: edited, expected: starter, "{format}");
    }
}

#[test]
fn quotes_and_control_characters_are_escaped_in_new_entries() {
    let entry = PluginEntry {
        name: concat!("a\"b\\c\n", "\u{1}",).to_owned(),
        component: "x.wasm".to_owned(),
    };
    let edited = added("plugins = []\n", ConfigurationFormat::Toml, &entry);
    similar_asserts::assert_eq!(
        actual: edited,
        expected: "plugins = [{ name = \"a\\\"b\\\\c\\n\\u0001\", component = \"x.wasm\" }]\n"
    );
}

fn declared_plugins(text: &str, format: ConfigurationFormat) -> Vec<(String, String)> {
    let source = SourceText::new(SourceId::new(0), "edited", text).unwrap();
    let parsed = parse_configuration_file(&source, format);
    similar_asserts::assert_eq!(actual: parsed.problems, expected: [], "{text}");
    parsed
        .configuration
        .plugins
        .into_iter()
        .map(|plugin| (plugin.name.value, plugin.component.value))
        .collect()
}

fn comment_lines(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|line| line.starts_with('#') || line.starts_with("//"))
        .collect()
}

#[test]
fn an_edited_file_keeps_its_comments_and_reads_back_with_the_edited_plugin_list() {
    let ruff_declared = ("ruff".to_owned(), "r.wasm".to_owned());
    let python_declared = ("python".to_owned(), "p.wasm".to_owned());
    let only_ruff = [ruff_declared.clone()];
    let only_python = [python_declared.clone()];
    let ruff_and_python = [ruff_declared, python_declared];
    for (format, text, comments) in [
        (
            ConfigurationFormat::Yaml,
            indoc! {r#"
                # linters
                plugins:
                  # the Python linter
                  - name: ruff
                    component: r.wasm
            "#},
            vec!["# linters", "# the Python linter"],
        ),
        (
            ConfigurationFormat::Toml,
            indoc! {r#"
                # linters
                plugins = [
                  # the Python linter
                  { name = "ruff", component = "r.wasm" },
                ]
            "#},
            vec!["# linters", "# the Python linter"],
        ),
        (
            ConfigurationFormat::JsonWithComments,
            indoc! {r#"
                {
                  // linters
                  "plugins": [
                    // the Python linter
                    { "name": "ruff", "component": "r.wasm" }
                  ]
                }
            "#},
            vec!["// linters", "// the Python linter"],
        ),
        (
            ConfigurationFormat::Json,
            indoc! {r#"
                {
                  "plugins": [
                    { "name": "ruff", "component": "r.wasm" }
                  ]
                }
            "#},
            vec![],
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: declared_plugins(text, format),
            expected: only_ruff.as_slice(),
            "{format}"
        );
        let with_python = add_plugin(text, format, &python()).unwrap();
        similar_asserts::assert_eq!(
            actual: comment_lines(&with_python),
            expected: comments,
            "{format}"
        );
        similar_asserts::assert_eq!(
            actual: declared_plugins(&with_python, format),
            expected: ruff_and_python.as_slice(),
            "{format}"
        );
        let without_ruff = remove_plugin(&with_python, format, "ruff").unwrap();
        similar_asserts::assert_eq!(
            actual: declared_plugins(&without_ruff, format),
            expected: only_python.as_slice(),
            "{format}"
        );
        let without_python = remove_plugin(&with_python, format, "python").unwrap();
        similar_asserts::assert_eq!(
            actual: comment_lines(&without_python),
            expected: comments,
            "{format}"
        );
        similar_asserts::assert_eq!(
            actual: declared_plugins(&without_python, format),
            expected: only_ruff.as_slice(),
            "{format}"
        );
    }
}
