use std::path::Path;

use actionlint::editor_features::document_snapshot::DocumentSnapshot;
use serde_json::Value;
use serde_json::json;

use crate::document_snapshot::rename_edits;
use crate::lint_result::SourcePosition;

struct SharedRename {
    workflow: &'static str,
    renamed_workflow: &'static str,
    expected: Value,
}

impl SharedRename {
    fn new(workflow: &'static str, renamed_workflow: &'static str, expected: &str) -> Self {
        Self {
            workflow,
            renamed_workflow,
            expected: serde_json::from_str(expected).unwrap(),
        }
    }

    fn text(&self, key: &str) -> &str {
        self.expected[key].as_str().unwrap()
    }

    fn list(&self, key: &str) -> &[Value] {
        self.expected[key].as_array().unwrap()
    }
}

fn shared_renames() -> [SharedRename; 2] {
    [
        SharedRename::new(
            include_str!("../../../tests/fixtures/rename/environment-variable/workflow.yml"),
            include_str!(
                "../../../tests/fixtures/rename/environment-variable/renamed-workflow.yml"
            ),
            include_str!("../../../tests/fixtures/rename/environment-variable/rename.json"),
        ),
        SharedRename::new(
            include_str!("../../../tests/fixtures/rename/job-id/workflow.yml"),
            include_str!("../../../tests/fixtures/rename/job-id/renamed-workflow.yml"),
            include_str!("../../../tests/fixtures/rename/job-id/rename.json"),
        ),
    ]
}

fn position_of(text: &str, offset: &Value) -> SourcePosition {
    let before = &text[..usize::try_from(offset.as_u64().unwrap()).unwrap()];
    let line_start = before.rfind('\n').map_or(0, |index| index + 1);
    SourcePosition {
        line: u32::try_from(before.matches('\n').count() + 1).unwrap(),
        column: u32::try_from(before[line_start..].encode_utf16().count() + 1).unwrap(),
    }
}

fn snapshot_of(shared: &SharedRename) -> DocumentSnapshot {
    let path = shared.text("path");
    DocumentSnapshot::new(path, Path::new(path), shared.workflow).unwrap()
}

#[test]
fn the_shared_renames_have_the_same_edits_and_refusals_here() {
    for shared in shared_renames() {
        let snapshot = snapshot_of(&shared);
        let answer = |cursor: &Value, new_name: &str| {
            let position = position_of(shared.workflow, cursor);
            rename_edits(&snapshot, shared.workflow, position, new_name)
        };
        for cursor in shared.list("cursors") {
            let edits = answer(cursor, shared.text("newName")).unwrap();
            let edits = serde_json::to_value(edits).unwrap();
            similar_asserts::assert_eq!(
                actual: (&edits["symbol"], &edits["name"]),
                expected: (&shared.expected["symbol"], &shared.expected["name"])
            );
            let spans: Vec<Value> = edits["edits"]
                .as_array()
                .unwrap()
                .iter()
                .map(|edit| edit["location"]["byteSpan"].clone())
                .collect();
            similar_asserts::assert_eq!(actual: spans, expected: shared.list("editedByteSpans"));
        }
        for refusal in shared.list("refusals") {
            let new_name = refusal["newName"].as_str().unwrap();
            let problem = answer(&shared.list("cursors")[0], new_name).unwrap_err();
            similar_asserts::assert_eq!(
                actual: json!([problem.statement, problem.help]),
                expected: json!([refusal["statement"], refusal["help"]])
            );
        }
    }
}

#[test]
fn a_changed_text_is_refused_and_a_place_without_a_name_renames_nothing() {
    let [shared, _] = shared_renames();
    let snapshot = snapshot_of(&shared);
    let answer = |text: &str, line, column| {
        rename_edits(
            &snapshot,
            text,
            SourcePosition { line, column },
            "SALUTATION",
        )
        .map(|edits| edits.is_some())
        .map_err(|problem| (problem.statement, problem.help))
    };
    similar_asserts::assert_eq!(
        actual: [
            answer(shared.renamed_workflow, 1, 1),
            answer(shared.workflow, 1, 1),
            answer(shared.workflow, 0, 0),
        ],
        expected: [
            Err((
                format!("\"{}\" changed after it was read", shared.text("path")),
                Some("make a DocumentSnapshot of the current text".to_owned())
            )),
            Ok(false),
            Ok(false),
        ]
    );
}
