use std::path::{Path, PathBuf};

use actionlint::{
    CommandLineSettings, CompiledComponentStorage, PluginLimits, PluginRuntime, PluginSupport,
};
use indoc::indoc;

use serde_json::{Value, json};

use crate::{Editor, offset_of, position_at, publication, publications, range_of, uri_of};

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

fn example_plugin_component(file_name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("../wasm32-wasip2/release")
        .join(file_name);
    assert!(
        path.is_file(),
        "{}: `mise run plugins` builds the plugin components",
        path.display()
    );
    path
}

#[test]
fn a_plugin_compiles_once_for_all_analyses_and_again_after_its_component_file_changes() {
    let component = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "language-server-session-plugin-{}.wasm",
        std::process::id()
    ));
    let step_name_required =
        example_plugin_component("actionlint_example_step_name_required_plugin.wasm");
    let misbehaving = example_plugin_component("actionlint_example_misbehaving_plugin.wasm");
    std::fs::copy(&step_name_required, &component).unwrap();
    let runtime = PluginRuntime::new(
        PluginLimits::default(),
        CompiledComponentStorage::ProcessMemory,
    );
    let mut editor = Editor::in_workspace();
    editor.plugins = PluginSupport::RunComponents(runtime.clone());
    editor.settings = CommandLineSettings {
        plugin_components: vec![component.clone()],
        ..CommandLineSettings::default()
    };
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_AN_UNNAMED_STEP);
    let mut published = vec![publications(&editor.analyze())];
    for version in 2..=3 {
        editor.replace_text(WORKFLOW, version, WORKFLOW_WITH_AN_UNNAMED_STEP);
        published.push(publications(&editor.analyze()));
    }
    let compilations_of_the_first_component = runtime.compilation_count();
    std::fs::copy(&misbehaving, &component).unwrap();
    editor.replace_text(WORKFLOW, 4, WORKFLOW_WITH_AN_UNNAMED_STEP);
    published.push(publications(&editor.analyze()));
    let compilations_after_the_change = runtime.compilation_count();
    std::fs::copy(&step_name_required, &component).unwrap();
    editor.replace_text(WORKFLOW, 5, WORKFLOW_WITH_AN_UNNAMED_STEP);
    published.push(publications(&editor.analyze()));
    let compilations_after_the_change_back = runtime.compilation_count();
    std::fs::remove_file(&component).unwrap();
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
    let runtime = PluginRuntime::new(
        PluginLimits::default(),
        CompiledComponentStorage::ProcessMemory,
    );
    let mut editor = Editor::in_workspace();
    editor.plugins = PluginSupport::RunComponents(runtime);
    editor.settings = CommandLineSettings {
        plugin_components: vec![example_plugin_component(
            "actionlint_plugin_rshellcheck.wasm",
        )],
        ..CommandLineSettings::default()
    };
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
