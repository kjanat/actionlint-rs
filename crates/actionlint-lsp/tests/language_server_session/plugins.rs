use std::path::PathBuf;

use actionlint::CheckSettings;
use actionlint_compiled_plugin_components_for_tests::CompiledPluginComponent;
use actionlint_compiled_plugin_components_for_tests::host_protocol_probe_plugin_component;
use actionlint_compiled_plugin_components_for_tests::step_name_required_plugin_component;
use actionlint_plugin_host::CompiledComponentStorage;
use actionlint_plugin_host::PluginLimits;
use actionlint_plugin_host::WasmtimeRuleProviderLoader;
use indoc::indoc;

use serde_json::Value;
use serde_json::json;

use crate::Editor;
use crate::notes::run_rshellcheck_plugin_in;
use crate::offset_of;
use crate::position_at;
use crate::publication;
use crate::publications;
use crate::range_of;
use crate::uri_of;

const WORKFLOW: &str = ".github/workflows/ci.yml";

const WORKFLOW_WITH_AN_UNNAMED_STEP: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - run: echo unnamed
"#};

#[test]
fn a_plugin_compiles_once_for_all_analyses_and_again_after_its_component_file_changes() {
    let component_file = PathBuf::from("/plugins/component.wasm");
    let store_on_disk = |editor: &mut Editor, component: CompiledPluginComponent| {
        editor.disk = editor
            .disk
            .clone()
            .with_file_of_bytes(&component_file, component.bytes());
    };
    let loader = WasmtimeRuleProviderLoader::new(
        PluginLimits::default(),
        CompiledComponentStorage::ProcessMemory,
    );
    let mut editor = Editor::in_workspace();
    editor.external_rule_provider_loader = Box::new(loader.clone());
    store_on_disk(&mut editor, step_name_required_plugin_component());
    editor.settings = CheckSettings {
        plugin_components: vec![component_file.clone()],
        ..CheckSettings::default()
    };
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_AN_UNNAMED_STEP);
    let mut published = vec![publications(&editor.analyze())];
    for version in 2..=3 {
        editor.replace_text(WORKFLOW, version, WORKFLOW_WITH_AN_UNNAMED_STEP);
        published.push(publications(&editor.analyze()));
    }
    let compilations_of_the_first_component = loader.compilation_count();
    store_on_disk(&mut editor, host_protocol_probe_plugin_component());
    editor.replace_text(WORKFLOW, 4, WORKFLOW_WITH_AN_UNNAMED_STEP);
    published.push(publications(&editor.analyze()));
    let compilations_after_the_change = loader.compilation_count();
    store_on_disk(&mut editor, step_name_required_plugin_component());
    editor.replace_text(WORKFLOW, 5, WORKFLOW_WITH_AN_UNNAMED_STEP);
    published.push(publications(&editor.analyze()));
    let compilations_after_the_change_back = loader.compilation_count();
    similar_asserts::assert_eq!(
        actual: published,
        expected: vec![
            vec![publication(WORKFLOW, Some(1), &["missing-step-name"])],
            vec![publication(WORKFLOW, Some(2), &["missing-step-name"])],
            vec![publication(WORKFLOW, Some(3), &["missing-step-name"])],
            vec![publication(WORKFLOW, Some(4), &["declared-code"])],
            vec![publication(WORKFLOW, Some(5), &["missing-step-name"])],
        ]
    );
    similar_asserts::assert_eq!(
        actual: [
            compilations_of_the_first_component,
            compilations_after_the_change,
            compilations_after_the_change_back
        ],
        expected: [1, 2, 2]
    );
}

const WORKFLOW_THAT_ECHOES_AN_UNQUOTED_VARIABLE: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - name: Echo
            run: echo $file
"#};

#[test]
fn a_shellcheck_finding_offers_the_shellcheck_fix_as_a_quick_fix_that_needs_review() {
    let mut editor = Editor::in_workspace();
    run_rshellcheck_plugin_in(&mut editor);
    editor.open(WORKFLOW, 1, WORKFLOW_THAT_ECHOES_AN_UNQUOTED_VARIABLE);
    editor.analyze();
    let text = WORKFLOW_THAT_ECHOES_AN_UNQUOTED_VARIABLE;
    let variable_start = offset_of(text, "$file");
    let variable_end = variable_start + "$file".len();
    let actions = editor.code_actions(WORKFLOW, range_of(text, "$file"));
    let offered: Vec<Value> = actions
        .as_array()
        .into_iter()
        .flatten()
        .filter(|action| crate::codes_of(&action["diagnostics"]) == vec!["SC2086"])
        .map(|action| {
            json!({
                "title": action["title"],
                "kind": action["kind"],
                "edits": action["edit"]["changes"][uri_of(WORKFLOW)],
            })
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: offered,
        expected: vec![json!({
            "title": "Apply the ShellCheck fix of SC2086",
            "kind": "quickfix.needs-review",
            "edits": [
                {
                    "range": { "start": position_at(text, variable_start), "end": position_at(text, variable_start) },
                    "newText": "\""
                },
                {
                    "range": { "start": position_at(text, variable_end), "end": position_at(text, variable_end) },
                    "newText": "\""
                },
            ],
        })]
    );
}
