use std::collections::BTreeSet;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use actionlint::host::DirectoryEntry;
use actionlint::host::EntryKindAfterFollowingLinks;
use actionlint::host::FileSystem;
use actionlint::host::FileSystemError;
use actionlint::host::GitError;
use actionlint::host::GitIgnoreFileMatches;
use actionlint::host::GitRepository;
use actionlint::host::GitWorkingTreeListing;
use actionlint::memory::InMemoryFileSystem;
use indoc::indoc;
use serde_json::Value;
use serde_json::json;

use crate::Editor;
use crate::Publication;
use crate::disk;
use crate::publication;
use crate::publications;
use crate::range_of;
use crate::uri_of;

const CALLER: &str = ".github/workflows/ci.yml";
const SETUP_ACTION: &str = "actions/setup/action.yml";
const CALLED_WORKFLOW: &str = ".github/workflows/called.yml";

const WORKFLOW_THAT_PASSES_VERSION_TO_SETUP_ACTION: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - uses: $/actions/setup
            with:
              version: 1
"#};

const SETUP_ACTION_WITHOUT_INPUTS: &str = indoc! {r#"
    name: Setup
    description: Set up
    runs:
      using: composite
      steps:
        - run: echo setup
          shell: bash
"#};

const SETUP_ACTION_WITH_VERSION_INPUT: &str = indoc! {r#"
    name: Setup
    description: Set up
    inputs:
      version:
        description: Version
    runs:
      using: composite
      steps:
        - run: echo setup
          shell: bash
"#};

const WORKFLOW_THAT_PASSES_VERSION_TO_CALLED_WORKFLOW: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      call:
        uses: ./.github/workflows/called.yml
        with:
          version: one
"#};

const CALLED_WORKFLOW_WITHOUT_INPUTS: &str = indoc! {r#"
    on: workflow_call
    permissions: {}
    jobs:
      called:
        runs-on: ubuntu-latest
        steps:
          - run: echo called
"#};

const CALLED_WORKFLOW_WITH_VERSION_INPUT: &str = indoc! {r#"
    on:
      workflow_call:
        inputs:
          version:
            type: string
    permissions: {}
    jobs:
      called:
        runs-on: ubuntu-latest
        steps:
          - run: echo called
"#};

const WORKFLOW_WITH_A_REPOSITORY_URL: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - uses: https://github.com/octo/setup@0123456789abcdef0123456789abcdef01234567
"#};

const WORKFLOW_WITHOUT_FINDINGS: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - run: echo test
"#};

const UNDECLARED_INPUT: &[&str] = &["input-not-declared-by-action"];
const UNDECLARED_WORKFLOW_INPUT: &[&str] = &["input-not-declared-by-workflow"];
const REPOSITORY_URL: &[&str] = &["repository-url-in-uses"];

fn whole_caller_code_actions(editor: &mut Editor, text: &str) -> Value {
    let fixes: Vec<Value> = editor
        .code_actions(CALLER, crate::whole_document(text))
        .as_array()
        .into_iter()
        .flatten()
        .filter(|action| {
            action["kind"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("quickfix"))
        })
        .cloned()
        .collect();
    Value::Array(fixes)
}

#[test]
fn watched_file_change_reanalyses_new_disk_content() {
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&[(CALLER, WORKFLOW_WITH_A_REPOSITORY_URL)]);
    editor.file_changed_on_disk(CALLER);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, None, REPOSITORY_URL)]
    );
    editor.disk = disk(&[(CALLER, WORKFLOW_WITHOUT_FINDINGS)]);
    editor.file_changed_on_disk(CALLER);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, None, &[])]
    );
}

#[test]
fn disk_change_of_local_action_reanalyses_caller() {
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&[(SETUP_ACTION, SETUP_ACTION_WITHOUT_INPUTS)]);
    editor.open(
        CALLER,
        1,
        WORKFLOW_THAT_PASSES_VERSION_TO_SETUP_ACTION,
    );
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, Some(1), UNDECLARED_INPUT)]
    );
    editor.disk = disk(&[(SETUP_ACTION, SETUP_ACTION_WITH_VERSION_INPUT)]);
    editor.file_changed_on_disk(SETUP_ACTION);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, None, &[])]
    );
}

#[test]
fn disk_change_of_called_workflow_reanalyses_caller() {
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&[(CALLED_WORKFLOW, CALLED_WORKFLOW_WITHOUT_INPUTS)]);
    editor.open(
        CALLER,
        1,
        WORKFLOW_THAT_PASSES_VERSION_TO_CALLED_WORKFLOW,
    );
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, Some(1), UNDECLARED_WORKFLOW_INPUT)]
    );
    editor.disk = disk(&[(CALLED_WORKFLOW, CALLED_WORKFLOW_WITH_VERSION_INPUT)]);
    editor.file_changed_on_disk(CALLED_WORKFLOW);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, None, &[])]
    );
}

#[test]
fn disk_change_of_dependency_withholds_caller_fixes() {
    let workflow = indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: $/actions/setup
              - if: startsWith('refs/tags/', github.ref)
                run: echo tag
    "#};
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&[(SETUP_ACTION, SETUP_ACTION_WITHOUT_INPUTS)]);
    editor.open(CALLER, 1, workflow);
    editor.analyze();
    similar_asserts::assert_eq!(
        actual: whole_caller_code_actions(&mut editor, workflow)
            .as_array()
            .map(Vec::len),
        expected: Some(1)
    );
    editor.file_changed_on_disk(SETUP_ACTION);
    similar_asserts::assert_eq!(
        actual: whole_caller_code_actions(&mut editor, workflow),
        expected: json!([])
    );
    editor.analyze();
    similar_asserts::assert_eq!(
        actual: whole_caller_code_actions(&mut editor, workflow)
            .as_array()
            .map(Vec::len),
        expected: Some(1)
    );
}

#[test]
fn save_reanalyses_current_disk_content() {
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&[(SETUP_ACTION, SETUP_ACTION_WITHOUT_INPUTS)]);
    editor.open(
        CALLER,
        1,
        WORKFLOW_THAT_PASSES_VERSION_TO_SETUP_ACTION,
    );
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, Some(1), UNDECLARED_INPUT)]
    );
    editor.disk = disk(&[(SETUP_ACTION, SETUP_ACTION_WITH_VERSION_INPUT)]);
    editor.save(CALLER);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, None, &[])]
    );
}

#[test]
fn ranged_change_reanalyses_buffer_text() {
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&[(CALLER, WORKFLOW_WITH_A_REPOSITORY_URL)]);
    editor.open(CALLER, 1, WORKFLOW_WITH_A_REPOSITORY_URL);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, Some(1), REPOSITORY_URL)]
    );
    let host = range_of(WORKFLOW_WITH_A_REPOSITORY_URL, "https://github.com/");
    let after_the_first_change = WORKFLOW_WITH_A_REPOSITORY_URL.replace("https://github.com/", "");
    let repository = range_of(
        &after_the_first_change,
        "octo/setup@0123456789abcdef0123456789abcdef01234567",
    );
    editor.change_ranges(CALLER, 2, &[(host, ""), (repository, "$/actions/setup")]);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, Some(2), &["local-action-not-found"])]
    );
}

#[test]
fn change_outside_document_keeps_earlier_text() {
    let mut editor = Editor::in_workspace();
    editor.open(CALLER, 1, WORKFLOW_WITH_A_REPOSITORY_URL);
    editor.analyze();
    let backwards = json!({
        "start": { "line": 3, "character": 0 },
        "end": { "line": 1, "character": 0 }
    });
    let logged = editor.change_ranges(CALLER, 2, &[(backwards, "")]);
    similar_asserts::assert_eq!(
        actual: logged,
        expected: vec![json!({
            "jsonrpc": "2.0",
            "method": "window/logMessage",
            "params": {
                "type": 1,
                "message": format!(
                    "a change of {} names range 3:0-1:0, which lies outside the document, so the server keeps the earlier text",
                    uri_of(CALLER)
                )
            }
        })]
    );
    similar_asserts::assert_eq!(actual: editor.snapshots().len(), expected: 0);
    editor.replace_text(CALLER, 3, WORKFLOW_WITH_A_REPOSITORY_URL);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, Some(3), REPOSITORY_URL)]
    );
}

#[test]
fn open_buffer_wins_over_disk_content() {
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&[
        (CALLER, WORKFLOW_THAT_PASSES_VERSION_TO_SETUP_ACTION),
        (SETUP_ACTION, SETUP_ACTION_WITH_VERSION_INPUT),
    ]);
    editor.open(SETUP_ACTION, 1, SETUP_ACTION_WITHOUT_INPUTS);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, None, UNDECLARED_INPUT)]
    );
    editor.file_changed_on_disk(SETUP_ACTION);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: Vec::<Publication>::new()
    );
}

#[test]
fn disk_content_counts_again_after_did_close() {
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&[
        (CALLER, WORKFLOW_THAT_PASSES_VERSION_TO_SETUP_ACTION),
        (SETUP_ACTION, SETUP_ACTION_WITH_VERSION_INPUT),
    ]);
    editor.open(SETUP_ACTION, 1, SETUP_ACTION_WITHOUT_INPUTS);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, None, UNDECLARED_INPUT)]
    );
    editor.close(SETUP_ACTION);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, None, &[])]
    );
}

#[test]
fn buffer_only_local_action_resolves_until_buffer_closes() {
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&[(CALLER, WORKFLOW_THAT_PASSES_VERSION_TO_SETUP_ACTION)]);
    editor.open(SETUP_ACTION, 3, SETUP_ACTION_WITH_VERSION_INPUT);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: Vec::<Publication>::new()
    );
    editor.close(SETUP_ACTION);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, None, &["local-action-not-found"])]
    );
}

const CONFIGURATION: &str = ".github/actionlint.yaml";
const CONFIGURATION_THAT_DISABLES_UNKNOWN_INPUT: &str = indoc! {r#"
    lint:
      rules:
        disable: [unknown-input]
"#};

fn repository_with_caller_and_setup_action() -> Vec<(&'static str, &'static str)> {
    vec![
        (".git/HEAD", ""),
        (CALLER, WORKFLOW_THAT_PASSES_VERSION_TO_SETUP_ACTION),
        (SETUP_ACTION, SETUP_ACTION_WITHOUT_INPUTS),
    ]
}

#[test]
fn buffered_configuration_applies_until_buffer_closes() {
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&repository_with_caller_and_setup_action());
    editor.open(
        CALLER,
        1,
        WORKFLOW_THAT_PASSES_VERSION_TO_SETUP_ACTION,
    );
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, Some(1), UNDECLARED_INPUT)]
    );
    editor.open(CONFIGURATION, 1, CONFIGURATION_THAT_DISABLES_UNKNOWN_INPUT);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, None, &[])]
    );
    editor.close(CONFIGURATION);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, Some(1), UNDECLARED_INPUT)]
    );
}

#[test]
fn configuration_change_on_disk_reloads_settings() {
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&repository_with_caller_and_setup_action());
    editor.open(
        CALLER,
        1,
        WORKFLOW_THAT_PASSES_VERSION_TO_SETUP_ACTION,
    );
    editor.analyze();
    let mut files = repository_with_caller_and_setup_action();
    files.push((CONFIGURATION, CONFIGURATION_THAT_DISABLES_UNKNOWN_INPUT));
    editor.disk = disk(&files);
    editor.file_changed_on_disk(CONFIGURATION);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, None, &[])]
    );
    files.pop();
    files.push((CONFIGURATION, "lint: [\n"));
    editor.disk = disk(&files);
    editor.file_changed_on_disk(CONFIGURATION);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![
            publication(
                CONFIGURATION,
                None,
                &["invalid-configuration-syntax", "invalid-configuration-value"],
            ),
            publication(CALLER, Some(1), UNDECLARED_INPUT),
        ]
    );
}

#[test]
fn server_checks_open_documents_as_named_files_without_workspace_folders() {
    let mut editor = Editor::without_workspace_folders();
    editor.disk = disk(&[(
        ".github/workflows/closed.yml",
        WORKFLOW_WITH_A_REPOSITORY_URL,
    )]);
    editor.open(CALLER, 7, WORKFLOW_WITH_A_REPOSITORY_URL);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, Some(7), REPOSITORY_URL)]
    );
    editor.close(CALLER);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, None, &[])]
    );
}

struct GitRepositoryThatListsNothingAndIgnores {
    ignored: BTreeSet<String>,
}

impl GitRepository for GitRepositoryThatListsNothingAndIgnores {
    fn list_files(&self, _directory: &Path) -> Result<GitWorkingTreeListing, GitError> {
        Ok(GitWorkingTreeListing::Listed(Vec::new()))
    }

    fn git_ignored_paths(
        &self,
        _directory: &Path,
        paths: &[String],
    ) -> Result<GitIgnoreFileMatches, GitError> {
        Ok(GitIgnoreFileMatches::Matched(
            paths
                .iter()
                .filter(|path| self.ignored.contains(*path))
                .cloned()
                .collect(),
        ))
    }
}

#[test]
fn git_workspace_checks_buffer_only_workflow_unless_git_ignores_it() {
    let mut editor = Editor::in_workspace();
    editor.disk = disk(&[(".git/HEAD", "")]);
    editor.git = Box::new(GitRepositoryThatListsNothingAndIgnores {
        ignored: BTreeSet::from([".github/workflows/ignored.yml".to_owned()]),
    });
    editor.open(
        ".github/workflows/ignored.yml",
        1,
        WORKFLOW_WITH_A_REPOSITORY_URL,
    );
    editor.open(CALLER, 1, WORKFLOW_WITH_A_REPOSITORY_URL);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, Some(1), REPOSITORY_URL)]
    );
}

struct FileSystemThatCountsTextFileReads {
    files: InMemoryFileSystem,
    text_file_reads: AtomicUsize,
}

impl FileSystem for FileSystemThatCountsTextFileReads {
    fn entry_kind(
        &self,
        path: &Path,
    ) -> Result<Option<EntryKindAfterFollowingLinks>, FileSystemError> {
        self.files.entry_kind(path)
    }

    fn read_directory(&self, path: &Path) -> Result<Vec<DirectoryEntry>, FileSystemError> {
        self.files.read_directory(path)
    }

    fn read_text_file(&self, path: &Path) -> Result<String, FileSystemError> {
        self.text_file_reads.fetch_add(1, Ordering::SeqCst);
        self.files.read_text_file(path)
    }

    fn read_file_bytes(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        self.files.read_file_bytes(path)
    }

    fn working_directory(&self) -> Option<PathBuf> {
        self.files.working_directory()
    }

    fn resolve_symbolic_links(&self, path: &Path) -> Result<PathBuf, FileSystemError> {
        self.files.resolve_symbolic_links(path)
    }
}

#[test]
fn superseded_analysis_reads_no_file_and_newest_reads_disk() {
    let file_system = FileSystemThatCountsTextFileReads {
        files: disk(&[(SETUP_ACTION, SETUP_ACTION_WITHOUT_INPUTS)]),
        text_file_reads: AtomicUsize::new(0),
    };
    let mut editor = Editor::in_workspace();
    editor.open(
        CALLER,
        1,
        WORKFLOW_THAT_PASSES_VERSION_TO_SETUP_ACTION,
    );
    let superseded = editor.snapshots();
    editor.replace_text(
        CALLER,
        2,
        WORKFLOW_THAT_PASSES_VERSION_TO_SETUP_ACTION,
    );
    let newest = editor.snapshots();
    similar_asserts::assert_eq!(
        actual: editor.complete_on(&superseded[0], &file_system),
        expected: Vec::<Value>::new()
    );
    similar_asserts::assert_eq!(
        actual: file_system.text_file_reads.load(Ordering::SeqCst),
        expected: 0
    );
    similar_asserts::assert_eq!(
        actual: publications(&editor.complete_on(&newest[0], &file_system)),
        expected: vec![publication(CALLER, Some(2), UNDECLARED_INPUT)]
    );
    similar_asserts::assert_eq!(
        actual: file_system.text_file_reads.load(Ordering::SeqCst),
        expected: 1
    );
}

#[test]
fn workspace_folder_without_file_uri_is_no_check_root() {
    let mut editor = Editor::before_initialize();
    editor.initialize(json!({
        "processId": null,
        "workspaceFolders": [{ "uri": "untitled:folder", "name": "unsaved" }],
        "capabilities": {}
    }));
    editor.disk = disk(&[(
        ".github/workflows/closed.yml",
        WORKFLOW_WITH_A_REPOSITORY_URL,
    )]);
    editor.open(CALLER, 1, WORKFLOW_WITH_A_REPOSITORY_URL);
    similar_asserts::assert_eq!(
        actual: publications(&editor.analyze()),
        expected: vec![publication(CALLER, Some(1), REPOSITORY_URL)]
    );
}
