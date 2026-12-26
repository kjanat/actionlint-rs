use crate::lowering::LoweringProblemKind;
use crate::lowering::uses_references::lower_job_uses;
use crate::lowering::uses_references::lower_step_uses;
use crate::model::ActionHost;
use crate::model::HostScheme;
use crate::model::JobKind;
use crate::model::RepositoryReference;
use crate::model::RepositoryReferenceDefect;
use crate::model::StepExecution;
use crate::model::UnknownUsesReason;
use crate::model::UnresolvableRepositoryReference;
use crate::model::UsesReference;
use indoc::indoc;

use crate::lowering::tests::common::Fixture;
use crate::lowering::tests::common::first_job;
use crate::lowering::tests::common::problem_texts;
use crate::lowering::tests::common::reusable_call;
use crate::lowering::tests::common::steps;
use crate::lowering::tests::common::workflow_without_problems;

fn repository(
    host: ActionHost,
    owner: &str,
    repository: &str,
    subpath: Option<&str>,
    git_ref: Option<&str>,
) -> UsesReference {
    UsesReference::Repository(RepositoryReference {
        host,
        owner: owner.to_owned(),
        repository: repository.to_owned(),
        subpath: subpath.map(str::to_owned),
        git_ref: git_ref.map(str::to_owned),
    })
}

fn default_host(owner: &str, name: &str, subpath: Option<&str>, git_ref: &str) -> UsesReference {
    repository(ActionHost::DefaultHost, owner, name, subpath, Some(git_ref))
}

fn unresolvable(
    host: ActionHost,
    path: &str,
    git_ref: Option<&str>,
    defect: RepositoryReferenceDefect,
) -> UsesReference {
    UsesReference::UnresolvableRepository(UnresolvableRepositoryReference {
        host,
        path: path.to_owned(),
        git_ref: git_ref.map(str::to_owned),
        defect,
    })
}

fn unresolvable_default_host(
    path: &str,
    git_ref: &str,
    defect: RepositoryReferenceDefect,
) -> UsesReference {
    unresolvable(ActionHost::DefaultHost, path, Some(git_ref), defect)
}

fn disallowed_path_character(character: char) -> RepositoryReferenceDefect {
    RepositoryReferenceDefect::CharacterNotAllowedInRepositoryPath { character }
}

fn unknown(reason: UnknownUsesReason) -> UsesReference {
    UsesReference::Unknown(reason)
}

fn explicit(scheme: HostScheme, authority: &str) -> ActionHost {
    ActionHost::ExplicitHost {
        scheme,
        authority: authority.to_owned(),
    }
}

#[test]
fn step_uses_forms_match_the_go_uses_reference_table() {
    let cases = [
        (
            "actions/checkout@v7",
            default_host("actions", "checkout", None, "v7"),
        ),
        (
            "owner/repo/path@feature/name",
            default_host("owner", "repo", Some("path"), "feature/name"),
        ),
        (
            "https://codeberg.org/owner/repo/path@v1",
            repository(
                explicit(HostScheme::Https, "codeberg.org"),
                "owner",
                "repo",
                Some("path"),
                Some("v1"),
            ),
        ),
        (
            "https://forge.example:3000/owner/repo",
            repository(
                explicit(HostScheme::Https, "forge.example:3000"),
                "owner",
                "repo",
                None,
                None,
            ),
        ),
        (
            "self:owner/repo/.gitea/workflows/ci.yml@main",
            repository(
                ActionHost::SelfHost,
                "owner",
                "repo",
                Some(".gitea/workflows/ci.yml"),
                Some("main"),
            ),
        ),
        (
            "./",
            UsesReference::Workspace {
                path: String::new(),
            },
        ),
        (
            "./build",
            UsesReference::Workspace {
                path: "build".to_owned(),
            },
        ),
        (
            "$///",
            UsesReference::SelfRepository {
                path: String::new(),
            },
        ),
        (
            "$/build",
            UsesReference::SelfRepository {
                path: "build".to_owned(),
            },
        ),
        (
            "docker://ghcr.io/owner/image:tag@sha256:abcd",
            UsesReference::ContainerImage {
                image: "ghcr.io/owner/image:tag@sha256:abcd".to_owned(),
            },
        ),
        ("builtin:checkout", unknown(UnknownUsesReason::MissingRef)),
        ("owner/repo", unknown(UnknownUsesReason::MissingRef)),
        (
            "owner/repo@",
            unknown(UnknownUsesReason::EmptyOwnerRepositoryOrRef),
        ),
        (
            "${{ matrix.action }}",
            unknown(UnknownUsesReason::ContainsExpression),
        ),
        (
            "https://user:password@host/owner/repo@v1",
            unknown(UnknownUsesReason::UnusableHostUrl),
        ),
        (
            "$/@main",
            unknown(UnknownUsesReason::SelfRepositoryPathWithRef),
        ),
        (
            "docker://",
            UsesReference::ContainerImage {
                image: String::new(),
            },
        ),
    ];
    for (text, expected) in cases {
        similar_asserts::assert_eq!(actual: lower_step_uses(text), expected: expected, "{text}");
    }
}

#[test]
fn job_uses_reads_a_dot_slash_path_as_the_declaring_repository() {
    let workflow = ".github/workflows/deploy.yml";
    let cases = [
        (
            "./.github/workflows/deploy.yml",
            UsesReference::SelfRepository {
                path: workflow.to_owned(),
            },
        ),
        (
            "$/.github/workflows/deploy.yml",
            UsesReference::SelfRepository {
                path: workflow.to_owned(),
            },
        ),
        (
            ".//.github/workflows/deploy.yml",
            UsesReference::SelfRepository {
                path: workflow.to_owned(),
            },
        ),
        (
            "./.github/workflows/deploy.yml@main",
            unknown(UnknownUsesReason::SelfRepositoryPathWithRef),
        ),
        (
            "owner/repo/.github/workflows/deploy.yml@v1",
            default_host("owner", "repo", Some(workflow), "v1"),
        ),
        (
            "${{ inputs.workflow }}",
            unknown(UnknownUsesReason::ContainsExpression),
        ),
        ("", unknown(UnknownUsesReason::Empty)),
    ];
    for (text, expected) in cases {
        similar_asserts::assert_eq!(actual: lower_job_uses(text), expected: expected, "{text}");
    }
}

#[test]
fn default_host_forms_match_the_go_repository_uses_table() {
    let cases = [
        ("o/r@v", Some(("o", "r", None, "v"))),
        ("o/r/p/q@v", Some(("o", "r", Some("p/q"), "v"))),
        ("o/r@v/x", Some(("o", "r", None, "v/x"))),
        ("$x/r@v", Some(("$x", "r", None, "v"))),
        (".x/r@v", Some((".x", "r", None, "v"))),
        ("o/r", None),
        ("o/r@", None),
        ("o/r@v ${{ x }}", None),
        (" o/r@v", None),
        ("o/../p@v", None),
        ("o/r@v@w", None),
    ];
    for (text, expected) in cases {
        let found = match lower_step_uses(text) {
            UsesReference::Repository(reference) if reference.host == ActionHost::DefaultHost => {
                Some(reference)
            }
            UsesReference::Repository(_)
            | UsesReference::UnresolvableRepository(_)
            | UsesReference::Workspace { .. }
            | UsesReference::SelfRepository { .. }
            | UsesReference::ContainerImage { .. }
            | UsesReference::Unknown(_) => None,
        };
        let expected = expected.map(|(owner, name, subpath, git_ref)| RepositoryReference {
            host: ActionHost::DefaultHost,
            owner: owner.to_owned(),
            repository: name.to_owned(),
            subpath: subpath.map(str::to_owned),
            git_ref: Some(git_ref.to_owned()),
        });
        similar_asserts::assert_eq!(actual: found, expected: expected, "{text}");
    }
    for text in [
        "./a@v",
        "$/a@v",
        "docker://x@sha256:ab",
        "builtin:o/r@v",
        "self:o/r@v",
    ] {
        assert!(
            !matches!(
                lower_step_uses(text),
                UsesReference::Repository(RepositoryReference {
                    host: ActionHost::DefaultHost,
                    ..
                })
            ),
            "{text}"
        );
    }
}

#[test]
fn repository_action_syntax_follows_the_runner() {
    let cases = [
        ("o/r@v", default_host("o", "r", None, "v")),
        ("o/r/p/q@v", default_host("o", "r", Some("p/q"), "v")),
        ("o//r@v", default_host("o", "r", None, "v")),
        ("/o/r@v", default_host("o", "r", None, "v")),
        ("o/r/p/@v", default_host("o", "r", Some("p"), "v")),
        (r"o\r\p@v", default_host("o", "r", Some("p"), "v")),
        ("o/r@feature/x", default_host("o", "r", None, "feature/x")),
        ("owner//path@v1", default_host("owner", "path", None, "v1")),
        (
            "./a",
            UsesReference::Workspace {
                path: "a".to_owned(),
            },
        ),
        ("o/r", unknown(UnknownUsesReason::MissingRef)),
        ("checkout@v2", unknown(UnknownUsesReason::MissingOwner)),
        ("o/r@v@w", unknown(UnknownUsesReason::RepeatedAtSign)),
        (
            "o/r@",
            unknown(UnknownUsesReason::EmptyOwnerRepositoryOrRef),
        ),
        (
            "o/@v",
            unknown(UnknownUsesReason::EmptyOwnerRepositoryOrRef),
        ),
        (
            "/r@v",
            unknown(UnknownUsesReason::EmptyOwnerRepositoryOrRef),
        ),
        (
            "self:o/r/p@v",
            repository(ActionHost::SelfHost, "o", "r", Some("p"), Some("v")),
        ),
        (
            "o/r/../p@v",
            unresolvable_default_host(
                "o/r/../p",
                "v",
                RepositoryReferenceDefect::DotSegmentInRepositoryPath,
            ),
        ),
        (
            "o/r:x@v",
            unresolvable_default_host("o/r:x", "v", disallowed_path_character(':')),
        ),
    ];
    for (text, expected) in cases {
        similar_asserts::assert_eq!(actual: lower_step_uses(text), expected: expected, "{text}");
    }
}

#[test]
fn step_references_the_runner_accepts_lower_without_an_unknown_reason() {
    let cases = [
        (
            "org with space/repo with space@v2",
            unresolvable_default_host(
                "org with space/repo with space",
                "v2",
                disallowed_path_character(' '),
            ),
        ),
        (
            " o/r@v",
            unresolvable_default_host(" o/r", "v", disallowed_path_character(' ')),
        ),
        (
            "o/r@v\u{a0}",
            unresolvable_default_host(
                "o/r",
                "v\u{a0}",
                RepositoryReferenceDefect::WhitespaceInGitRef {
                    character: '\u{a0}',
                },
            ),
        ),
        (
            r".\local\action",
            UsesReference::Workspace {
                path: r"local\action".to_owned(),
            },
        ),
        (
            "./local ",
            UsesReference::Workspace {
                path: "local ".to_owned(),
            },
        ),
        (" ./local", unknown(UnknownUsesReason::MissingRef)),
    ];
    for (text, expected) in cases {
        similar_asserts::assert_eq!(actual: lower_step_uses(text), expected: expected, "{text}");
    }
    similar_asserts::assert_eq!(
        actual: lower_job_uses(r".\.github\workflows\called.yml"),
        expected: unknown(UnknownUsesReason::MissingRef)
    );
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: org with space/repo with space@v2
        "#});
    let lowered = fixture.workflow();
    assert!(lowered.problems.is_empty(), "{:?}", lowered.problems);
}

#[test]
fn self_repository_paths_drop_leading_slashes() {
    let cases = [
        ("$/a", "a"),
        ("$/path/to/action", "path/to/action"),
        ("$//a", "a"),
        ("$///a", "a"),
        ("$/", ""),
        ("$//", ""),
        ("$///", ""),
    ];
    for (text, path) in cases {
        similar_asserts::assert_eq!(
            actual: lower_step_uses(text),
            expected: UsesReference::SelfRepository {
                path: path.to_owned()
            },
            "{text}"
        );
    }
    similar_asserts::assert_eq!(actual: lower_step_uses("$"), expected: unknown(UnknownUsesReason::MissingRef));
}

#[test]
fn explicit_host_urls_reject_what_a_reference_cannot_identify() {
    let cases = [
        (
            "http://forge.example/o/r@v",
            repository(
                explicit(HostScheme::Http, "forge.example"),
                "o",
                "r",
                None,
                Some("v"),
            ),
        ),
        (
            "HTTPS://forge.example/o/r",
            repository(
                explicit(HostScheme::Https, "forge.example"),
                "o",
                "r",
                None,
                None,
            ),
        ),
        (
            "ftp://forge.example/o/r@v",
            unknown(UnknownUsesReason::UnusableHostUrl),
        ),
        (
            "https://forge.example:abc/o/r",
            unknown(UnknownUsesReason::UnusableHostUrl),
        ),
        (
            "https://forge.example/o/r?x=1",
            unknown(UnknownUsesReason::UnusableHostUrl),
        ),
        (
            "https:///o/r@v",
            unknown(UnknownUsesReason::UnusableHostUrl),
        ),
        (
            "https://forge.example/o/r@",
            unknown(UnknownUsesReason::MissingRef),
        ),
        (
            "https://forge.example/owner",
            unknown(UnknownUsesReason::PathDoesNotIdentifyRepository),
        ),
        (
            "self:https://forge.example/o/r@v",
            unknown(UnknownUsesReason::UnusableHostUrl),
        ),
        ("builtin:", unknown(UnknownUsesReason::MissingRef)),
        (
            "o/r@v ",
            unresolvable_default_host(
                "o/r",
                "v ",
                RepositoryReferenceDefect::WhitespaceInGitRef { character: ' ' },
            ),
        ),
        (
            "https://forge.example/o/./r@v",
            unresolvable(
                explicit(HostScheme::Https, "forge.example"),
                "o/./r",
                Some("v"),
                RepositoryReferenceDefect::DotSegmentInRepositoryPath,
            ),
        ),
    ];
    for (text, expected) in cases {
        similar_asserts::assert_eq!(actual: lower_step_uses(text), expected: expected, "{text}");
    }
}

#[test]
fn lowering_reports_invalid_and_expression_uses_values() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              build:
                runs-on: ubuntu-latest
                steps:
                  - uses: actions/checkout
                  - uses: ${{ matrix.action }}
                  - uses: [list]
                  - uses: ./local
              call:
                uses: ./.github/workflows/called.yml@main
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [
            (
                "actions/checkout",
                LoweringProblemKind::InvalidUsesReference {
                    reason: UnknownUsesReason::MissingRef
                }
            ),
            (
                "${{ matrix.action }}",
                LoweringProblemKind::ExpressionNotAllowed {
                    usage: crate::lowering::ExpressionUsage::Value
                }
            ),
            (
                "[list]",
                LoweringProblemKind::WrongValueShape {
                    expected: &[crate::lowering::ExpectedShape::String],
                    found: crate::lowering::FoundShape::Sequence
                }
            ),
            (
                "./.github/workflows/called.yml@main",
                LoweringProblemKind::InvalidUsesReference {
                    reason: UnknownUsesReason::SelfRepositoryPathWithRef
                }
            ),
        ]
    );
    let workflow = lowered.value.unwrap();
    let references: Vec<_> = steps(&workflow)
        .iter()
        .map(|step| match &step.execution {
            StepExecution::UsesAction(uses) => {
                uses.uses.as_ref().map(|uses| uses.reference.clone())
            }
            other @ StepExecution::RunScript(_)
            | other @ StepExecution::WaitForBackgroundSteps(_)
            | other @ StepExecution::WaitForAllBackgroundSteps(_)
            | other @ StepExecution::CancelBackgroundStep(_)
            | other @ StepExecution::Ambiguous(_)
            | other @ StepExecution::Undetermined => panic!("{other:?}"),
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: references,
        expected: [
            Some(unknown(UnknownUsesReason::MissingRef)),
            Some(unknown(UnknownUsesReason::ContainsExpression)),
            None,
            Some(UsesReference::Workspace {
                path: "local".to_owned()
            }),
        ]
    );
    let call = reusable_call(&workflow.jobs.as_ref().unwrap().jobs[1]);
    similar_asserts::assert_eq!(
        actual: call.uses.as_ref().unwrap().text.value,
        expected: "./.github/workflows/called.yml@main"
    );
    assert!(first_job(&workflow).id.value == "build");
}

#[test]
fn each_uses_occurrence_gets_its_own_index_and_an_alias_keeps_its_own_span() {
    let (fixture, workflow) = workflow_without_problems(indoc! {r#"
            on: push
            jobs:
              first:
                runs-on: ubuntu-latest
                steps:
                  - uses: &shared ./action
                  - uses: *shared
              call:
                uses: ./.github/workflows/called.yml
        "#});
    let step_uses: Vec<_> = steps(&workflow)
        .into_iter()
        .filter_map(|step| match &step.execution {
            StepExecution::UsesAction(uses_step) => uses_step.uses.as_ref(),
            StepExecution::RunScript(_)
            | StepExecution::WaitForBackgroundSteps(_)
            | StepExecution::WaitForAllBackgroundSteps(_)
            | StepExecution::CancelBackgroundStep(_)
            | StepExecution::Ambiguous(_)
            | StepExecution::Undetermined => None,
        })
        .collect();
    let job_uses = workflow
        .jobs
        .iter()
        .flat_map(|jobs| &jobs.jobs)
        .filter_map(|job| match &job.kind {
            JobKind::ReusableWorkflowCall(call) => call.uses.as_ref(),
            JobKind::StepRunning(_) => None,
        });
    let occurrences: Vec<(u32, &str, &str)> = step_uses
        .into_iter()
        .chain(job_uses)
        .map(|uses| {
            (
                uses.occurrence.value(),
                fixture.slice(uses.text.span),
                fixture.slice(uses.occurrence_span()),
            )
        })
        .collect();
    similar_asserts::assert_eq!(
        actual: occurrences,
        expected: [
            (0, "&shared ./action", "&shared ./action"),
            (1, "&shared ./action", "*shared"),
            (
                2,
                "./.github/workflows/called.yml",
                "./.github/workflows/called.yml"
            ),
        ]
    );
}

#[test]
fn a_job_that_calls_a_builtin_name_has_no_ref() {
    let fixture = Fixture::new(indoc! {r#"
            on: push
            jobs:
              call:
                uses: builtin:checkout
        "#});
    let lowered = fixture.workflow();
    similar_asserts::assert_eq!(
        actual: problem_texts(&fixture, &lowered),
        expected: [(
            "builtin:checkout",
            LoweringProblemKind::InvalidUsesReference {
                reason: UnknownUsesReason::MissingRef
            }
        )]
    );
}
