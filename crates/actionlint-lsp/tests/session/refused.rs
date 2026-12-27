use indoc::indoc;
use serde_json::Value;
use serde_json::json;

use crate::Editor;
use crate::uri_of;

const WORKFLOW: &str = ".github/workflows/ci.yml";

const WORKFLOW_TEXT: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - run: echo test
"#};

fn log_message(kind: u8, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "method": "window/logMessage",
        "params": { "type": kind, "message": message }
    })
}

fn error_of(response: &Value) -> Value {
    json!([response["error"]["code"], response["error"]["message"]])
}

#[test]
fn a_document_without_a_file_uri_is_logged_and_never_checked() {
    let mut editor = Editor::in_workspace();
    let unchecked = log_message(
        3,
        "untitled:Untitled-1 is not checked because it is not a file URI",
    );
    let opened = editor.notify(
        "textDocument/didOpen",
        json!({ "textDocument": {
            "uri": "untitled:Untitled-1", "languageId": "yaml", "version": 1, "text": "on: push\n"
        } }),
    );
    let changed = editor.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": "untitled:Untitled-1", "version": 2 },
            "contentChanges": [{ "text": "on: pull_request\n" }]
        }),
    );
    let closed = editor.notify(
        "textDocument/didClose",
        json!({ "textDocument": { "uri": "untitled:Untitled-1" } }),
    );
    similar_asserts::assert_eq!(
        actual: [opened, changed, closed],
        expected: [
            vec![unchecked.clone()],
            vec![unchecked.clone()],
            vec![unchecked]
        ]
    );
    similar_asserts::assert_eq!(actual: editor.snapshots().len(), expected: 0);
}

#[test]
fn a_change_of_a_document_that_is_not_open_is_logged() {
    let mut editor = Editor::in_workspace();
    similar_asserts::assert_eq!(
        actual: editor.replace_text(WORKFLOW, 2, WORKFLOW_TEXT),
        expected: vec![log_message(
            1,
            &format!("{} changed without being opened first", uri_of(WORKFLOW))
        )]
    );
    similar_asserts::assert_eq!(actual: editor.snapshots().len(), expected: 0);
}

#[test]
fn a_notification_with_invalid_parameters_is_logged_and_an_unknown_one_is_dropped() {
    let mut editor = Editor::in_workspace();
    let logged = editor.notify("textDocument/didOpen", json!({ "textDocument": 5 }));
    let prefix = "the parameters of textDocument/didOpen are invalid: ";
    similar_asserts::assert_eq!(
        actual: logged
            .iter()
            .map(|message| json!([
                message["method"],
                message["params"]["type"],
                message["params"]["message"].as_str().and_then(|text| text.get(..prefix.len()))
            ]))
            .collect::<Vec<Value>>(),
        expected: vec![json!(["window/logMessage", 1, prefix])]
    );
    similar_asserts::assert_eq!(
        actual: editor.notify("$/setTrace", json!({ "value": "off" })),
        expected: Vec::<Value>::new()
    );
}

#[test]
fn an_unknown_request_and_invalid_parameters_get_error_responses() {
    let mut editor = Editor::in_workspace();
    similar_asserts::assert_eq!(
        actual: error_of(&editor.request("textDocument/completion", json!({}))),
        expected: json!([-32601, "the server does not handle textDocument/completion"])
    );
    let invalid: Vec<Value> = [
        ("textDocument/hover", json!({ "position": 1 })),
        ("textDocument/codeAction", json!({})),
        ("textDocument/prepareRename", json!({ "position": 1 })),
        ("textDocument/rename", json!({ "position": 1 })),
    ]
    .into_iter()
    .map(|(method, parameters)| editor.request(method, parameters)["error"]["code"].clone())
    .collect();
    similar_asserts::assert_eq!(actual: invalid, expected: vec![json!(-32602); 4]);
}

#[test]
fn requests_about_a_file_without_findings_get_empty_answers() {
    let mut editor = Editor::in_workspace();
    let start = json!({ "line": 0, "character": 0 });
    let answers: Vec<Value> = ["untitled:Untitled-1", "file:///elsewhere.yml"]
        .into_iter()
        .flat_map(|uri| {
            [
                editor.request(
                    "textDocument/codeAction",
                    json!({
                        "textDocument": { "uri": uri },
                        "range": { "start": start, "end": start },
                        "context": { "diagnostics": [] }
                    }),
                )["result"]
                    .clone(),
                editor.request(
                    "textDocument/hover",
                    json!({ "textDocument": { "uri": uri }, "position": start }),
                )["result"]
                    .clone(),
            ]
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: answers,
        expected: vec![json!([]), Value::Null, json!([]), Value::Null]
    );
}

#[test]
fn a_request_after_the_shutdown_request_is_refused() {
    let mut editor = Editor::in_workspace();
    editor.request("shutdown", Value::Null);
    similar_asserts::assert_eq!(
        actual: error_of(&editor.request("textDocument/hover", json!({}))),
        expected: json!([-32600, "textDocument/hover arrived after the shutdown request"])
    );
}
