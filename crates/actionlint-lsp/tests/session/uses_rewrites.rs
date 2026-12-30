use actionlint::host::CommitId;
use actionlint::host::CommittedFileLocation;
use actionlint::host::RemoteCommit;
use actionlint::memory::InMemoryRemoteRepositoryFiles;
use actionlint_semantic::RemoteRepository;
use actionlint_semantic::RemoteRepositoryHost;
use actionlint_semantic::RemoteRevision;
use serde_json::Value;

use crate::Editor;
use crate::range_of;
use crate::text_with_edits_applied;
use crate::uri_of;

const WORKFLOW: &str = ".github/workflows/ci.yml";

const COMMIT: &str = "cccccccccccccccccccccccccccccccccccccccc";

const WORKFLOW_WITH_LOCAL_AND_REMOTE_REFERENCES: &str = include_str!("uses_rewrites/ci.yml");

pub(crate) fn github_with_remote_setup_action() -> InMemoryRemoteRepositoryFiles {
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
            include_str!("uses_rewrites/remote-setup-action.yml"),
        )
}

fn rewrites_at(editor: &mut Editor, text: &str, range: Value) -> Vec<(String, String)> {
    editor
        .code_actions(WORKFLOW, range)
        .as_array()
        .into_iter()
        .flatten()
        .filter(|action| action["kind"] == "refactor.rewrite")
        .map(|action| {
            (
                action["title"].as_str().unwrap_or_default().to_owned(),
                text_with_edits_applied(text, &action["edit"]["changes"][uri_of(WORKFLOW)]),
            )
        })
        .collect()
}

#[test]
fn uses_value_offers_other_prefix_and_commit_with_ref_comment_outside_block_scalars() {
    let mut editor = Editor::in_workspace();
    editor.remote_files =
        Box::new(|_policy, _directory| Box::new(github_with_remote_setup_action()));
    let text = WORKFLOW_WITH_LOCAL_AND_REMOTE_REFERENCES;
    editor.open(WORKFLOW, 1, text);
    editor.analyze();
    let rewrite = |from: &str, to: &str| text.replacen(from, to, 1);
    similar_asserts::assert_eq!(
        actual: [
            rewrites_at(&mut editor, text, range_of(text, "./actions/setup")),
            rewrites_at(&mut editor, text, range_of(text, "$/actions/setup")),
            rewrites_at(&mut editor, text, range_of(text, "- uses: octo/setup@v1")),
            rewrites_at(&mut editor, text, range_of(text, "\"octo/setup@v1\"")),
            rewrites_at(&mut editor, text, range_of(text, "{ uses: octo/setup@v1")),
            rewrites_at(&mut editor, text, range_of(text, "|-")),
        ],
        expected: [
            vec![(
                "Write \"$/actions/setup\"".to_owned(),
                rewrite("- uses: ./actions/setup", "- uses: $/actions/setup"),
            )],
            vec![(
                "Write \"./actions/setup\"".to_owned(),
                rewrite("- uses: $/actions/setup", "- uses: ./actions/setup"),
            )],
            vec![(
                format!("Pin \"v1\" to commit {COMMIT}"),
                rewrite("- uses: octo/setup@v1\n", &format!("- uses: octo/setup@{COMMIT} # v1\n")),
            )],
            vec![(
                format!("Pin \"v1\" to commit {COMMIT}"),
                rewrite(
                    "\"octo/setup@v1\"",
                    &format!("\"octo/setup@{COMMIT}\" # v1"),
                ),
            )],
            Vec::new(),
            vec![(
                format!("Pin \"v1\" to commit {COMMIT}"),
                rewrite("|-\n          octo/setup@v1", &format!("|-\n          octo/setup@{COMMIT}")),
            )],
        ]
    );
}

#[test]
fn shared_uses_anchors_have_no_pin_or_prefix_rewrite() {
    let mut editor = Editor::in_workspace();
    editor.remote_files =
        Box::new(|_policy, _directory| Box::new(github_with_remote_setup_action()));
    let text = indoc::indoc! {r#"
        on: push
        permissions: {}
        jobs:
          test:
            runs-on: ubuntu-latest
            steps:
              - uses: &node octo/setup@v1
              - uses: &local ./actions/setup
              - run: echo ok
                env: {VERSION: *node, DIRECTORY: *local}
    "#};
    editor.open(WORKFLOW, 1, text);
    editor.analyze();
    for name in ["octo/setup@v1", "./actions/setup"] {
        let actions = rewrites_at(&mut editor, text, range_of(text, name));
        assert!(actions.is_empty(), "{actions:?}");
    }
}

#[test]
fn a_block_scalar_after_an_anchor_gets_a_commit_without_a_ref_comment() {
    let mut editor = Editor::in_workspace();
    editor.remote_files =
        Box::new(|_policy, _directory| Box::new(github_with_remote_setup_action()));
    let text = include_str!("uses_rewrites/anchored-block-scalar-ci.yml");
    editor.open(WORKFLOW, 1, text);
    editor.analyze();
    let rewrite = |from: &str, to: &str| text.replacen(from, to, 1);
    similar_asserts::assert_eq!(
        actual: [
            rewrites_at(&mut editor, text, range_of(text, "&setup |-")),
            rewrites_at(&mut editor, text, range_of(text, "!!str &tagged")),
        ],
        expected: [
            vec![(
                format!("Pin \"v1\" to commit {COMMIT}"),
                rewrite("|-\n          octo/setup@v1", &format!("|-\n          octo/setup@{COMMIT}")),
            )],
            vec![(
                format!("Pin \"v1\" to commit {COMMIT}"),
                rewrite(
                    "&tagged octo/setup@v1\n",
                    &format!("&tagged octo/setup@{COMMIT} # v1\n"),
                ),
            )],
        ]
    );
}

#[test]
fn uses_value_edit_withholds_rewrites() {
    let mut editor = Editor::in_workspace();
    let text = WORKFLOW_WITH_LOCAL_AND_REMOTE_REFERENCES;
    editor.open(WORKFLOW, 1, text);
    editor.analyze();
    let edited = text.replace("./actions/setup", "./actions/other");
    editor.replace_text(WORKFLOW, 2, &edited);
    similar_asserts::assert_eq!(
        actual: rewrites_at(&mut editor, &edited, range_of(&edited, "./actions/other")),
        expected: Vec::<(String, String)>::new()
    );
    let moved = format!("# top\n{text}");
    editor.replace_text(WORKFLOW, 3, &moved);
    editor.analyze();
    editor.replace_text(WORKFLOW, 4, &format!("# above\n{moved}"));
    let moved_again = format!("# above\n{moved}");
    similar_asserts::assert_eq!(
        actual: rewrites_at(&mut editor, &moved_again, range_of(&moved_again, "$/actions/setup")),
        expected: vec![(
            "Write \"./actions/setup\"".to_owned(),
            moved_again.replacen("- uses: $/actions/setup", "- uses: ./actions/setup", 1),
        )]
    );
}

#[test]
fn reusable_workflow_call_offers_other_prefix_in_either_spelling() {
    let mut editor = Editor::in_workspace();
    let text = include_str!("uses_rewrites/reusable-workflow-calls.yml");
    editor.open(WORKFLOW, 1, text);
    editor.analyze();
    let rewrite = |from: &str, to: &str| text.replacen(from, to, 1);
    similar_asserts::assert_eq!(
        actual: [
            rewrites_at(&mut editor, text, range_of(text, "./.github/workflows/build.yml")),
            rewrites_at(&mut editor, text, range_of(text, "$/.github/workflows/build.yml")),
        ],
        expected: [
            vec![(
                "Write \"$/.github/workflows/build.yml\"".to_owned(),
                rewrite("uses: ./.github", "uses: $/.github"),
            )],
            vec![(
                "Write \"./.github/workflows/build.yml\"".to_owned(),
                rewrite("uses: $/.github", "uses: ./.github"),
            )],
        ]
    );
}
