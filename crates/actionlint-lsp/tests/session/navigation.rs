use std::cell::RefCell;
use std::path::Path;
use std::path::PathBuf;
use std::rc::Rc;

use actionlint::host::CommitId;
use actionlint::host::CommittedFileLocation;
use actionlint::host::RemoteCommit;
use actionlint::memory::InMemoryRemoteRepositoryFiles;
use actionlint_lsp::RemoteDocumentFiles;
use actionlint_semantic::RemoteRepository;
use actionlint_semantic::RemoteRepositoryHost;
use actionlint_semantic::RemoteRevision;
use indoc::indoc;
use serde_json::Value;
use serde_json::json;

use crate::Editor;
use crate::WORKSPACE_URI;
use crate::byte_offset_at;
use crate::disk;
use crate::offset_of;
use crate::position_at;
use crate::uri_of;
use crate::uses_rewrites::github_with_remote_setup_action;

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
    line: String,
    text: String,
}

fn editor_after_analysis() -> Editor {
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

fn locate(location: &Value) -> LocatedText {
    let path = location["uri"]
        .as_str()
        .and_then(|uri| uri.strip_prefix(&format!("{WORKSPACE_URI}/")))
        .unwrap_or_default()
        .to_owned();
    let text = text_of(&path);
    let start = byte_offset_at(text, &location["range"]["start"]);
    let end = byte_offset_at(text, &location["range"]["end"]);
    let line_start = text[..start]
        .rfind('\n')
        .map_or(0, |line_break| line_break + 1);
    let line_end = text[start..]
        .find('\n')
        .map_or(text.len(), |line_break| start + line_break);
    LocatedText {
        path,
        line: text[line_start..line_end].trim().to_owned(),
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
        .map(locate)
        .collect();
    located.sort();
    located
}

fn one_location(path: &str, line: &str, text: &str) -> Vec<LocatedText> {
    vec![LocatedText {
        path: path.to_owned(),
        line: line.to_owned(),
        text: text.to_owned(),
    }]
}

#[test]
fn a_definition_request_on_a_reference_finds_its_declaration() {
    let mut editor = editor_after_analysis();
    let cases: [(&str, &str, Vec<LocatedText>); 31] = [
        (
            WORKFLOW,
            "      - uses: ",
            one_location(SETUP_ACTION, "name: Setup", ""),
        ),
        (
            WORKFLOW,
            "    uses: ",
            one_location(CALLED_WORKFLOW, "workflow_call:", "workflow_call"),
        ),
        (
            WORKFLOW,
            "        with:\n          ",
            one_location(SETUP_ACTION, "version:", "version"),
        ),
        (
            WORKFLOW,
            "    with:\n      t",
            one_location(CALLED_WORKFLOW, "target:", "target"),
        ),
        (
            WORKFLOW,
            "    secrets:\n      ",
            one_location(CALLED_WORKFLOW, "token:", "token"),
        ),
        (
            WORKFLOW,
            "needs: [",
            one_location(WORKFLOW, "build:", "build"),
        ),
        (
            WORKFLOW,
            "needs: [build, ",
            one_location(WORKFLOW, "call:", "call"),
        ),
        (
            WORKFLOW,
            "${{ needs.",
            one_location(WORKFLOW, "build:", "build"),
        ),
        (
            WORKFLOW,
            "needs.build.outputs.",
            one_location(
                WORKFLOW,
                "artifact: ${{ steps.pack.outputs.file }}",
                "artifact",
            ),
        ),
        (
            WORKFLOW,
            "needs.call.outputs.",
            one_location(CALLED_WORKFLOW, "result:", "result"),
        ),
        (
            WORKFLOW,
            "steps.",
            one_location(WORKFLOW, "- id: pack", "pack"),
        ),
        (
            WORKFLOW,
            "steps.pack.outputs.",
            one_location(
                WORKFLOW,
                r#"run: echo "file=dist.tar" >> "$GITHUB_OUTPUT""#,
                "file",
            ),
        ),
        (
            WORKFLOW,
            "steps.plain.outputs.",
            one_location(WORKFLOW, "- id: plain", "plain"),
        ),
        (
            WORKFLOW,
            "matrix.",
            one_location(WORKFLOW, "os: [linux]", "os"),
        ),
        (
            WORKFLOW,
            "matrix.os }}-${{ matrix.",
            one_location(WORKFLOW, "- flavour: slim", "flavour"),
        ),
        (
            WORKFLOW,
            "inputs.",
            one_location(WORKFLOW, "level:", "level"),
        ),
        (
            WORKFLOW,
            "    needs: b",
            one_location(WORKFLOW, "build:", "build"),
        ),
        (
            WORKFLOW,
            "steps.multi.outputs.",
            one_location(WORKFLOW, "- id: multi", "multi"),
        ),
        (
            WORKFLOW,
            "steps.split.outputs.",
            one_location(
                WORKFLOW,
                r#"run: echo "cou""nt=3" >> "$GITHUB_OUTPUT""#,
                "\"$GITHUB_OUTPUT\"",
            ),
        ),
        (
            WORKFLOW,
            "if: needs.",
            one_location(WORKFLOW, "build:", "build"),
        ),
        (
            WORKFLOW,
            "steps.beside.outputs.",
            one_location(
                WORKFLOW,
                r#"echo "name=a-long-literal-value-written-for-the-output" >> "$GITHUB_OUTPUT""#,
                "name",
            ),
        ),
        (
            WORKFLOW,
            "steps.delimited.outputs.",
            one_location(
                WORKFLOW,
                r#"run: echo 'result=a<<b' >> "$GITHUB_OUTPUT""#,
                "result",
            ),
        ),
        (
            WORKFLOW,
            "steps.streamed.outputs.",
            one_location(
                WORKFLOW,
                r#"echo "answer=real" >> "$GITHUB_OUTPUT""#,
                "answer",
            ),
        ),
        (
            WORKFLOW,
            "steps.rewritten.outputs.",
            one_location(
                WORKFLOW,
                r#"echo "answer=new" > "$GITHUB_OUTPUT""#,
                "answer",
            ),
        ),
        (
            WORKFLOW,
            "steps['",
            one_location(WORKFLOW, "- id: first", "first"),
        ),
        (
            WORKFLOW,
            "      - uses: $/actions/c",
            one_location(CONTAINER_ACTION, "FROM alpine:3", ""),
        ),
        (
            CALLED_WORKFLOW,
            "jobs.",
            one_location(CALLED_WORKFLOW, "compile:", "compile"),
        ),
        (
            CALLED_WORKFLOW,
            "jobs.compile.outputs.",
            one_location(CALLED_WORKFLOW, "binary: app", "binary"),
        ),
        (
            CALLED_WORKFLOW,
            "secrets.",
            one_location(CALLED_WORKFLOW, "token:", "token"),
        ),
        (
            SETUP_ACTION,
            "inputs.",
            one_location(SETUP_ACTION, "version:", "version"),
        ),
        (
            SETUP_ACTION,
            "steps.",
            one_location(SETUP_ACTION, "- id: probe", "probe"),
        ),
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
        expected: one_location(CALLED_WORKFLOW, "target:", "target")
    );
}

#[test]
fn a_definition_request_on_a_resolved_remote_action_finds_no_location_without_remote_document_files()
 {
    let mut editor = Editor::in_workspace();
    editor.remote_files =
        Box::new(|_policy, _directory| Box::new(github_with_remote_setup_action()));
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
fn job_references_find_needs_entries_and_expressions_that_name_it() {
    let mut editor = editor_after_analysis();
    let references = |editor: &mut Editor, include_declaration: bool| {
        let mut parameters = cursor_after(WORKFLOW, "jobs:\n  ");
        parameters["context"] = json!({ "includeDeclaration": include_declaration });
        let mut located: Vec<LocatedText> =
            editor.request("textDocument/references", parameters)["result"]
                .as_array()
                .into_iter()
                .flatten()
                .map(locate)
                .collect();
        located.sort();
        located
    };
    similar_asserts::assert_eq!(
        actual: references(&mut editor, true),
        expected: [
            one_location(WORKFLOW, r#"- run: echo "${{ needs.build.outputs.artifact }} ${{ needs.call.outputs.result }}""#, "build").remove(0),
            one_location(WORKFLOW, "build:", "build").remove(0),
            one_location(WORKFLOW, "if: needs.build.result == 'success'", "build").remove(0),
            one_location(WORKFLOW, "needs: [build, call]", "build").remove(0),
            one_location(WORKFLOW, "needs: build", "build").remove(0),
        ]
    );
    similar_asserts::assert_eq!(
        actual: references(&mut editor, false),
        expected: [
            one_location(WORKFLOW, r#"- run: echo "${{ needs.build.outputs.artifact }} ${{ needs.call.outputs.result }}""#, "build").remove(0),
            one_location(WORKFLOW, "if: needs.build.result == 'success'", "build").remove(0),
            one_location(WORKFLOW, "needs: [build, call]", "build").remove(0),
            one_location(WORKFLOW, "needs: build", "build").remove(0),
        ]
    );
}

#[test]
fn highlight_marks_declaration_write_and_references_read() {
    let mut editor = editor_after_analysis();
    let mut highlights: Vec<(String, String, u64)> = editor.request(
        "textDocument/documentHighlight",
        cursor_after(WORKFLOW, "steps.plain.outputs."),
    )["result"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|highlight| {
            let LocatedText { line, text, .. } = locate(&json!({
                "uri": uri_of(WORKFLOW),
                "range": highlight["range"]
            }));
            (line, text, highlight["kind"].as_u64().unwrap_or_default())
        })
        .collect();
    highlights.sort();
    similar_asserts::assert_eq!(
        actual: highlights,
        expected: [
            ("- id: plain".to_owned(), "plain".to_owned(), 3),
            (r#"- run: echo "${{ steps.plain.outputs.missing }} $GREETING ${{ env.GREETING }}""#.to_owned(), "missing".to_owned(), 2),
            (r#"- run: echo "${{ steps.plain.outputs.missing }} $GREETING ${{ env.GREETING }}""#.to_owned(), "plain".to_owned(), 2),
        ]
    );
}

#[test]
fn line_insertion_above_moves_declaration_and_reference_edit_withholds_it() {
    let mut editor = editor_after_analysis();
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

const REMOTE_SETUP_MANIFEST: &str = include_str!("navigation/remote-setup-action.yml");

const WORKFLOW_THAT_CALLS_REMOTE_SETUP_ACTION: &str =
    include_str!("navigation/workflow-calling-the-remote-setup-action.yml");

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

#[derive(Debug, Clone, PartialEq, Eq)]
struct RequestedFileOfARemoteDocument {
    cache_directory: Option<PathBuf>,
    name: String,
    text: String,
}

/// Places every document at `manifest.yml` of the cache directory and records what the server
/// asked for.
#[derive(Default)]
struct RecordedRemoteDocumentFiles {
    requested: Rc<RefCell<Vec<RequestedFileOfARemoteDocument>>>,
}

impl RemoteDocumentFiles for RecordedRemoteDocumentFiles {
    fn file_of(&self, cache_directory: Option<&Path>, name: &str, text: &str) -> Option<PathBuf> {
        let request = RequestedFileOfARemoteDocument {
            cache_directory: cache_directory.map(Path::to_path_buf),
            name: name.to_owned(),
            text: text.to_owned(),
        };
        let mut requested = self.requested.borrow_mut();
        if !requested.contains(&request) {
            requested.push(request);
        }
        Some(cache_directory?.join("manifest.yml"))
    }
}

#[test]
fn definition_on_remote_action_opens_host_manifest_file() {
    let files = RecordedRemoteDocumentFiles::default();
    let requested = Rc::clone(&files.requested);
    let mut editor = Editor::in_workspace();
    editor.remote_files =
        Box::new(|_policy, _directory| Box::new(github_with_a_remote_manifest_with_an_input()));
    editor.remote_document_files = Box::new(files);
    let text = WORKFLOW_THAT_CALLS_REMOTE_SETUP_ACTION;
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
    let manifest_uri = "file:///cache/manifest.yml";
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
    let manifest = RequestedFileOfARemoteDocument {
        cache_directory: Some(PathBuf::from("/cache")),
        name: "github.com/octo/setup/action.yml@v1".to_owned(),
        text: REMOTE_SETUP_MANIFEST.to_owned(),
    };
    similar_asserts::assert_eq!(actual: requested.take(), expected: std::slice::from_ref(&manifest));
    editor.replace_text(WORKFLOW, 2, text);
    editor.analyze();
    similar_asserts::assert_eq!(actual: requested.take(), expected: [manifest]);
}

#[test]
fn definition_on_remote_action_uses_configured_cache_directory() {
    let mut editor = Editor::in_workspace();
    editor.remote_files =
        Box::new(|_policy, _directory| Box::new(github_with_a_remote_manifest_with_an_input()));
    editor.remote_document_files = Box::new(RecordedRemoteDocumentFiles::default());
    editor.disk = disk(&[(
        ".github/actionlint.yaml",
        include_str!("navigation/configuration-with-a-cache-directory.yaml"),
    )]);
    let text = WORKFLOW_THAT_CALLS_REMOTE_SETUP_ACTION;
    editor.open(WORKFLOW, 1, text);
    editor.analyze();
    let definition = editor.request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": uri_of(WORKFLOW) },
            "position": position_at(text, offset_of(text, "octo/setup"))
        }),
    )["result"]
        .clone();
    similar_asserts::assert_eq!(
        actual: definition[0]["uri"].as_str(),
        expected: Some("file:///configured-cache/manifest.yml")
    );
}

#[test]
fn uses_value_edit_withholds_with_key_links() {
    let mut editor = editor_after_analysis();
    let edited = WORKFLOW_TEXT.replace("$/actions/setup", "$/actions/other");
    editor.replace_text(WORKFLOW, 2, &edited);
    let before = "        with:\n          ";
    similar_asserts::assert_eq!(
        actual: editor.request(
            "textDocument/definition",
            json!({
                "textDocument": { "uri": uri_of(WORKFLOW) },
                "position": position_at(&edited, offset_of(&edited, before) + before.len())
            })
        )["result"]
            .clone(),
        expected: Value::Null
    );
}

#[test]
fn edit_of_step_job_or_callee_withholds_links_through_it() {
    let edits = [
        (
            "steps.pack.outputs.file",
            "steps.plain.outputs.file",
            "file }}",
        ),
        (
            "needs.build.outputs.artifact",
            "needs.other.outputs.artifact",
            "artifact }}",
        ),
        (
            "uses: ./.github/workflows/build.yml",
            "uses: ./.github/workflows/other.yml",
            "token: ",
        ),
        (
            "uses: ./.github/workflows/build.yml",
            "uses: ./.github/workflows/other.yml",
            "result }}",
        ),
        ("- id: pack", "- id: other", "file }}"),
        (
            "  build:\n    runs-on",
            "  other:\n    runs-on",
            "artifact }}",
        ),
    ];
    let definitions: Vec<Value> = edits
        .iter()
        .map(|(from, to, reference)| {
            let mut editor = editor_after_analysis();
            let edited = WORKFLOW_TEXT.replace(from, to);
            editor.replace_text(WORKFLOW, 2, &edited);
            editor.request(
                "textDocument/definition",
                json!({
                    "textDocument": { "uri": uri_of(WORKFLOW) },
                    "position": position_at(&edited, offset_of(&edited, reference) + 1)
                }),
            )["result"]
                .clone()
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: definitions,
        expected: [
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null,
        ]
    );
}

#[test]
fn definition_finds_step_output_under_expression_chosen_shell() {
    let path = "actions/pick/action.yml";
    let action = indoc! {r#"
        name: Pick
        description: Pick a shell
        inputs:
          posix: {description: Run under sh}
        outputs:
          file:
            description: The file
            value: ${{ steps.pack.outputs.file }}
        runs:
          using: composite
          steps:
            - id: pack
              shell: ${{ inputs.posix == 'true' && 'sh' || 'bash' }}
              run: echo "file=dist.tar" >> "$GITHUB_OUTPUT"
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(path, 1, action);
    editor.analyze();
    let before = "steps.pack.outputs.";
    let answer = editor.request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": uri_of(path) },
            "position": position_at(action, offset_of(action, before) + before.len())
        }),
    );
    let found: Vec<(&str, &str)> = answer["result"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|location| {
            let start = byte_offset_at(action, &location["range"]["start"]);
            let end = byte_offset_at(action, &location["range"]["end"]);
            (&action[start - 1..start], &action[start..end])
        })
        .collect();
    similar_asserts::assert_eq!(actual: found, expected: [("\"", "file")]);
}

#[test]
fn definition_of_docker_step_output_finds_step_id() {
    let text = indoc! {r#"
        on: push
        jobs:
          build:
            runs-on: ubuntu-latest
            steps:
              - id: image
                uses: docker://alpine:3.20
              - run: echo "${{ steps.image.outputs.digest }}"
    "#};
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, text);
    editor.analyze();
    let before = "outputs.dig";
    let response = editor.request(
        "textDocument/definition",
        json!({
            "textDocument": { "uri": uri_of(WORKFLOW) },
            "position": position_at(text, offset_of(text, before) + before.len())
        }),
    );
    let ranges: Vec<String> = response["result"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|location| {
            let start = byte_offset_at(text, &location["range"]["start"]);
            let end = byte_offset_at(text, &location["range"]["end"]);
            text[start..end].to_owned()
        })
        .collect();
    similar_asserts::assert_eq!(actual: ranges, expected: vec!["image".to_owned()]);
}
