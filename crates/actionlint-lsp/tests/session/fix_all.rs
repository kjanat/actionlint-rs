use actionlint_lsp::FIX_ALL_KIND;
use actionlint_lsp::FIX_ALL_TITLE;
use indoc::indoc;
use serde_json::Value;
use serde_json::json;

use crate::Editor;
use crate::publication;
use crate::publications;
use crate::text_with_edits_applied;
use crate::uri_of;
use crate::whole_document;

const WORKFLOW: &str = ".github/workflows/ci.yml";

const WORKFLOW_WITH_TWO_SAFE_FIXES_AND_ONE_TO_REVIEW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test: # actionlint:ignore job-id
        runs-on: ubuntu-latest
        steps:
          - uses: https://github.com/octo/setup@0123456789abcdef0123456789abcdef01234567
          - if: startsWith('refs/tags/', github.ref)
            run: echo tag
"#};

const FIXED_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - uses: octo/setup@0123456789abcdef0123456789abcdef01234567
          - if: startsWith('refs/tags/', github.ref)
            run: echo tag
"#};

fn capabilities(code_action: Value) -> Value {
    json!({
        "workspace": { "workspaceEdit": { "documentChanges": true } },
        "textDocument": { "codeAction": code_action },
        "experimental": { "actionlint/analysisNotes": true }
    })
}

fn accepts_code_action_literals() -> Value {
    capabilities(json!({
        "codeActionLiteralSupport": {
            "codeActionKind": { "valueSet": ["quickfix", "source.fixAll"] }
        }
    }))
}

fn actions_of_kinds(editor: &mut Editor, only: Option<&[&str]>) -> Vec<Value> {
    let mut context = json!({ "diagnostics": [] });
    if let Some(only) = only {
        context["only"] = json!(only);
    }
    editor.request(
        "textDocument/codeAction",
        json!({
            "textDocument": { "uri": uri_of(WORKFLOW) },
            "range": whole_document(WORKFLOW_WITH_TWO_SAFE_FIXES_AND_ONE_TO_REVIEW),
            "context": context
        }),
    )["result"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn titles_and_kinds(actions: &[Value]) -> Vec<Value> {
    actions
        .iter()
        .map(|action| json!([action["title"], action["kind"]]))
        .collect()
}

fn editor_with_the_published_workflow(capabilities: Value) -> Editor {
    let mut editor = Editor::with_capabilities(capabilities);
    editor.remote_files = Box::new(crate::offline);
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_TWO_SAFE_FIXES_AND_ONE_TO_REVIEW);
    editor.analyze();
    editor
}

#[test]
fn fix_all_applies_every_safe_fix_of_the_file_and_leaves_the_fix_that_needs_review() {
    let mut editor = editor_with_the_published_workflow(accepts_code_action_literals());
    let actions = actions_of_kinds(&mut editor, Some(&["source.fixAll"]));
    similar_asserts::assert_eq!(
        actual: titles_and_kinds(&actions),
        expected: vec![json!([FIX_ALL_TITLE, FIX_ALL_KIND])]
    );
    let fixed = text_with_edits_applied(
        WORKFLOW_WITH_TWO_SAFE_FIXES_AND_ONE_TO_REVIEW,
        &actions[0]["edit"]["documentChanges"][0]["edits"],
    );
    similar_asserts::assert_eq!(actual: fixed.as_str(), expected: FIXED_WORKFLOW);
    editor.replace_text(WORKFLOW, 2, &fixed);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(
            WORKFLOW,
            Some(2),
            &["literal-searched-for-computed-affix"]
        )]
    );
}

#[test]
fn fix_all_is_offered_only_when_the_request_names_its_kind() {
    let mut editor = editor_with_the_published_workflow(accepts_code_action_literals());
    for (only, expected) in [
        (
            Some(&["source"][..]),
            vec![json!([FIX_ALL_TITLE, FIX_ALL_KIND])],
        ),
        (
            Some(&["quickfix"][..]),
            vec![
                json!(["Remove the suppression comment", "quickfix"]),
                json!([
                    r#"Write "octo/setup@0123456789abcdef0123456789abcdef01234567""#,
                    "quickfix"
                ]),
                json!([
                    "Swap the arguments of startsWith()",
                    "quickfix.needs-review"
                ]),
            ],
        ),
        (
            Some(&["quickfix.needs-review"][..]),
            vec![json!([
                "Swap the arguments of startsWith()",
                "quickfix.needs-review"
            ])],
        ),
    ] {
        similar_asserts::assert_eq!(
            actual: titles_and_kinds(&actions_of_kinds(&mut editor, only)),
            expected: expected,
            "only {only:?}"
        );
    }
    similar_asserts::assert_eq!(
        actual: titles_and_kinds(&actions_of_kinds(&mut editor, None))
            .contains(&json!([FIX_ALL_TITLE, FIX_ALL_KIND])),
        expected: false
    );
}

#[test]
fn a_client_without_code_action_literals_is_offered_no_fix_all() {
    let mut editor = editor_with_the_published_workflow(capabilities(json!({})));
    similar_asserts::assert_eq!(
        actual: actions_of_kinds(&mut editor, Some(&["source.fixAll"])),
        expected: Vec::<Value>::new()
    );
}
