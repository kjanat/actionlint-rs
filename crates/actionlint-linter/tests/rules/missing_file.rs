use actionlint_diagnostics::Severity;
use actionlint_semantic::EvaluationPoint;
use actionlint_semantic::RepositoryPathPresence;
use actionlint_semantic::UnknownRepositoryPathPresence;
use indoc::indoc;

use crate::common::ProjectFixture;
use crate::common::finding_verdicts;
use crate::common::findings;
use crate::common::unevaluated_place_parts;
use crate::common::unevaluated_places_naming_rule;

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
    help: Option<&str>,
) -> (String, String, String, Option<String>) {
    (
        code.to_owned(),
        text.to_owned(),
        message.to_owned(),
        help.map(str::to_owned),
    )
}

#[test]
fn only_a_missing_entry_point_fails_the_step() {
    let mut fixture = ProjectFixture::new();
    let manifest = fixture.manifest(
        "action.yml",
        indoc! {r#"
        name: a
        description: d
        runs: { using: node24, main: missing.js, post: generated.js }
    "#},
    );
    fixture.document_repository_path(manifest, "action.yml");
    fixture.repository_path_presence("missing.js", RepositoryPathPresence::Absent);
    fixture.repository_path_presence(
        "generated.js",
        RepositoryPathPresence::AbsentAndMatchedByGitIgnoreFile,
    );
    let verdicts = finding_verdicts(&fixture.build(), RULE);
    similar_asserts::assert_eq!(
        actual: verdicts.iter().map(|finding| (finding.text.as_str(), finding.severity, finding.evaluation_point)).collect::<Vec<_>>(),
        expected: [
            ("missing.js", Severity::Error, Some(EvaluationPoint::StepRun)),
            ("generated.js", Severity::Information, None),
        ]
    );
}

/// Ported from the documentation of the Go implementation.
///
/// - [`checks.md`, line 2729][missing-main-file]
///
/// [missing-main-file]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/docs/checks.md#L2729
#[test]
fn a_missing_main_file_is_an_error() {
    similar_asserts::assert_eq!(
        actual: findings_for(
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
        expected: [finding(
            "execution-file-missing",
            "\"this-file-does-not-exist.js\"",
            "runs.main is \"this-file-does-not-exist.js\", but \".github/actions/my-invalid-action/this-file-does-not-exist.js\" doesn't exist",
            None
        )]
    );
}

/// Ported from a test of the Go implementation.
///
/// - [`inspect_test.go`, line 20][absent-pre-entry-point]
///
/// [absent-pre-entry-point]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/internal/input/references/actions/localactions/inspect_test.go#L20
#[test]
fn reports_only_absent_entry_point() {
    similar_asserts::assert_eq!(
        actual: findings_for(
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
        expected: [finding(
            "execution-file-missing",
            "absent.js",
            "runs.pre is \"absent.js\", but \"absent.js\" doesn't exist",
            None
        )]
    );
}

#[test]
fn unknown_availability_notes_each_reason_without_finding() {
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
    similar_asserts::assert_eq!(
        actual: findings_for(Some("action.yml"), manifest, &presences),
        expected: Vec::new()
    );
    let notes = |text: &str, presences: &[(&str, RepositoryPathPresence)]| {
        let mut fixture = ProjectFixture::new();
        let document = fixture.manifest("repo/action.yml", text);
        fixture.document_repository_path(document, "action.yml");
        for (path, presence) in presences {
            fixture.repository_path_presence(path, presence.clone());
        }
        unevaluated_places_naming_rule(&fixture.build(), RULE)
    };
    let note = |explanation: &str, location_text: &str| {
        unevaluated_place_parts(explanation, "repo/action.yml", &[location_text])
    };
    similar_asserts::assert_eq!(
        actual: notes(manifest, &presences),
        expected: vec![
            note(
                "cannot check runs.main \"index.js\", a file outside the supplied files",
                "index.js",
            ),
            note(
                "cannot check runs.pre \"pre.js\", whose file entry could not be read: pre.js: permission denied",
                "pre.js",
            ),
            note(
                "cannot check runs.post \"post.js\", an absent file whose .gitignore match failed: git failed",
                "post.js",
            ),
        ]
    );
    similar_asserts::assert_eq!(
        actual: notes(
            indoc! {r#"
                name: test
                description: test
                runs: {using: node24, main: index.js}
            "#},
            &[]
        ),
        expected: vec![note(
            "cannot check runs.main \"index.js\", whose presence the check did not inspect",
            "index.js",
        )]
    );
}

/// Ported from the action manifest of the Go implementation, which names gitignored build output.
///
/// - [`action.yml`, line 143][generated-main]
///
/// [generated-main]: https://github.com/kjanat/actionlint/blob/603c16478d8ab8e98119a4743af5b6a55dbcae88/action.yml#L143
#[test]
fn absent_build_output_is_information() {
    similar_asserts::assert_eq!(
        actual: findings_for(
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
        expected: [finding(
            "execution-file-is-unbuilt-output",
            "action.mjs",
            "runs.main is \"action.mjs\", but \"action.mjs\" is missing, and .gitignore keeps it out of the repository",
            Some("commit it, or build it in a step before the action runs")
        )]
    );
}

#[test]
fn local_dockerfile_resolves_from_action_directory() {
    similar_asserts::assert_eq!(
        actual: findings_for(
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
        expected: [finding(
            "execution-file-missing",
            "../shared/Dockerfile",
            "runs.image is \"../shared/Dockerfile\", but \"actions/shared/Dockerfile\" doesn't exist",
            None
        )]
    );
}

#[test]
fn rule_skips_manifest_without_repository_path() {
    similar_asserts::assert_eq!(
        actual: findings_for(
            None,
            indoc! {r#"
                name: a
                description: d
                runs: {using: node24, main: index.js}
            "#},
            &[("index.js", RepositoryPathPresence::Absent)],
        ),
        expected: []
    );
}
