use actionlint::CheckError;
use actionlint::CheckSettings;
use actionlint::host::GitError;
use actionlint::host::GitIgnoreFileMatches;
use actionlint::host::GitListedFile;
use actionlint::host::GitRecordedMode;
use actionlint::host::GitRepository;
use actionlint::host::GitWorkingTreeListing;
use actionlint::memory::InMemoryFileSystem;
use actionlint::memory::NoGitRepository;
use actionlint_lsp::EditorProjectReader;
use actionlint_lsp::JsonRpcMessage;
use actionlint_lsp::ProjectReadRequest;
use actionlint_lsp::RenameSnapshot;
use actionlint_lsp::answer_rename;
use actionlint_lsp::read_project_with_open_documents;
use actionlint_semantic::Project;
use indoc::indoc;
use serde_json::Value;
use serde_json::json;
use std::path::Path;

use crate::Editor;
use crate::WORKSPACE_URI;
use crate::disk;
use crate::offset_of;
use crate::position_at;
use crate::uri_of;

const CALLED: &str = ".github/workflows/called.yml";
const CALLER: &str = ".github/workflows/caller.yml";
const NEW_CALLER: &str = ".github/workflows/new-caller.yml";
const CONTENT_MODIFIED: i64 = -32801;
const REQUEST_CANCELLED: i64 = -32800;

const CALLED_TEXT: &str = indoc! {r#"
    on:
      workflow_call:
        inputs:
          target:
            type: string
    jobs:
      run:
        runs-on: ubuntu-latest
        steps:
          - run: echo "${{ inputs.target }}"
"#};

const CALLER_TEXT: &str = indoc! {r#"
    on: push
    jobs:
      call:
        uses: ./.github/workflows/called.yml
        with:
          target: hello
"#};

struct WorkspaceOnDisk<Git> {
    files: InMemoryFileSystem,
    git: Git,
}

impl<Git: GitRepository> EditorProjectReader for WorkspaceOnDisk<Git> {
    fn read_project(
        &self,
        request: &ProjectReadRequest<'_>,
    ) -> Result<Option<Project>, CheckError> {
        read_project_with_open_documents(&self.files, &self.git, &CheckSettings::default(), request)
    }
}

fn workspace_on_disk(files: &[(&str, &str)]) -> WorkspaceOnDisk<NoGitRepository> {
    WorkspaceOnDisk {
        files: disk(files).with_file("/workspace/.git/HEAD", ""),
        git: NoGitRepository,
    }
}

struct GitListing(Vec<&'static str>);

impl GitRepository for GitListing {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::Listed(
            self.0
                .iter()
                .map(|path| GitListedFile {
                    path: (*path).to_owned(),
                    recorded_mode: GitRecordedMode::Untracked,
                })
                .collect(),
        ))
    }

    fn git_ignored_paths(
        &self,
        _directory: &Path,
        _paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::GitUnavailable)
    }
}

fn request_rename_of_input(editor: &mut Editor, id: i64) {
    let request = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "textDocument/rename",
        "params": {
            "textDocument": { "uri": uri_of(CALLED) },
            "position": position_at(CALLED_TEXT, offset_of(CALLED_TEXT, "target:") + 1),
            "newName": "destination"
        }
    });
    editor
        .session
        .handle_client_message(JsonRpcMessage::from_json_text(&request.to_string()).unwrap())
        .unwrap();
}

fn cancel(editor: &mut Editor, id: i64) {
    editor.notify_without_renames("$/cancelRequest", json!({ "id": id }));
}

fn complete(editor: &mut Editor, snapshot: RenameSnapshot, reader: &dyn EditorProjectReader) {
    editor
        .session
        .complete_rename(answer_rename(snapshot, reader))
        .unwrap();
}

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    EditedFiles(Vec<String>),
    Error(i64),
}

fn edited(paths: &[&str]) -> Answer {
    Answer::EditedFiles(paths.iter().map(|path| uri_of(path)).collect())
}

fn answers(editor: &mut Editor) -> Vec<(i64, Answer)> {
    editor
        .take_outgoing()
        .into_iter()
        .filter(|message| message.get("method").is_none())
        .filter_map(|message| {
            let answer = match message["error"]["code"].as_i64() {
                Some(code) => Answer::Error(code),
                None => Answer::EditedFiles(
                    message["result"]["changes"]
                        .as_object()?
                        .keys()
                        .cloned()
                        .collect(),
                ),
            };
            Some((message["id"].as_i64()?, answer))
        })
        .collect()
}

fn answer_after(
    mut editor: Editor,
    reader: &dyn EditorProjectReader,
    change_the_workspace: impl FnOnce(&mut Editor),
) -> Vec<(i64, Answer)> {
    editor.open(CALLED, 1, CALLED_TEXT);
    request_rename_of_input(&mut editor, 7);
    let started = editor.session.take_renames_to_start();
    change_the_workspace(&mut editor);
    editor.take_outgoing();
    for snapshot in started {
        complete(&mut editor, snapshot, reader);
    }
    answers(&mut editor)
}

fn changed_on_disk(editor: &mut Editor, path: &str, kind: i64) {
    editor.notify_without_renames(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": [{ "uri": uri_of(path), "type": kind }] }),
    );
}

const CREATED: i64 = 1;
const CHANGED: i64 = 2;
const DELETED: i64 = 3;

fn two_workspace_folders() -> Editor {
    let mut editor = Editor::before_initialize();
    editor.initialize(json!({
        "processId": null,
        "workspaceFolders": [
            { "uri": WORKSPACE_URI, "name": "workspace" },
            { "uri": "file:///other", "name": "other" }
        ],
        "capabilities": {}
    }));
    editor
}

fn open_at(editor: &mut Editor, uri: &str, text: &str) {
    editor.notify_without_renames(
        "textDocument/didOpen",
        json!({ "textDocument": { "uri": uri, "languageId": "yaml", "version": 1, "text": text } }),
    );
}

fn replace_at(editor: &mut Editor, uri: &str, version: i64, text: &str) {
    editor.notify_without_renames(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": version },
            "contentChanges": [{ "text": text }]
        }),
    );
}

#[test]
fn a_change_outside_the_renamed_project_keeps_the_answer() {
    let on_disk = [
        (CALLED, CALLED_TEXT),
        (CALLER, CALLER_TEXT),
        ("README.md", "Read me\n"),
    ];
    let reader = workspace_on_disk(&on_disk);
    let elsewhere = "file:///other/.github/workflows/ci.yml";
    let in_another_folder = answer_after(two_workspace_folders(), &reader, |editor| {
        open_at(editor, elsewhere, CALLER_TEXT);
        replace_at(editor, elsewhere, 2, "on: push\n");
    });
    let mut with_a_rootless_document = Editor::in_workspace();
    open_at(&mut with_a_rootless_document, elsewhere, CALLER_TEXT);
    let without_a_folder = answer_after(with_a_rootless_document, &reader, |editor| {
        replace_at(editor, elsewhere, 2, "on: push\n");
        editor.notify_without_renames(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": elsewhere } }),
        );
    });
    let another_file_of_the_project = answer_after(Editor::in_workspace(), &reader, |editor| {
        editor.open("README.md", 1, "Read me\n");
        editor.replace_text("README.md", 2, "Read me again\n");
        editor.close("README.md");
        changed_on_disk(editor, "docs/action.yml", CHANGED);
    });
    let expected = || vec![(7, edited(&[CALLED, CALLER]))];
    similar_asserts::assert_eq!(
        actual: [in_another_folder, without_a_folder, another_file_of_the_project],
        expected: [expected(), expected(), expected()]
    );
}

#[test]
fn a_change_of_the_renamed_project_reports_content_modified() {
    let reader = workspace_on_disk(&[(CALLED, CALLED_TEXT), (CALLER, CALLER_TEXT)]);
    let with_an_unsaved_caller = || {
        let mut editor = Editor::in_workspace();
        editor.open(NEW_CALLER, 1, CALLER_TEXT);
        editor
    };
    let answers = [
        answer_after(Editor::in_workspace(), &reader, |editor| {
            editor.replace_text(CALLED, 2, &CALLED_TEXT.replace("target", "place"));
        }),
        answer_after(Editor::in_workspace(), &reader, |editor| {
            editor.open(CALLER, 1, CALLER_TEXT);
        }),
        answer_after(Editor::in_workspace(), &reader, |editor| {
            editor.open(NEW_CALLER, 1, CALLER_TEXT);
        }),
        answer_after(with_an_unsaved_caller(), &reader, |editor| {
            editor.close(NEW_CALLER);
        }),
        answer_after(Editor::in_workspace(), &reader, |editor| {
            changed_on_disk(editor, CALLER, CHANGED);
        }),
        answer_after(Editor::in_workspace(), &reader, |editor| {
            changed_on_disk(editor, NEW_CALLER, CREATED);
        }),
        answer_after(Editor::in_workspace(), &reader, |editor| {
            changed_on_disk(editor, CALLER, DELETED);
        }),
        answer_after(Editor::in_workspace(), &reader, |editor| {
            changed_on_disk(editor, ".github/actionlint.toml", CREATED);
        }),
    ];
    similar_asserts::assert_eq!(
        actual: answers,
        expected: [(); 8].map(|()| vec![(7, Answer::Error(CONTENT_MODIFIED))])
    );
}

#[test]
fn a_git_listing_decides_which_opened_files_are_new() {
    let reader = WorkspaceOnDisk {
        files: disk(&[
            (CALLED, CALLED_TEXT),
            (CALLER, CALLER_TEXT),
            ("README.md", "Read me\n"),
        ])
        .with_file("/workspace/.git/HEAD", ""),
        git: GitListing(vec![CALLED, CALLER, "README.md"]),
    };
    let listed = answer_after(Editor::in_workspace(), &reader, |editor| {
        editor.open("README.md", 1, "Read me\n");
    });
    let unlisted = answer_after(Editor::in_workspace(), &reader, |editor| {
        editor.open(NEW_CALLER, 1, CALLER_TEXT);
    });
    let deleted = answer_after(Editor::in_workspace(), &reader, |editor| {
        changed_on_disk(editor, "docs/action.yml", DELETED);
    });
    similar_asserts::assert_eq!(
        actual: [listed, unlisted, deleted],
        expected: [
            vec![(7, edited(&[CALLED, CALLER]))],
            vec![(7, Answer::Error(CONTENT_MODIFIED))],
            vec![(7, Answer::Error(CONTENT_MODIFIED))],
        ]
    );
}

#[test]
fn a_third_rename_waits_for_a_place_and_keeps_its_answer() {
    let reader = workspace_on_disk(&[(CALLED, CALLED_TEXT)]);
    let mut editor = Editor::in_workspace();
    editor.open(CALLED, 1, CALLED_TEXT);
    for id in [11, 12, 13] {
        request_rename_of_input(&mut editor, id);
    }
    let mut started = editor.session.take_renames_to_start().into_iter();
    let started_at_once = started.len();
    let started_beyond_the_limit = editor.session.take_renames_to_start().len();
    complete(&mut editor, started.next().unwrap(), &reader);
    for snapshot in started.chain(editor.session.take_renames_to_start()) {
        complete(&mut editor, snapshot, &reader);
    }
    similar_asserts::assert_eq!(actual: (started_at_once, started_beyond_the_limit), expected: (2, 0));
    similar_asserts::assert_eq!(
        actual: answers(&mut editor),
        expected: Vec::from([11, 12, 13].map(|id| (id, edited(&[CALLED]))))
    );
}

#[test]
fn a_cancelled_rename_is_answered_once_and_frees_its_place() {
    let reader = workspace_on_disk(&[(CALLED, CALLED_TEXT)]);
    let mut editor = Editor::in_workspace();
    editor.open(CALLED, 1, CALLED_TEXT);
    for id in [21, 22, 23, 24] {
        request_rename_of_input(&mut editor, id);
    }
    let running = editor.session.take_renames_to_start();
    editor.take_outgoing();
    for id in [21, 23, 99] {
        cancel(&mut editor, id);
    }
    let on_cancellation = answers(&mut editor);
    for snapshot in running {
        complete(&mut editor, snapshot, &reader);
    }
    for snapshot in editor.session.take_renames_to_start() {
        complete(&mut editor, snapshot, &reader);
    }
    similar_asserts::assert_eq!(
        actual: [on_cancellation, answers(&mut editor)],
        expected: [
            vec![(21, Answer::Error(REQUEST_CANCELLED)), (23, Answer::Error(REQUEST_CANCELLED))],
            vec![(22, edited(&[CALLED])), (24, edited(&[CALLED]))],
        ]
    );
}

#[test]
fn shutdown_answers_every_waiting_rename_first() {
    let reader = workspace_on_disk(&[(CALLED, CALLED_TEXT)]);
    let mut editor = Editor::in_workspace();
    editor.open(CALLED, 1, CALLED_TEXT);
    request_rename_of_input(&mut editor, 31);
    let running = editor.session.take_renames_to_start();
    request_rename_of_input(&mut editor, 32);
    editor.take_outgoing();
    editor
        .session
        .handle_client_message(
            JsonRpcMessage::from_json_text(r#"{"jsonrpc":"2.0","id":33,"method":"shutdown"}"#)
                .unwrap(),
        )
        .unwrap();
    for snapshot in running {
        complete(&mut editor, snapshot, &reader);
    }
    let sent: Vec<(Value, Value)> = editor
        .take_outgoing()
        .into_iter()
        .map(|message| (message["id"].clone(), message["error"]["code"].clone()))
        .collect();
    similar_asserts::assert_eq!(
        actual: sent,
        expected: vec![
            (json!(31), json!(REQUEST_CANCELLED)),
            (json!(32), json!(REQUEST_CANCELLED)),
            (json!(33), Value::Null),
        ]
    );
}
