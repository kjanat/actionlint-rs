use actionlint_project_model::RepositoryPathPresence;

use crate::common::{ProjectFixture, findings};

const RULE: &str = "missing-file";

fn findings_for(
    manifest_path: Option<&str>,
    text: &str,
    presences: &[(&str, RepositoryPathPresence)],
) -> Vec<(String, String, String)> {
    let mut fixture = ProjectFixture::new();
    let manifest = fixture.manifest("repo/action.yml", text);
    if let Some(path) = manifest_path {
        fixture.document_repository_path(manifest, path);
    }
    for (path, presence) in presences {
        fixture.repository_path_presence(path, *presence);
    }
    findings(&fixture.build(), RULE)
        .into_iter()
        .map(|finding| (finding.code, finding.text, finding.message))
        .collect()
}

fn finding(code: &str, text: &str, message: &str) -> (String, String, String) {
    (code.to_owned(), text.to_owned(), message.to_owned())
}

// Ported from upstream/actionlint docs/checks.md:2729.
#[test]
fn a_missing_main_file_is_an_error() {
    assert_eq!(
        findings_for(
            Some(".github/actions/my-invalid-action/action.yml"),
            "name: My action\ndescription: d\nruns:\n  using: node24\n  main: \"this-file-does-not-exist.js\"\n",
            &[(
                ".github/actions/my-invalid-action/this-file-does-not-exist.js",
                RepositoryPathPresence::Absent
            )],
        ),
        [finding(
            "execution-file-missing",
            "\"this-file-does-not-exist.js\"",
            "runs.main names \"this-file-does-not-exist.js\", and the repository has no file at \".github/actions/my-invalid-action/this-file-does-not-exist.js\"; fix the path or add the file"
        )]
    );
}

// Ported from upstream/actionlint internal/input/references/actions/localactions/inspect_test.go:20.
#[test]
fn only_the_absent_entry_point_is_reported() {
    assert_eq!(
        findings_for(
            Some("action.yml"),
            "name: test\ndescription: test\nruns: {using: node24, main: index.js, pre: absent.js}\n",
            &[
                ("index.js", RepositoryPathPresence::Present),
                ("absent.js", RepositoryPathPresence::Absent),
            ],
        ),
        [finding(
            "execution-file-missing",
            "absent.js",
            "runs.pre names \"absent.js\", and the repository has no file at \"absent.js\"; fix the path or add the file"
        )]
    );
}

#[test]
fn unknown_availability_is_never_a_finding() {
    assert_eq!(
        findings_for(
            Some("action.yml"),
            "name: test\ndescription: test\nruns: {using: node24, main: index.js, post: post.js}\n",
            &[("post.js", RepositoryPathPresence::Unknown)],
        ),
        []
    );
}

// Ported from upstream/actionlint action.yml:143, which names gitignored build output.
#[test]
fn absent_build_output_is_information() {
    assert_eq!(
        findings_for(
            Some("action.yml"),
            "name: a\ndescription: d\nruns: { using: node24, main: action.mjs }\n",
            &[(
                "action.mjs",
                RepositoryPathPresence::AbsentAndMatchedByGitIgnoreFile
            )],
        ),
        [finding(
            "execution-file-is-unbuilt-output",
            "action.mjs",
            "runs.main names \"action.mjs\", and \"action.mjs\" is absent and matched by a .gitignore file; build it before a workflow runs the action from this checkout, and commit it to the refs that other repositories use"
        )]
    );
}

#[test]
fn a_local_dockerfile_resolves_from_the_action_directory() {
    assert_eq!(
        findings_for(
            Some("actions/container/action.yml"),
            "name: c\ndescription: d\nruns:\n  using: docker\n  image: ../shared/Dockerfile\n",
            &[("actions/shared/Dockerfile", RepositoryPathPresence::Absent)],
        ),
        [finding(
            "execution-file-missing",
            "../shared/Dockerfile",
            "runs.image names \"../shared/Dockerfile\", and the repository has no file at \"actions/shared/Dockerfile\"; fix the path or add the file"
        )]
    );
    assert_eq!(
        findings_for(
            Some("action.yml"),
            "name: c\ndescription: d\nruns: {using: docker, image: docker://alpine}\n",
            &[],
        ),
        []
    );
}

#[test]
fn a_path_outside_the_repository_or_a_manifest_without_a_repository_path_is_not_checked() {
    assert_eq!(
        findings_for(
            Some("action.yml"),
            "name: a\ndescription: d\nruns: {using: node24, main: ../outside.js}\n",
            &[],
        ),
        []
    );
    assert_eq!(
        findings_for(
            None,
            "name: a\ndescription: d\nruns: {using: node24, main: index.js}\n",
            &[("index.js", RepositoryPathPresence::Absent)],
        ),
        []
    );
}
