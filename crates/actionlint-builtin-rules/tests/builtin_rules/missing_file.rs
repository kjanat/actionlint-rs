use actionlint_analysis_engine::analyze;
use actionlint_builtin_rules::builtin_rule_set;
use actionlint_project_model::{RepositoryPathPresence, UnknownRepositoryPathPresence};
use indoc::indoc;

use crate::common::{ProjectFixture, findings};

const RULE: &str = "missing-file";

fn findings_for(
    manifest_path: Option<&str>,
    text: &str,
    presences: &[(&str, RepositoryPathPresence)],
) -> Vec<(String, String, String, Option<String>)> {
    let mut fixture = ProjectFixture::new();
    let manifest = fixture.manifest("repo/action.yml", text);
    if let Some(path) = manifest_path {
        fixture.document_repository_path(manifest, path);
    }
    for (path, presence) in presences {
        fixture.repository_path_presence(path, presence.clone());
    }
    findings(&fixture.build(), RULE)
        .into_iter()
        .map(|finding| (finding.code, finding.text, finding.message, finding.help))
        .collect()
}

fn finding(
    code: &str,
    text: &str,
    message: &str,
    help: &str,
) -> (String, String, String, Option<String>) {
    (
        code.to_owned(),
        text.to_owned(),
        message.to_owned(),
        Some(help.to_owned()),
    )
}

/// Ported from the documentation of the Go implementation.
///
/// - [`checks.md`, line 2729][missing-main-file]
///
/// [missing-main-file]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/checks.md#L2729
#[test]
fn a_missing_main_file_is_an_error() {
    assert_eq!(
        findings_for(
            Some(".github/actions/my-invalid-action/action.yml"),
            indoc! {r#"
                name: My action
                description: d
                runs:
                  using: node24
                  main: "this-file-does-not-exist.js"
            "#},
            &[(
                ".github/actions/my-invalid-action/this-file-does-not-exist.js",
                RepositoryPathPresence::Absent
            )],
        ),
        [finding(
            "execution-file-missing",
            "\"this-file-does-not-exist.js\"",
            "runs.main names \"this-file-does-not-exist.js\", and the repository has no file at \".github/actions/my-invalid-action/this-file-does-not-exist.js\"",
            "fix the path or add the file"
        )]
    );
}

/// Ported from a test of the Go implementation.
///
/// - [`inspect_test.go`, line 20][absent-pre-entry-point]
///
/// [absent-pre-entry-point]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/input/references/actions/localactions/inspect_test.go#L20
#[test]
fn only_the_absent_entry_point_is_reported() {
    assert_eq!(
        findings_for(
            Some("action.yml"),
            indoc! {r#"
                name: test
                description: test
                runs: {using: node24, main: index.js, pre: absent.js}
            "#},
            &[
                ("index.js", RepositoryPathPresence::Present),
                ("absent.js", RepositoryPathPresence::Absent),
            ],
        ),
        [finding(
            "execution-file-missing",
            "absent.js",
            "runs.pre names \"absent.js\", and the repository has no file at \"absent.js\"",
            "fix the path or add the file"
        )]
    );
}

#[test]
fn unknown_availability_is_never_a_finding_and_each_reason_is_noted() {
    let manifest = indoc! {r#"
        name: test
        description: test
        runs: {using: node24, main: index.js, pre: pre.js, post: post.js}
    "#};
    let presences = [
        (
            "pre.js",
            RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::EntryUnreadable {
                detail: "pre.js: permission denied".to_owned(),
            }),
        ),
        (
            "post.js",
            RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::GitIgnoreCheckFailed {
                detail: "git failed".to_owned(),
            }),
        ),
        (
            "index.js",
            RepositoryPathPresence::Unknown(UnknownRepositoryPathPresence::OutsideSuppliedFiles),
        ),
    ];
    assert_eq!(findings_for(Some("action.yml"), manifest, &presences), []);
    let notes = |text: &str, presences: &[(&str, RepositoryPathPresence)]| {
        let mut fixture = ProjectFixture::new();
        let document = fixture.manifest("repo/action.yml", text);
        fixture.document_repository_path(document, "action.yml");
        for (path, presence) in presences {
            fixture.repository_path_presence(path, presence.clone());
        }
        analyze(&fixture.build(), &builtin_rule_set().unwrap())
            .completeness
            .reasons_for_incompleteness()
            .to_vec()
    };
    assert_eq!(
        notes(manifest, &presences),
        [
            "rule missing-file cannot check runs.main \"index.js\", a file outside the supplied files in repo/action.yml",
            "rule missing-file cannot check runs.pre \"pre.js\", whose file entry could not be read: pre.js: permission denied in repo/action.yml",
            "rule missing-file cannot check runs.post \"post.js\", an absent file whose .gitignore match failed: git failed in repo/action.yml",
        ]
    );
    assert_eq!(
        notes(
            indoc! {r#"
                name: test
                description: test
                runs: {using: node24, main: index.js}
            "#},
            &[]
        ),
        [
            "rule missing-file cannot check runs.main \"index.js\", whose presence the check did not inspect in repo/action.yml"
        ]
    );
}

/// Ported from the action manifest of the Go implementation, which names gitignored build output.
///
/// - [`action.yml`, line 143][generated-main]
///
/// [generated-main]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/action.yml#L143
#[test]
fn absent_build_output_is_information() {
    assert_eq!(
        findings_for(
            Some("action.yml"),
            indoc! {r#"
                name: a
                description: d
                runs: { using: node24, main: action.mjs }
            "#},
            &[(
                "action.mjs",
                RepositoryPathPresence::AbsentAndMatchedByGitIgnoreFile
            )],
        ),
        [finding(
            "execution-file-is-unbuilt-output",
            "action.mjs",
            "runs.main names \"action.mjs\", and \"action.mjs\" is absent and matched by a .gitignore file",
            "build it before a workflow runs the action from this checkout, and commit it to the refs that other repositories use"
        )]
    );
}

#[test]
fn a_local_dockerfile_resolves_from_the_action_directory() {
    assert_eq!(
        findings_for(
            Some("actions/container/action.yml"),
            indoc! {r#"
                name: c
                description: d
                runs:
                  using: docker
                  image: ../shared/Dockerfile
            "#},
            &[("actions/shared/Dockerfile", RepositoryPathPresence::Absent)],
        ),
        [finding(
            "execution-file-missing",
            "../shared/Dockerfile",
            "runs.image names \"../shared/Dockerfile\", and the repository has no file at \"actions/shared/Dockerfile\"",
            "fix the path or add the file"
        )]
    );
    assert_eq!(
        findings_for(
            Some("action.yml"),
            indoc! {r#"
                name: c
                description: d
                runs: {using: docker, image: docker://alpine}
            "#},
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
            indoc! {r#"
                name: a
                description: d
                runs: {using: node24, main: ../outside.js}
            "#},
            &[],
        ),
        []
    );
    assert_eq!(
        findings_for(
            None,
            indoc! {r#"
                name: a
                description: d
                runs: {using: node24, main: index.js}
            "#},
            &[("index.js", RepositoryPathPresence::Absent)],
        ),
        []
    );
}
