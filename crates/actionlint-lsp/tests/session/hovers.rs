use actionlint::host::CommitId;
use actionlint::host::CommittedFileLocation;
use actionlint::host::RemoteCommit;
use actionlint::memory::InMemoryRemoteRepositoryFiles;
use actionlint_semantic::RemoteRepository;
use actionlint_semantic::RemoteRepositoryHost;
use actionlint_semantic::RemoteRevision;
use indoc::indoc;
use serde_json::Value;
use serde_json::json;

use crate::Editor;
use crate::position_of;
use crate::range_of;

const WORKFLOW: &str = ".github/workflows/ci.yml";
const SETUP_ACTION: &str = "actions/setup/action.yml";

fn reads_markdown() -> Value {
    json!({ "textDocument": { "hover": { "contentFormat": ["markdown", "plaintext"] } } })
}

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

const WORKFLOW_WITH_A_REPOSITORY_URL: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - uses: https://github.com/octo/setup@0123456789abcdef0123456789abcdef01234567
"#};

const REPOSITORY_URL_IN_USES: &str =
    "https://github.com/octo/setup@0123456789abcdef0123456789abcdef01234567";

#[test]
fn a_finding_hover_shows_the_code_the_words_the_github_verdict_and_the_fixes_as_markdown() {
    let mut editor = Editor::with_capabilities(reads_markdown());
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_A_REPOSITORY_URL);
    editor.analyze();
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, position_of(WORKFLOW_WITH_A_REPOSITORY_URL, "github.com")),
        expected: json!({
            "contents": {
                "kind": "markdown",
                "value": include_str!("hover_of_a_finding_as_markdown.txt").trim_end()
            },
            "range": range_of(WORKFLOW_WITH_A_REPOSITORY_URL, REPOSITORY_URL_IN_USES)
        })
    );
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, position_of(WORKFLOW_WITH_A_REPOSITORY_URL, "on")),
        expected: Value::Null
    );
}

#[test]
fn a_client_that_does_not_read_markdown_receives_the_hover_as_plain_text() {
    let mut editor = Editor::in_workspace();
    editor.open(WORKFLOW, 1, WORKFLOW_WITH_SWAPPED_ARGUMENTS);
    editor.analyze();
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, position_of(WORKFLOW_WITH_SWAPPED_ARGUMENTS, "startsWith"))
            ["contents"]
            .clone(),
        expected: json!({
            "kind": "plaintext",
            "value": include_str!("hover_of_a_finding_as_plain_text.txt").trim_end()
        })
    );
}

const WORKFLOW_CALLING_THE_SETUP_ACTION: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      test:
        runs-on: ubuntu-latest
        steps:
          - uses: $/actions/setup
            with:
              version: '2'
"#};

const SETUP_ACTION_TEXT: &str = indoc! {r#"
    name: Set up *tools*
    description: |
      Installs the tools.
      Uses <b>caching</b>.
    author: Octo | Team
    inputs:
      version:
        description: The version to install.
        required: true
        default: '1.0'
      token:
        description: An access token.
        deprecationMessage: Use auth instead.
    outputs:
      path:
        description: Where the tools are.
        value: /opt/tools
    runs:
      using: composite
      steps:
        - run: echo setup
          shell: bash
"#};

fn editor_with_the_analysed_setup_action() -> Editor {
    let mut editor = Editor::with_capabilities(reads_markdown());
    editor.open(WORKFLOW, 1, WORKFLOW_CALLING_THE_SETUP_ACTION);
    editor.open(SETUP_ACTION, 1, SETUP_ACTION_TEXT);
    editor.analyze();
    editor
}

#[test]
fn a_uses_hover_describes_the_local_action_and_a_with_key_hover_describes_its_input() {
    let mut editor = editor_with_the_analysed_setup_action();
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, position_of(WORKFLOW_CALLING_THE_SETUP_ACTION, "/setup")),
        expected: json!({
            "contents": {
                "kind": "markdown",
                "value": include_str!("hover_of_a_local_action_as_markdown.txt").trim_end()
            },
            "range": range_of(WORKFLOW_CALLING_THE_SETUP_ACTION, "$/actions/setup")
        })
    );
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, position_of(WORKFLOW_CALLING_THE_SETUP_ACTION, "version")),
        expected: json!({
            "contents": {
                "kind": "markdown",
                "value": indoc! {r#"
                    Input `version` of Set up \*tools\*

                    Required\.

                    Default\: `1.0`

                    The version to install\."#}
            },
            "range": range_of(WORKFLOW_CALLING_THE_SETUP_ACTION, "version")
        })
    );
}

#[test]
fn a_uses_hover_follows_a_line_inserted_above_and_is_withheld_after_an_edit_of_the_reference() {
    let mut editor = editor_with_the_analysed_setup_action();
    let moved = format!("# top\n{WORKFLOW_CALLING_THE_SETUP_ACTION}");
    editor.replace_text(WORKFLOW, 2, &moved);
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, position_of(&moved, "/setup"))["range"].clone(),
        expected: range_of(&moved, "$/actions/setup")
    );
    let renamed = moved.replace("$/actions/setup", "$/actions/setup-tools");
    editor.replace_text(WORKFLOW, 3, &renamed);
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, position_of(&renamed, "/setup")),
        expected: Value::Null
    );
}

#[test]
fn an_edit_of_the_uses_reference_withholds_the_with_key_hover_until_the_recheck() {
    let mut editor = editor_with_the_analysed_setup_action();
    let renamed =
        WORKFLOW_CALLING_THE_SETUP_ACTION.replace("$/actions/setup", "$/actions/other-setup");
    editor.replace_text(WORKFLOW, 2, &renamed);
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, position_of(&renamed, "version")),
        expected: Value::Null
    );
}

#[test]
fn an_edit_of_the_called_action_withholds_the_uses_hover_until_the_recheck() {
    let mut editor = editor_with_the_analysed_setup_action();
    editor.replace_text(SETUP_ACTION, 2, &format!("# edited\n{SETUP_ACTION_TEXT}"));
    let on_the_reference = position_of(WORKFLOW_CALLING_THE_SETUP_ACTION, "/setup");
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, on_the_reference.clone()),
        expected: Value::Null
    );
    editor.analyze();
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, on_the_reference)["range"].clone(),
        expected: range_of(WORKFLOW_CALLING_THE_SETUP_ACTION, "$/actions/setup")
    );
}

const COMMIT: &str = "cccccccccccccccccccccccccccccccccccccccc";

fn github_with_the_remote_setup_action() -> InMemoryRemoteRepositoryFiles {
    let repository = RemoteRepository {
        host: RemoteRepositoryHost::GitHubDotCom,
        owner: "octo".to_owned(),
        name: "setup".to_owned(),
    };
    let commit = CommitId::parse(COMMIT).unwrap();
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
            indoc! {r#"
                name: Remote setup
                description: Sets up remotely.
                runs:
                  using: node24
                  main: index.js
            "#},
        )
}

#[test]
fn a_uses_hover_of_a_remote_action_names_the_commit_it_resolved_to() {
    let mut editor = Editor::with_capabilities(reads_markdown());
    editor.remote_files =
        Box::new(|_policy, _directory| Box::new(github_with_the_remote_setup_action()));
    let workflow = WORKFLOW_CALLING_THE_SETUP_ACTION.replace("$/actions/setup", "octo/setup@v1");
    editor.open(WORKFLOW, 1, &workflow);
    editor.analyze();
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, position_of(&workflow, "octo"))["contents"]["value"].clone(),
        expected: json!(format!(
            indoc! {r#"
                ### Remote setup

                Sets up remotely\.

                Runs with `node24`\.

                Resolved to commit `{commit}` of [octo\/setup](https://github.com/octo/setup/tree/{commit})\."#},
            commit = COMMIT
        ))
    );
}

#[test]
fn a_uses_hover_of_an_unavailable_reference_gives_the_reason_of_its_analysis_note() {
    let mut editor =
        Editor::with_capabilities(json!({ "experimental": { "actionlint/analysisNotes": true } }));
    editor.remote_files = Box::new(crate::offline);
    let workflow = WORKFLOW_CALLING_THE_SETUP_ACTION.replace("$/actions/setup", "octo/absent@v1");
    editor.open(WORKFLOW, 1, &workflow);
    let reasons: Vec<Value> = editor
        .analyze()
        .iter()
        .filter(|message| message["method"] == "actionlint/analysisNotes")
        .flat_map(|message| {
            message["params"]["notes"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .map(|note| note["reason"].clone())
        .collect();
    let hover = editor.hover(WORKFLOW, position_of(&workflow, "absent"));
    similar_asserts::assert_eq!(actual: vec![hover["contents"]["value"].clone()], expected: reasons);
}

#[test]
fn a_missing_action_hover_shows_the_error_without_an_incompleteness_note() {
    let mut editor =
        Editor::with_capabilities(json!({ "experimental": { "actionlint/analysisNotes": true } }));
    editor.remote_files =
        Box::new(|_policy, _directory| Box::new(github_with_the_remote_setup_action()));
    let workflow =
        WORKFLOW_CALLING_THE_SETUP_ACTION.replace("$/actions/setup", "octo/setup/absent@v1");
    editor.open(WORKFLOW, 1, &workflow);
    let messages = editor.analyze();
    similar_asserts::assert_eq!(
        actual: crate::publications(&messages),
        expected: [crate::publication(WORKFLOW, Some(1), &["repository-action-not-found"])]
    );
    let hover = editor.hover(WORKFLOW, position_of(&workflow, "absent"));
    let value = hover["contents"]["value"].as_str().unwrap();
    assert!(value.contains("repository-action-not-found"), "{value}");
    assert!(!value.contains("not checked"), "{value}");
}

const WORKFLOW_CALLING_REUSABLE_WORKFLOWS: &str = indoc! {r#"
    on: push
    permissions: {}
    jobs:
      local:
        uses: ./.github/workflows/build.yml
        with:
          target: release
      remote:
        uses: octo/setup/.github/workflows/build.yml@v1
"#};

const REUSABLE_WORKFLOW: &str = indoc! {r#"
    name: Build
    on:
      workflow_call:
        inputs:
          target:
            description: What to build.
            type: string
            required: true
          jobs:
            type: number
            default: 4
        outputs:
          artifact:
            description: The built file.
            value: ${{ jobs.build.outputs.artifact }}
    permissions: {}
    jobs:
      build:
        runs-on: ubuntu-latest
        outputs:
          artifact: build.tar
        steps:
          - run: echo build
"#};

fn github_with_a_remote_reusable_workflow() -> InMemoryRemoteRepositoryFiles {
    let repository = RemoteRepository {
        host: RemoteRepositoryHost::GitHubDotCom,
        owner: "octo".to_owned(),
        name: "setup".to_owned(),
    };
    let commit = CommitId::parse(COMMIT).unwrap();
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
                path: ".github/workflows/build.yml".to_owned(),
            },
            indoc! {r#"
                on: workflow_call
                permissions: {}
                jobs:
                  build:
                    runs-on: ubuntu-latest
                    steps:
                      - run: echo remote
            "#},
        )
}

#[test]
fn a_job_uses_hover_describes_a_local_and_a_remote_reusable_workflow_and_its_with_key() {
    let mut editor = Editor::with_capabilities(reads_markdown());
    editor.remote_files =
        Box::new(|_policy, _directory| Box::new(github_with_a_remote_reusable_workflow()));
    editor.open(WORKFLOW, 1, WORKFLOW_CALLING_REUSABLE_WORKFLOWS);
    editor.open(".github/workflows/build.yml", 1, REUSABLE_WORKFLOW);
    editor.analyze();
    let hover_text = |editor: &mut Editor, needle: &str| {
        editor.hover(
            WORKFLOW,
            position_of(WORKFLOW_CALLING_REUSABLE_WORKFLOWS, needle),
        )["contents"]["value"]
            .clone()
    };
    similar_asserts::assert_eq!(
        actual: hover_text(&mut editor, "./.github"),
        expected: json!(indoc! {r#"
            ### Build

            | Input | Required | Default | Description |
            | --- | --- | --- | --- |
            | `target` | yes |  | What to build\. |
            | `jobs` | no | `4` |  |

            | Output | Description |
            | --- | --- |
            | `artifact` | The built file\. |

            Runs as a reusable workflow\.

            Reads the repository of this workflow at the same revision\."#})
    );
    similar_asserts::assert_eq!(
        actual: hover_text(&mut editor, "target"),
        expected: json!(indoc! {r#"
            Input `target` of Build

            Required\.

            What to build\."#})
    );
    similar_asserts::assert_eq!(
        actual: hover_text(&mut editor, "octo"),
        expected: json!(format!(
            indoc! {r#"
                ### octo\/setup\/\.github\/workflows\/build\.yml\@v1

                Runs as a reusable workflow\.

                Resolved to commit `{commit}` of [octo\/setup](https://github.com/octo/setup/tree/{commit})\."#},
            commit = COMMIT
        ))
    );
}

#[test]
fn a_change_on_disk_of_a_closed_workflow_withholds_its_uses_hovers_until_the_recheck() {
    let mut editor = Editor::with_capabilities(reads_markdown());
    editor.disk = crate::disk(&[
        (WORKFLOW, WORKFLOW_CALLING_THE_SETUP_ACTION),
        (SETUP_ACTION, SETUP_ACTION_TEXT),
    ]);
    editor.file_changed_on_disk(WORKFLOW);
    editor.analyze();
    let on_the_reference = position_of(WORKFLOW_CALLING_THE_SETUP_ACTION, "/setup");
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, on_the_reference.clone())["range"].clone(),
        expected: range_of(WORKFLOW_CALLING_THE_SETUP_ACTION, "$/actions/setup")
    );
    editor.file_changed_on_disk(WORKFLOW);
    similar_asserts::assert_eq!(
        actual: editor.hover(WORKFLOW, on_the_reference),
        expected: Value::Null
    );
}

const WORKFLOW_CALLING_LOCAL_ACTIONS_THROUGH_BOTH_PREFIXES: &str =
    include_str!("hovers/workflow-calling-local-actions.yml");

const COMPOSITE_ACTION_CALLING_LOCAL_ACTIONS: &str =
    include_str!("hovers/composite-action-calling-local-actions.yml");

#[test]
fn a_uses_hover_of_a_local_path_names_the_workspace_or_the_repository_it_reads() {
    let mut editor = Editor::with_capabilities(reads_markdown());
    editor.open(
        WORKFLOW,
        1,
        WORKFLOW_CALLING_LOCAL_ACTIONS_THROUGH_BOTH_PREFIXES,
    );
    editor.open(SETUP_ACTION, 1, SETUP_ACTION_TEXT);
    editor.open(
        "actions/composite/action.yml",
        1,
        COMPOSITE_ACTION_CALLING_LOCAL_ACTIONS,
    );
    editor.analyze();
    let last_line = |editor: &mut Editor, path: &str, text: &str, needle: &str| {
        editor.hover(path, position_of(text, needle))["contents"]["value"]
            .as_str()
            .and_then(|value| value.lines().last())
            .map(str::to_owned)
    };
    similar_asserts::assert_eq!(
        actual: [
            last_line(
                &mut editor,
                WORKFLOW,
                WORKFLOW_CALLING_LOCAL_ACTIONS_THROUGH_BOTH_PREFIXES,
                "./actions/missing"
            ),
            last_line(
                &mut editor,
                "actions/composite/action.yml",
                COMPOSITE_ACTION_CALLING_LOCAL_ACTIONS,
                "./actions/setup"
            ),
            last_line(
                &mut editor,
                "actions/composite/action.yml",
                COMPOSITE_ACTION_CALLING_LOCAL_ACTIONS,
                "$/actions/setup"
            ),
        ],
        expected: [
            Some("Reads the runner workspace\\.".to_owned()),
            Some("Reads the workspace of the calling job\\.".to_owned()),
            Some("Reads the repository of this action at the same revision\\.".to_owned()),
        ]
    );
}
