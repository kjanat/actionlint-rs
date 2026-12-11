use std::path::PathBuf;

use actionlint::InMemoryRemoteRepositoryFiles;
use actionlint_host_interfaces::{
    CommitId, CommittedFileLocation, RemoteCommit, RemoteRepository, RemoteRepositoryHost,
    RemoteRevision,
};
use actionlint_language_server::{RemoteDocumentFilesInDirectory, file_uri_of_path};
use indoc::indoc;
use serde_json::{Value, json};

use crate::uses_rewrites::github_with_the_remote_setup_action;
use crate::{Editor, WORKSPACE_URI, byte_offset_at, offset_of, position_at, uri_of};

const WORKFLOW: &str = ".github/workflows/ci.yml";
const CALLED_WORKFLOW: &str = ".github/workflows/build.yml";
const SETUP_ACTION: &str = "actions/setup/action.yml";
const CONTAINER_ACTION: &str = "actions/container/Dockerfile";

const WORKFLOW_TEXT: &str = include_str!("navigation/ci.yml");
const CALLED_WORKFLOW_TEXT: &str = include_str!("navigation/build.yml");
const SETUP_ACTION_TEXT: &str = include_str!("navigation/action.yml");
const CONTAINER_ACTION_TEXT: &str = include_str!("navigation/Dockerfile");

const FILES: [(&str, &str); 4] = [
    (WORKFLOW, WORKFLOW_TEXT),
    (CALLED_WORKFLOW, CALLED_WORKFLOW_TEXT),
    (SETUP_ACTION, SETUP_ACTION_TEXT),
    (CONTAINER_ACTION, CONTAINER_ACTION_TEXT),
];

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct LocatedText {
    path: String,
    line: usize,
    text: String,
}

fn analysed_editor() -> Editor {
    let mut editor = Editor::in_workspace();
    for (path, text) in FILES {
        editor.open(path, 1, text);
    }
    editor.analyze();
    editor
}

fn text_of(path: &str) -> &'static str {
    FILES
        .iter()
        .find(|(file, _)| *file == path)
        .map_or("", |(_, text)| text)
}

fn located(location: &Value) -> LocatedText {
    let path = location["uri"]
        .as_str()
        .and_then(|uri| uri.strip_prefix(&format!("{WORKSPACE_URI}/")))
        .unwrap_or_default()
        .to_owned();
    let text = text_of(&path);
    let start = byte_offset_at(text, &location["range"]["start"]);
    let end = byte_offset_at(text, &location["range"]["end"]);
    let line = text[..start].matches('\n').count() + 1;
    LocatedText {
        path,
        line,
        text: text[start..end].to_owned(),
    }
}

fn cursor_after(path: &str, before: &str) -> Value {
    let text = text_of(path);
    json!({
        "textDocument": { "uri": uri_of(path) },
        "position": position_at(text, offset_of(text, before) + before.len())
    })
}

fn definitions(editor: &mut Editor, path: &str, before: &str) -> Vec<LocatedText> {
    let mut located: Vec<LocatedText> = editor
        .request("textDocument/definition", cursor_after(path, before))["result"]
        .as_array()
        .into_iter()
        .flatten()
        .map(located)
        .collect();
    located.sort();
    located
}

fn found(path: &str, line: usize, text: &str) -> Vec<LocatedText> {
    vec![LocatedText {
        path: path.to_owned(),
        line,
        text: text.to_owned(),
    }]
}

#[test]
fn a_definition_request_on_a_reference_finds_its_declaration() {
    let mut editor = analysed_editor();
    let cases: [(&str, &str, Vec<LocatedText>); 29] = [
        (WORKFLOW, "      - uses: ", found(SETUP_ACTION, 1, "")),
        (
            WORKFLOW,
            "    uses: ",
            found(CALLED_WORKFLOW, 2, "workflow_call"),
        ),
        (
            WORKFLOW,
            "        with:\n          ",
            found(SETUP_ACTION, 4, "version"),
        ),
        (
            WORKFLOW,
            "    with:\n      t",
            found(CALLED_WORKFLOW, 4, "target"),
        ),
        (
            WORKFLOW,
            "    secrets:\n      ",
            found(CALLED_WORKFLOW, 7, "token"),
        ),
        (WORKFLOW, "needs: [", found(WORKFLOW, 11, "build")),
        (WORKFLOW, "needs: [build, ", found(WORKFLOW, 29, "call")),
        (WORKFLOW, "${{ needs.", found(WORKFLOW, 11, "build")),
        (
            WORKFLOW,
            "needs.build.outputs.",
            found(WORKFLOW, 19, "artifact"),
        ),
        (
            WORKFLOW,
            "needs.call.outputs.",
            found(CALLED_WORKFLOW, 10, "result"),
        ),
        (WORKFLOW, "steps.", found(WORKFLOW, 21, "pack")),
        (WORKFLOW, "steps.pack.outputs.", found(WORKFLOW, 22, "file")),
        (
            WORKFLOW,
            "steps.plain.outputs.",
            found(WORKFLOW, 23, "plain"),
        ),
        (WORKFLOW, "matrix.", found(WORKFLOW, 15, "os")),
        (
            WORKFLOW,
            "matrix.os }}-${{ matrix.",
            found(WORKFLOW, 17, "flavour"),
        ),
        (WORKFLOW, "inputs.", found(WORKFLOW, 5, "level")),
        (WORKFLOW, "}} $", found(WORKFLOW, 9, "GREETING")),
        (WORKFLOW, "env.", found(WORKFLOW, 9, "GREETING")),
        (WORKFLOW, "    needs: b", found(WORKFLOW, 11, "build")),
        (
            WORKFLOW,
            "steps.multi.outputs.",
            found(WORKFLOW, 53, "notes"),
        ),
        (
            WORKFLOW,
            "steps.split.outputs.",
            found(WORKFLOW, 55, "\"$GITHUB_OUTPUT\""),
        ),
        (WORKFLOW, "if: needs.", found(WORKFLOW, 11, "build")),
        (WORKFLOW, "steps['", found(WORKFLOW, 45, "first")),
        (
            WORKFLOW,
            "      - uses: $/actions/c",
            found(CONTAINER_ACTION, 1, ""),
        ),
        (
            CALLED_WORKFLOW,
            "jobs.",
            found(CALLED_WORKFLOW, 14, "compile"),
        ),
        (
            CALLED_WORKFLOW,
            "jobs.compile.outputs.",
            found(CALLED_WORKFLOW, 17, "binary"),
        ),
        (
            CALLED_WORKFLOW,
            "secrets.",
            found(CALLED_WORKFLOW, 7, "token"),
        ),
        (SETUP_ACTION, "inputs.", found(SETUP_ACTION, 4, "version")),
        (SETUP_ACTION, "steps.", found(SETUP_ACTION, 9, "probe")),
    ];
    let actual: Vec<(&str, &str, Vec<LocatedText>)> = cases
        .iter()
        .map(|(path, before, _)| (*path, *before, definitions(&mut editor, path, before)))
        .collect();
    let expected: Vec<(&str, &str, Vec<LocatedText>)> = cases
        .iter()
        .map(|(path, before, declarations)| (*path, *before, declarations.clone()))
        .collect();
    similar_asserts::assert_eq!(actual: actual, expected: expected);
    similar_asserts::assert_eq!(
        actual: definitions(&mut editor, CALLED_WORKFLOW, "${{ inputs."),
        expected: found(CALLED_WORKFLOW, 4, "target")
    );
}

#[test]
fn a_definition_request_on_a_resolved_remote_action_finds_no_location_without_remote_document_files()
 {
    let mut editor = Editor::in_workspace();
    editor.remote_files =
        Box::new(|_policy, _directory| Box::new(github_with_the_remote_setup_action()));
    let workflow = WORKFLOW_TEXT.replace("$/actions/setup", "octo/setup@v1");
    editor.open(WORKFLOW, 1, &workflow);
    editor.analyze();
    let text = workflow.as_str();
    let on_the_reference = position_at(text, offset_of(text, "octo/setup"));
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, on_the_reference.clone())["contents"]["value"]
            .as_str()
            .and_then(|value| value.lines().next())
            .map(str::to_owned),
        expected: Some("Remote setup".to_owned())
    );
    similar_asserts::assert_eq!(
        actual: editor.request(
            "textDocument/definition",
            json!({
                "textDocument": { "uri": uri_of(WORKFLOW) },
                "position": on_the_reference
            })
        )["result"]
            .clone(),
        expected: Value::Null
    );
}

#[test]
fn a_references_request_on_a_job_finds_the_needs_entries_and_the_expressions_that_name_it() {
    let mut editor = analysed_editor();
    let references = |editor: &mut Editor, include_declaration: bool| {
        let mut parameters = cursor_after(WORKFLOW, "jobs:\n  ");
        parameters["context"] = json!({ "includeDeclaration": include_declaration });
        let mut located: Vec<LocatedText> =
            editor.request("textDocument/references", parameters)["result"]
                .as_array()
                .into_iter()
                .flatten()
                .map(located)
                .collect();
        located.sort();
        located
    };
    similar_asserts::assert_eq!(
        actual: references(&mut editor, true),
        expected: [
            found(WORKFLOW, 11, "build").remove(0),
            found(WORKFLOW, 36, "build").remove(0),
            found(WORKFLOW, 39, "build").remove(0),
            found(WORKFLOW, 41, "build").remove(0),
            found(WORKFLOW, 42, "build").remove(0),
        ]
    );
    similar_asserts::assert_eq!(
        actual: references(&mut editor, false),
        expected: [
            found(WORKFLOW, 36, "build").remove(0),
            found(WORKFLOW, 39, "build").remove(0),
            found(WORKFLOW, 41, "build").remove(0),
            found(WORKFLOW, 42, "build").remove(0),
        ]
    );
}

#[test]
fn a_highlight_request_marks_the_declaration_as_written_and_each_reference_as_read() {
    let mut editor = analysed_editor();
    let highlights: Vec<(usize, String, u64)> = editor.request(
        "textDocument/documentHighlight",
        cursor_after(WORKFLOW, "steps.plain.outputs."),
    )["result"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|highlight| {
            let LocatedText { line, text, .. } = located(&json!({
                "uri": uri_of(WORKFLOW),
                "range": highlight["range"]
            }));
            (line, text, highlight["kind"].as_u64().unwrap_or_default())
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: highlights,
        expected: [
            (23, "plain".to_owned(), 3),
            (28, "missing".to_owned(), 2),
            (28, "plain".to_owned(), 2),
        ]
    );
}

#[test]
fn a_line_inserted_above_moves_the_declaration_and_an_edit_of_the_reference_withholds_it() {
    let mut editor = analysed_editor();
    let moved = format!("# top\n{WORKFLOW_TEXT}");
    editor.replace_text(WORKFLOW, 2, &moved);
    let definition_after = |editor: &mut Editor, text: &str, before: &str| {
        editor.request(
            "textDocument/definition",
            json!({
                "textDocument": { "uri": uri_of(WORKFLOW) },
                "position": position_at(text, offset_of(text, before) + before.len())
            }),
        )["result"]
            .clone()
    };
    let declaration = definition_after(&mut editor, &moved, "needs: [");
    similar_asserts::assert_eq!(
        actual: declaration[0]["range"]["start"]["line"].clone(),
        expected: json!(11)
    );
    let edited = moved.replace("needs: [build", "needs: [built");
    editor.replace_text(WORKFLOW, 3, &edited);
    similar_asserts::assert_eq!(
        actual: definition_after(&mut editor, &edited, "needs: ["),
        expected: Value::Null
    );
}

const REMOTE_SETUP_MANIFEST: &str = indoc! {r#"
    name: Remote setup
    description: Sets up remotely.
    inputs:
      version:
        description: The version.
    runs:
      using: node24
      main: index.js
"#};

const WORKFLOW_CALLING_THE_REMOTE_SETUP_ACTION: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - uses: octo/setup@v1
            with:
              version: '2'
"#};

fn github_with_a_remote_manifest_with_an_input() -> InMemoryRemoteRepositoryFiles {
    let repository = RemoteRepository {
        host: RemoteRepositoryHost::GitHubDotCom,
        owner: "octo".to_owned(),
        name: "setup".to_owned(),
    };
    let commit = CommitId::parse("cccccccccccccccccccccccccccccccccccccccc").unwrap();
    InMemoryRemoteRepositoryFiles::new()
        .with_revision(
            &RemoteRevision {
                repository: repository.clone(),
                git_ref: "v1".to_owned(),
            },
            commit.clone(),
        )
        .with_file_at_commit(
            &CommittedFileLocation {
                commit: RemoteCommit { repository, commit },
                path: "action.yml".to_owned(),
            },
            REMOTE_SETUP_MANIFEST,
        )
}

#[test]
fn a_definition_request_on_a_remote_action_leads_into_the_manifest_written_below_the_cache() {
    let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("navigation-remote-documents");
    std::fs::remove_dir_all(&directory).ok();
    let manifest_file = directory.join("github.com/octo/setup/v1/action.yml");
    let mut editor = Editor::in_workspace();
    editor.remote_files =
        Box::new(|_policy, _directory| Box::new(github_with_a_remote_manifest_with_an_input()));
    editor.remote_document_files = Box::new(RemoteDocumentFilesInDirectory::new(directory.clone()));
    let text = WORKFLOW_CALLING_THE_REMOTE_SETUP_ACTION;
    editor.open(WORKFLOW, 1, text);
    editor.analyze();
    let definition_at = |editor: &mut Editor, needle: &str| {
        editor.request(
            "textDocument/definition",
            json!({
                "textDocument": { "uri": uri_of(WORKFLOW) },
                "position": position_at(text, offset_of(text, needle))
            }),
        )["result"]
            .clone()
    };
    let manifest_uri = file_uri_of_path(&manifest_file)
        .unwrap()
        .as_str()
        .to_owned();
    let version_start = offset_of(REMOTE_SETUP_MANIFEST, "version");
    similar_asserts::assert_eq!(
        actual: [
            definition_at(&mut editor, "octo/setup"),
            definition_at(&mut editor, "version"),
        ],
        expected: [
            json!([{
                "uri": manifest_uri,
                "range": { "start": position_at(REMOTE_SETUP_MANIFEST, 0), "end": position_at(REMOTE_SETUP_MANIFEST, 0) }
            }]),
            json!([{
                "uri": manifest_uri,
                "range": {
                    "start": position_at(REMOTE_SETUP_MANIFEST, version_start),
                    "end": position_at(REMOTE_SETUP_MANIFEST, version_start + "version".len())
                }
            }]),
        ]
    );
    similar_asserts::assert_eq!(
        actual: std::fs::read_to_string(&manifest_file).ok(),
        expected: Some(REMOTE_SETUP_MANIFEST.to_owned())
    );
    let written_at = std::fs::metadata(&manifest_file)
        .and_then(|metadata| metadata.modified())
        .ok();
    editor.replace_text(WORKFLOW, 2, text);
    editor.analyze();
    similar_asserts::assert_eq!(
        actual: std::fs::metadata(&manifest_file).and_then(|metadata| metadata.modified()).ok(),
        expected: written_at
    );
    std::fs::write(&manifest_file, "changed").unwrap();
    editor.replace_text(WORKFLOW, 3, text);
    editor.analyze();
    similar_asserts::assert_eq!(
        actual: std::fs::read_to_string(&manifest_file).ok(),
        expected: Some(REMOTE_SETUP_MANIFEST.to_owned())
    );
    std::fs::remove_dir_all(&directory).ok();
}
