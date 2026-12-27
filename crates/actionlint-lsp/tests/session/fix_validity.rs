use indoc::formatdoc;
use indoc::indoc;
use serde_json::Value;
use serde_json::json;

use crate::Editor;
use crate::disk;
use crate::methods;
use crate::position_of;
use crate::publication;
use crate::publications;
use crate::range_of;
use crate::text_with_edits_applied;
use crate::uri_of;
use crate::whole_document;

const WORKFLOW: &str = ".github/workflows/ci.yml";
const OTHER_WORKFLOW: &str = ".github/workflows/other.yml";
const THIRD_WORKFLOW: &str = ".github/workflows/third.yml";
const SETUP_ACTION: &str = "actions/setup/action.yml";

const WORKFLOW_WITH_SWAPPED_ARGUMENTS: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - if: startsWith('refs/tags/', github.ref)
            run: echo tag
"#};

const SWAPPED: &str = "startsWith('refs/tags/', github.ref)";
const FIXED: &str = "startsWith(github.ref, 'refs/tags/')";
const SWAPPED_ARGUMENTS: &[&str] = &["literal-searched-for-computed-affix"];

const OTHER_WORKFLOW_TEXT: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      other:
        runs-on: ubuntu-latest
        steps:
          - run: echo other
"#};

const SETUP_ACTION_TEXT: &str = indoc! {r#"
    name: Setup
    description: Set up
    runs:
      using: composite
      steps:
        - run: echo setup
          shell: bash
"#};

fn versioned_edits() -> Value {
    json!({ "workspace": { "workspaceEdit": { "documentChanges": true } } })
}

fn offered_fixes(editor: &mut Editor, text: &str) -> Vec<Value> {
    editor
        .code_actions(WORKFLOW, whole_document(text))
        .as_array()
        .into_iter()
        .flatten()
        .filter(|action| {
            action["kind"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("quickfix"))
        })
        .cloned()
        .collect()
}

fn text_after_each_offered_fix(editor: &mut Editor, text: &str) -> Vec<String> {
    offered_fixes(editor, text)
        .iter()
        .map(|fix| text_with_edits_applied(text, &fix["edit"]["documentChanges"][0]["edits"]))
        .collect()
}

#[test]
fn an_edit_of_an_unrelated_document_keeps_the_fix_before_the_recheck() {
    let mut editor = Editor::with_capabilities(versioned_edits());
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
    editor.open(OTHER_WORKFLOW, 1, OTHER_WORKFLOW_TEXT);
    editor.analyze();
    editor.replace_text(
        OTHER_WORKFLOW,
        2,
        &format!("{OTHER_WORKFLOW_TEXT}# edited\n"),
    );
    similar_asserts::assert_eq!(
        actual: text_after_each_offered_fix(&mut editor, WORKFLOW_WITH_SWAPPED_ARGUMENTS),
        expected: vec![WORKFLOW_WITH_SWAPPED_ARGUMENTS.replace(SWAPPED, FIXED)]
    );
}

#[test]
fn an_edit_of_a_called_action_withholds_the_fix_and_the_hover_until_the_recheck() {
    let workflow = formatdoc! {r#"
        {WORKFLOW_WITH_SWAPPED_ARGUMENTS}      - uses: $/actions/setup
    "#};
    let mut editor = Editor::with_capabilities(versioned_edits());
    editor.open(WORKFLOW, 1, &workflow);
    editor.open(SETUP_ACTION, 1, SETUP_ACTION_TEXT);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(WORKFLOW, Some(1), SWAPPED_ARGUMENTS)]
    );
    editor.replace_text(SETUP_ACTION, 2, &format!("# edited\n{SETUP_ACTION_TEXT}"));
    similar_asserts::assert_eq!(
        actual: offered_fixes(&mut editor, &workflow),
        expected: Vec::<Value>::new()
    );
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, position_of(&workflow, "startsWith")),
        expected: Value::Null
    );
    editor.analyze();
    similar_asserts::assert_eq!(
        actual: text_after_each_offered_fix(&mut editor, &workflow),
        expected: vec![workflow.replace(SWAPPED, FIXED)]
    );
}

#[test]
fn a_line_inserted_above_the_finding_moves_its_hover_and_its_fix_before_the_recheck() {
    let mut editor = Editor::with_capabilities(versioned_edits());
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
    editor.analyze();
    let moved = format!("# top\n{WORKFLOW_WITH_SWAPPED_ARGUMENTS}");
    editor.replace_text(WORKFLOW, 2, &moved);
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, position_of(&moved, "startsWith"))["range"].clone(),
        expected: range_of(&moved, SWAPPED)
    );
    let fixes = offered_fixes(&mut editor, &moved);
    similar_asserts::assert_eq!(
        actual: fixes
            .iter()
            .map(|fix| fix["edit"]["documentChanges"][0]["textDocument"].clone())
            .collect::<Vec<Value>>(),
        expected: vec![json!({ "uri": uri_of(WORKFLOW), "version": 2 })]
    );
    similar_asserts::assert_eq!(
        actual: text_after_each_offered_fix(&mut editor, &moved),
        expected: vec![moved.replace(SWAPPED, FIXED)]
    );
}

#[test]
fn an_edit_of_a_workflow_that_shares_the_name_withholds_the_duplicate_name_finding() {
    let build = formatdoc! {r#"
        name: Build
        {WORKFLOW_WITH_SWAPPED_ARGUMENTS}"#}
    .replace(SWAPPED, "github.ref == 'refs/heads/main'");
    let other_build = formatdoc! {r#"
        name: Build
        {OTHER_WORKFLOW_TEXT}"#};
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, &build);
    editor.open(OTHER_WORKFLOW, 1, &other_build);
    editor.open(THIRD_WORKFLOW, 1, OTHER_WORKFLOW_TEXT);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![
            publication(WORKFLOW, Some(1), &["workflow-name-used-twice"]),
            publication(OTHER_WORKFLOW, Some(1), &["workflow-name-used-twice"]),
        ]
    );
    let on_the_name = position_of(&build, "Build");
    let name = range_of(&build, "Build");
    editor.replace_text(
        THIRD_WORKFLOW,
        2,
        &format!("{OTHER_WORKFLOW_TEXT}# edited\n"),
    );
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, on_the_name.clone())["range"].clone(),
        expected: name
    );
    editor.replace_text(
        OTHER_WORKFLOW,
        2,
        &other_build.replace("name: Build", "name: Deploy"),
    );
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, on_the_name),
        expected: Value::Null
    );
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![
            publication(WORKFLOW, None, &[]),
            publication(OTHER_WORKFLOW, None, &[]),
        ]
    );
}

#[test]
fn a_failed_recheck_withdraws_only_the_fixes_whose_inputs_changed() {
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&[(".git/HEAD", "")]);
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
    editor.analyze();
    editor.disk = disk(&[
        (".git/HEAD", ""),
        (".github/actionlint.yaml/inside", "a directory"),
    ]);
    editor.file_changed_on_disk(OTHER_WORKFLOW);
    let after_the_unrelated_change = methods(&editor.analyze());
    let fixes_after_the_unrelated_change =
        offered_fixes(&mut editor, WORKFLOW_WITH_SWAPPED_ARGUMENTS).len();
    editor.file_changed_on_disk(".github/actionlint.yaml");
    let after_the_configuration_change = methods(&editor.analyze());
    let fixes_after_the_configuration_change =
        offered_fixes(&mut editor, WORKFLOW_WITH_SWAPPED_ARGUMENTS).len();
    similar_asserts::assert_eq!(
        actual: (after_the_unrelated_change, after_the_configuration_change),
        expected: (
            vec!["window/logMessage".to_owned(), "window/showMessage".to_owned()],
            vec!["window/logMessage".to_owned()]
        )
    );
    similar_asserts::assert_eq!(
        actual: (fixes_after_the_unrelated_change, fixes_after_the_configuration_change),
        expected: (1, 0)
    );
}
