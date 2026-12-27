use indoc::formatdoc;
use serde_json::Value;
use serde_json::json;

use crate::command_line_test_support::ScratchTree;
use crate::command_line_test_support::parsed_json;
use crate::command_line_test_support::run_in;
use crate::command_line_test_support::text;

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
            include_str!("../../../../tests/fixtures/rename/environment-variable/workflow.yml"),
            include_str!(
                "../../../../tests/fixtures/rename/environment-variable/renamed-workflow.yml"
            ),
            include_str!("../../../../tests/fixtures/rename/environment-variable/rename.json"),
        ),
        SharedRename::new(
            include_str!("../../../../tests/fixtures/rename/job-id/workflow.yml"),
            include_str!("../../../../tests/fixtures/rename/job-id/renamed-workflow.yml"),
            include_str!("../../../../tests/fixtures/rename/job-id/rename.json"),
        ),
    ]
}

fn place_of(path: &str, text: &str, offset: &Value) -> String {
    let before = &text[..usize::try_from(offset.as_u64().unwrap()).unwrap()];
    let line = before.matches('\n').count() + 1;
    let column = before
        .chars()
        .rev()
        .take_while(|character| *character != '\n')
        .count()
        + 1;
    format!("{path}:{line}:{column}")
}

#[test]
fn the_shared_renames_have_the_same_edits_and_refusals_here() {
    for shared in shared_renames() {
        let path = shared.text("path");
        let new_name = shared.text("newName");
        let tree = ScratchTree::git_repository_in_target_directory("rename-shared");
        for cursor in shared.list("cursors") {
            tree.write(path, shared.workflow);
            let place = place_of(path, shared.workflow, cursor);
            let output = run_in(tree.root(), &["rename", "--json", &place, new_name]);
            similar_asserts::assert_eq!(
                actual: (text(&output.stderr), output.status.code()),
                expected: ("", Some(0))
            );
            let edits: Vec<(Value, Value)> = parsed_json(&output)["edits"]
                .as_array()
                .unwrap()
                .iter()
                .map(|edit| {
                    (
                        edit["location"]["byte_span"].clone(),
                        edit["replacement"].clone(),
                    )
                })
                .collect();
            let expected: Vec<(Value, Value)> = shared
                .list("editedByteSpans")
                .iter()
                .map(|span| (span.clone(), json!(new_name)))
                .collect();
            similar_asserts::assert_eq!(actual: edits, expected: expected);
            similar_asserts::assert_eq!(actual: tree.read(path), expected: shared.renamed_workflow);
        }
        tree.write(path, shared.workflow);
        let place = place_of(path, shared.workflow, &shared.list("cursors")[0]);
        for refusal in shared.list("refusals") {
            let output = run_in(
                tree.root(),
                &["rename", &place, refusal["newName"].as_str().unwrap()],
            );
            let statement = refusal["statement"].as_str().unwrap();
            let hint = refusal["help"]
                .as_str()
                .map_or_else(String::new, |help| format!("Hint: {help}\n"));
            similar_asserts::assert_eq!(
                actual: (text(&output.stdout), text(&output.stderr), output.status.code()),
                expected: ("", format!("{statement}\n{hint}").as_str(), Some(2))
            );
        }
        similar_asserts::assert_eq!(actual: tree.read(path), expected: shared.workflow);
    }
}

#[test]
fn a_rename_edits_the_named_file_of_another_repository_and_says_so() {
    let [_, shared] = shared_renames();
    let path = shared.text("path");
    let here = ScratchTree::git_repository_in_target_directory("rename-here");
    let elsewhere = ScratchTree::git_repository_in_target_directory("rename-elsewhere");
    here.write(path, shared.workflow);
    elsewhere.write(path, shared.workflow);
    let absolute = elsewhere.path(path).to_string_lossy().into_owned();
    let place = place_of(&absolute, shared.workflow, &shared.list("cursors")[0]);
    let output = run_in(here.root(), &["rename", &place, "unit-tests"]);
    similar_asserts::assert_eq!(
        actual: (text(&output.stdout), text(&output.stderr), output.status.code()),
        expected: ("", format!("Renamed test to unit-tests in {absolute}\n").as_str(), Some(0))
    );
    similar_asserts::assert_eq!(
        actual: (here.read(path).as_str(), elsewhere.read(path).as_str()),
        expected: (shared.workflow, shared.renamed_workflow)
    );
}

#[test]
fn a_place_without_a_name_to_rename_exits_with_2_and_leaves_the_file() {
    let [_, shared] = shared_renames();
    let path = shared.text("path");
    let tree = ScratchTree::git_repository_in_target_directory("rename-nothing");
    tree.write(path, shared.workflow);
    let answer = |place: &str| {
        let output = run_in(tree.root(), &["rename", place, "unit-tests"]);
        (text(&output.stderr).to_owned(), output.status.code())
    };
    let nothing_at = |line: u32| {
        formatdoc! {r#"
            nothing to rename in {path}, line {line}, column 1
            Hint: give the line and column of an environment variable or a job ID
        "#}
    };
    similar_asserts::assert_eq!(
        actual: [
            answer(&format!("{path}:1:1")),
            answer(&format!("{path}:99:1")),
            answer(path),
            answer(".github:1:1"),
        ],
        expected: [
            (nothing_at(1), Some(2)),
            (nothing_at(99), Some(2)),
            (
                formatdoc! {r#"
                    "{path}" must include a file, line and column
                    Hint: write it as .github/workflows/ci.yml:7:5
                "#},
                Some(2)
            ),
            (".github is a directory\n".to_owned(), Some(2)),
        ]
    );
    let missing = answer("missing.yml:1:1");
    assert!(missing.0.contains("missing.yml"), "{missing:?}");
    similar_asserts::assert_eq!(actual: missing.1, expected: Some(2));
    similar_asserts::assert_eq!(actual: tree.read(path), expected: shared.workflow);
}
